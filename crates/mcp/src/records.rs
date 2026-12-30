//! Tools for the ticks and candles that the program has recorded.

use std::sync::Arc;

use async_trait::async_trait;
use lumenview_api::{ApiError, Core, ErrorCode, Timeframe};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{ApiResult, MAX_ROWS, Server, answer, invalid};

/// The archive of the program, for the account that is logged in. It has no
/// way to delete something: only the user may do that.
#[async_trait]
pub trait Records: Send + Sync {
    async fn state(&self) -> ApiResult<Value>;
    /// Ticks day by day.
    async fn days(&self, symbol: &str, from: i64, to: i64) -> ApiResult<Value>;
    /// Where there are ticks from files that the user imported.
    async fn imported(&self, symbol: &str, from: i64, to: i64) -> ApiResult<Value>;
    async fn imported_ticks(&self, symbol: &str, from: i64, to: i64, count: usize) -> ApiResult<Value>;
    async fn candle_gaps(&self, symbol: &str, timeframe: Timeframe, from: i64, to: i64) -> ApiResult<Value>;
    async fn record(&self, symbol: &str, on: bool) -> ApiResult<()>;
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GapArgs {
    symbol: String,
    /// Looks at these candles. At the recorded ticks if missing.
    timeframe: Option<Timeframe>,
    /// Begin on the broker's clock, in Unix milliseconds.
    from: i64,
    /// End (exclusive) on the broker's clock, in Unix milliseconds.
    to: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TickArgs {
    account_id: Option<String>,
    symbol: String,
    /// Begin on the broker's clock, in Unix milliseconds. The beginning of the recording if missing.
    from: Option<i64>,
    /// End (exclusive) on the broker's clock, in Unix milliseconds. Now if missing.
    to: Option<i64>,
    /// 1 to 500, 100 if missing.
    count: Option<usize>,
    /// True reads the ticks from files that the user imported instead of those of the broker.
    #[serde(default)]
    imported: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecordArgs {
    symbol: String,
    /// True records it even if nothing shows it, false never records it.
    on: bool,
}

impl Server {
    fn records(&self) -> ApiResult<&Arc<dyn Records>> {
        self.records.as_ref().ok_or_else(|| ApiError::new(ErrorCode::NotFound, "nothing is recorded here"))
    }
}

#[tool_router(router = record_tools, vis = "pub(crate)")]
impl Server {
    /// What LumenView has recorded on this computer: ticks and candles by symbol, their size, the limits, and the
    /// broker's clock against UTC. `ticks` are the first and the last day. `choice` null means that a symbol is
    /// recorded while something needs its prices. `imports` are ticks from HistData files that the user added, their days
    /// in UTC: they are not from the broker and differ a little. If `problem` is not null, recording fails right now: tell the user.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn get_recordings(&self, Parameters(NoArgs {}): Parameters<NoArgs>) -> CallToolResult {
        let read = async { Ok(json!({"recordings": self.records()?.state().await?})) };
        answer(read.await)
    }

    /// What is missing in the recording. Without a timeframe: the ticks day by day, with every time that was not
    /// recorded and why (`closed`: LumenView did not run). With one: gaps in those candles. `notStored`: never fetched,
    /// `unusual`: the broker has none although it usually does, `holiday`: likewise for a day or more.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn get_recording_gaps(&self, Parameters(p): Parameters<GapArgs>) -> CallToolResult {
        let read = async {
            if p.from >= p.to {
                return Err(invalid("from must be before to"));
            }
            let records = self.records()?;
            let (name, mut all) = match p.timeframe {
                Some(tf) => ("gaps", records.candle_gaps(&p.symbol, tf, p.from, p.to).await?),
                None => ("days", records.days(&p.symbol, p.from, p.to).await?),
            };
            Ok(crate::rows(name, all.as_array_mut().map(std::mem::take).unwrap_or_default()))
        };
        answer(read.await)
    }

    /// The newest recorded ticks in a period, oldest first. `more` means there are older ones in it. `time` is on the
    /// broker's clock, `at` the arrival in UTC. `last` and `volume` are null if the broker does not tell. Before a
    /// tick with `gap` some are missing, so do not compare it with the one before. With `imported` the ticks are from
    /// HistData files, not from the broker: say so. `spans` are then the times without a gap in the period, the
    /// newest if `truncated`. `placed` false
    /// means that the broker's clock is not known yet, `certain` false that it was derived from the summer time.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn get_ticks(&self, Parameters(p): Parameters<TickArgs>) -> CallToolResult {
        let read = async {
            let count = p.count.unwrap_or(100);
            if !(1..=MAX_ROWS).contains(&count) {
                return Err(invalid("count must be 1 to 500"));
            }
            let a = self.account_id(p.account_id).await?;
            let (from, to) = (p.from.unwrap_or(0), p.to.unwrap_or(i64::MAX));
            if p.imported {
                let records = self.records()?;
                let mut there = records.imported(&p.symbol, from, to).await?;
                // Years of files have many pauses.
                let spans = there["spans"].as_array_mut().map(std::mem::take).unwrap_or_default();
                let mut newest = crate::rows("spans", spans);
                there["spans"] = newest["spans"].take();
                there["truncated"] = newest["truncated"].take();
                let recording = records.imported_ticks(&p.symbol, from, to, count).await?;
                return Ok(
                    json!({"symbol": p.symbol, "source": "HistData", "imported": there, "recording": recording}),
                );
            }
            Ok(json!({"symbol": p.symbol, "recording": self.guard.ticks(&a, &p.symbol, from, to, count).await?}))
        };
        answer(read.await)
    }

    /// Records the ticks of a symbol from now on, or stops that. Nothing recorded is deleted. What nobody records is
    /// lost for good, so do not switch a symbol off unless the user asks for it.
    #[tool(annotations(
        read_only_hint = false,
        destructive_hint = false,
        idempotent_hint = true,
        open_world_hint = false
    ))]
    async fn set_recording(&self, Parameters(p): Parameters<RecordArgs>) -> CallToolResult {
        let change = async {
            self.records()?.record(&p.symbol, p.on).await?;
            Ok(json!({"symbol": p.symbol, "on": p.on}))
        };
        answer(change.await)
    }
}
