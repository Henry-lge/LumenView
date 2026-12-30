//! Waiting for what happens next.

use std::time::Duration;

use lumenview_api::{ApiError, Core, ErrorCode, Event, Quote, Timeframe};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep_until, timeout_at};

use crate::analysis::concerns;
use crate::journal::Kind;
use crate::{ApiResult, Server, answer, invalid};

/// Clients commonly give up after 60 seconds.
const LONGEST: u64 = 50;
const MOST_PRICES: usize = 20;
const MOST_ANALYSES: usize = 4;
/// Analyses are computed only when somebody asks.
const ASK: Duration = Duration::from_secs(3);

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct WaitArgs {
    account_id: Option<String>,
    /// `next` from the last answer, so that nothing in between is missed. Only what happens from now on if missing.
    after: Option<u64>,
    /// Only events of these kinds. All if missing, none if empty.
    kinds: Option<Vec<Kind>>,
    /// Also ends as soon as one of these prices is reached, at most 20.
    #[serde(default)]
    prices: Vec<Target>,
    /// Also ends when the next candle of this chart begins.
    candle: Option<Chart>,
    /// Also ends when the analysis of one of these charts says something new: another setup, bias or note. At most 4.
    /// The first look at a chart always counts as new. Read the content with get_analysis.
    #[serde(default)]
    analysis: Vec<Chart>,
    /// 1 to 50, 30 if missing.
    seconds: Option<u64>,
}

/// Reached when the bid is at or beyond one of the two.
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Target {
    symbol: String,
    above: Option<f64>,
    below: Option<f64>,
}

impl Target {
    fn is_reached(&self, q: &Quote) -> bool {
        !q.stale
            && q.symbol == self.symbol
            && (self.above.is_some_and(|p| q.bid >= p) || self.below.is_some_and(|p| q.bid <= p))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Chart {
    pub symbol: String,
    pub timeframe: Timeframe,
}

#[tool_router(router = wait_tools, vis = "pub(crate)")]
impl Server {
    /// Waits until something happens: an order is filled, positions change, an alert fires, a price is reached, a
    /// candle ends or the analysis of a chart changes. Answers at once if it already happened after `after`. Call it again and again with `next` to follow
    /// the market live.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn wait_for_events(&self, Parameters(p): Parameters<WaitArgs>) -> CallToolResult {
        answer(self.wait(p).await)
    }

    async fn wait(&self, p: WaitArgs) -> ApiResult<Value> {
        let seconds = p.seconds.unwrap_or(30);
        if !(1..=LONGEST).contains(&seconds) {
            return Err(invalid("seconds must be 1 to 50"));
        }
        if p.prices.len() > MOST_PRICES || p.prices.iter().any(|t| t.above.is_none() && t.below.is_none()) {
            return Err(invalid("prices: at most 20, each with above or below"));
        }
        if p.analysis.len() > MOST_ANALYSES {
            return Err(invalid("analysis: at most 4 charts"));
        }
        let end = Instant::now() + Duration::from_secs(seconds);
        let journal = self.ui.journal();
        let newest = journal.newest();
        let a = self.account_id(p.account_id).await?;
        // Greater than the newest one: from before a restart of the program.
        let (from, restarted) = match p.after {
            Some(id) if id > newest => (0, true),
            Some(id) => (id, false),
            None => (newest, false),
        };
        let mut changed = journal.follow();
        let mut events = self.guard.events(&a)?;

        let mut _watched = Vec::new();
        for t in &p.prices {
            _watched.push(self.guard.watch(&a, std::slice::from_ref(&t.symbol)).await?);
        }
        let mut candle = None;
        if let Some(c) = &p.candle {
            _watched.push(self.guard.watch_candles(&a, &c.symbol, c.timeframe).await?);
            let last = self.guard.candles(&a, &c.symbol, c.timeframe, None, 1).await?;
            candle = Some((c, last.last().map_or(0, |x| x.time)));
        }

        for c in &p.analysis {
            if let Ok(first) = timeout_at(end, self.analyses.analysis(&a, &c.symbol, c.timeframe)).await {
                first?;
            }
        }
        let mut ask = interval(ASK);
        ask.set_missed_tick_behavior(MissedTickBehavior::Delay);
        ask.reset();
        let wanted = |data: &Value| {
            serde_json::from_value::<Chart>(json!({"symbol": data["symbol"], "timeframe": data["timeframe"]}))
                .is_ok_and(|c| concerns(&p.analysis, &c.symbol, c.timeframe))
        };

        // Prices and candles are read once at first, and again after a gap in the events.
        let mut look = true;
        let (mut reached, mut ended) = (None, false);
        loop {
            if look {
                look = false;
                for t in &p.prices {
                    match self.guard.quote(&a, &t.symbol).await {
                        Ok(q) if t.is_reached(&q) => reached = Some(q),
                        Err(e) if e.code != ErrorCode::NoQuote => return Err(e),
                        _ => {}
                    }
                }
                if let Some((c, began)) = candle {
                    let last = self.guard.candles(&a, &c.symbol, c.timeframe, None, 1).await?;
                    ended = last.last().is_some_and(|x| x.time > began);
                }
            }
            let newest = journal.newest();
            let (found, gone) = journal.after(from, &a, p.kinds.as_deref(), wanted);
            let missed = restarted || gone;
            if !found.is_empty() || missed || reached.is_some() || ended {
                let candles = match candle {
                    Some((c, _)) if ended => self.guard.candles(&a, &c.symbol, c.timeframe, None, 2).await?,
                    _ => Vec::new(),
                };
                return Ok(json!({
                    "events": found, "next": found.last().map_or(newest, |e| e.id.max(newest)), "missed": missed,
                    "timedOut": false, "price": reached, "candles": candles,
                }));
            }
            // Until something that concerns this call.
            loop {
                tokio::select! {
                    _ = changed.changed() => break,
                    _ = ask.tick(), if !p.analysis.is_empty() => {
                        for c in &p.analysis {
                            // A failure, such as a lost connection, passes. The journal tells what is new.
                            let _ = timeout_at(end, self.analyses.analysis(&a, &c.symbol, c.timeframe)).await;
                        }
                    }
                    event = events.recv() => match event {
                        Ok(Event::Quote(q)) if p.prices.iter().any(|t| t.is_reached(&q)) => {
                            reached = Some(q);
                            break;
                        }
                        Ok(Event::Candle { symbol, timeframe, candle: x })
                            if candle.is_some_and(|(c, began)| {
                                c.symbol == symbol && c.timeframe == timeframe && x.time > began
                            }) =>
                        {
                            ended = true;
                            break;
                        }
                        Ok(_) => {}
                        Err(RecvError::Lagged(_)) => {
                            look = true;
                            break;
                        }
                        Err(RecvError::Closed) => {
                            return Err(ApiError::new(ErrorCode::NotConnected, "the account was logged out"));
                        }
                    },
                    () = sleep_until(end) => {
                        return Ok(json!({"events": [], "next": journal.newest(), "missed": false, "timedOut": true}));
                    }
                }
            }
        }
    }
}
