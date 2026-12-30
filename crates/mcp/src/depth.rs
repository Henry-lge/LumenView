//! The tool for order books.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lumenview_api::{Core, Depth, DepthState, MAX_DEPTHS, Watch};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use tokio::time::sleep;

use crate::{ApiResult, MAX_ROWS, Server, answer, invalid};

/// An AI asks now and then. In between the book is followed, or there would
/// never be a past.
const LEASE: Duration = Duration::from_secs(600);
/// How long the first call waits for the book.
const PATIENCE: Duration = Duration::from_secs(3);

/// By account and symbol, with the time of the last call.
type Held = HashMap<(String, String), (Watch, Instant)>;

/// The order books that AIs look at.
#[derive(Clone, Default)]
pub(crate) struct Leases(Arc<Mutex<Held>>);

impl Leases {
    fn hold(&self, key: (String, String), watch: Watch) {
        let now = Instant::now();
        let mut ended = Vec::new();
        {
            let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
            // The new one began already, so the symbol was watched all the time.
            ended.extend(all.insert(key, (watch, now)).map(|w| w.0));
            while all.len() > MAX_DEPTHS {
                let Some(oldest) = all.iter().min_by_key(|(_, w)| w.1).map(|(k, _)| k.clone()) else { break };
                ended.extend(all.remove(&oldest).map(|w| w.0));
            }
        }
        // Not under the lock: it reaches into the core.
        drop(ended);
        let weak = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            sleep(LEASE).await;
            let Some(all) = weak.upgrade() else { return };
            let over: Vec<_> = {
                let mut all = all.lock().unwrap_or_else(|e| e.into_inner());
                all.extract_if(|_, w| w.1 <= now).collect()
            };
            drop(over);
        });
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DepthArgs {
    account_id: Option<String>,
    symbol: String,
    /// Also tells how the book was since this time, in Unix milliseconds in UTC. 0 for everything there is, at most an hour.
    from: Option<i64>,
    /// How many states of the past, the newest ones: 1 to 500, 60 if missing.
    count: Option<usize>,
    /// Levels on each side, the best ones: 1 to 50, 10 if missing.
    levels: Option<usize>,
}

impl Server {
    async fn depth(&self, a: &str, symbol: &str) -> ApiResult<Depth> {
        let watch = self.guard.watch_depth(a, &[symbol.into()]).await?;
        self.depths.hold((a.into(), symbol.into()), watch);
        let start = Instant::now();
        loop {
            let depth = self.guard.depth(a, symbol).await?;
            if depth.state != DepthState::Waiting || start.elapsed() > PATIENCE {
                return Ok(depth);
            }
            sleep(Duration::from_millis(50)).await;
        }
    }
}

#[tool_router(router = depth_tools, vis = "pub(crate)")]
impl Server {
    /// The order book of a symbol: bids and asks with their sizes, the best ones first. Only `state` `live` is certain.
    /// `waiting`: the broker has told nothing, perhaps it has no book for this symbol. `unknown`: LumenView waits for
    /// the whole book, try again in half a minute. `refused`: the connection broke when it was asked for, so there is
    /// none until the next login. The unit of `size` is not confirmed: compare sizes with each other, never call them
    /// lots. It is the book of this one broker, not of the whole market. The first call starts to follow the symbol,
    /// for ten minutes after the last call; only that time is in the `history` that `from` asks for. Each entry there
    /// holds until the next, and `known` false is a gap. `time` is on the broker's clock, `at` and `receivedAt` in UTC.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn get_depth(&self, Parameters(p): Parameters<DepthArgs>) -> CallToolResult {
        let read = async {
            let (count, levels) = (p.count.unwrap_or(60), p.levels.unwrap_or(10));
            if !(1..=MAX_ROWS).contains(&count) {
                return Err(invalid("count must be 1 to 500"));
            }
            if !(1..=50).contains(&levels) {
                return Err(invalid("levels must be 1 to 50"));
            }
            let a = self.account_id(p.account_id).await?;
            let mut depth = self.depth(&a, &p.symbol).await?;
            depth.bids.truncate(levels);
            depth.asks.truncate(levels);
            let Some(from) = p.from else { return Ok(json!({"depth": depth})) };
            let mut past = self.guard.depth_history(&a, &p.symbol, from).await?.moments;
            let truncated = past.len() > count;
            past.drain(..past.len().saturating_sub(count));
            for m in &mut past {
                m.bids.truncate(levels);
                m.asks.truncate(levels);
            }
            Ok(json!({"depth": depth, "history": past, "truncated": truncated}))
        };
        answer(read.await)
    }
}
