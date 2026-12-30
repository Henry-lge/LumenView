//! Tools for figures that no broker has.

use std::sync::Arc;

use async_trait::async_trait;
use lumenview_api::{ApiError, ErrorCode};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{ApiResult, Server, answer, invalid};

/// Every answer carries its source, with the time it was published and why the last attempt failed.
#[async_trait]
pub trait Figures: Send + Sync {
    /// Without asking any of them.
    async fn sources(&self) -> Value;
    /// The reports about the futures behind a symbol that were published in a time.
    async fn cot(&self, symbol: &str, from: i64, to: i64) -> Value;
    async fn yields(&self, from: i64, to: i64) -> Value;
    /// The symbols of the broker that the user chose for US10Y, VIX and DXY, with their quotes.
    async fn gauges(&self) -> Value;
    /// How well the connection to the broker works, null without a login.
    async fn pulse(&self, symbol: &str) -> Value;
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PulseArgs {
    symbol: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CotArgs {
    symbol: String,
    /// Weeks back from `to`, 1 to 520. 26 if missing.
    weeks: Option<u32>,
    /// Only what was published before this time, in Unix milliseconds (UTC). Now if missing.
    to: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RateArgs {
    /// Days back from `to`, 1 to 1000. 30 if missing.
    days: Option<u32>,
    /// Only what was published before this time, in Unix milliseconds (UTC). Now if missing.
    to: Option<i64>,
}

const DAY: i64 = 86_400_000;

fn period(to: Option<i64>, days: i64) -> (i64, i64) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    // What is not out yet does not exist.
    let to = to.map_or(now, |t| t.clamp(0, now));
    (to - days * DAY, to)
}

impl Server {
    fn figures(&self) -> ApiResult<&Arc<dyn Figures>> {
        self.figures.as_ref().ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no figures from outside here"))
    }
}

#[tool_router(router = figure_tools, vis = "pub(crate)")]
impl Server {
    /// How well the connection to the broker works: `answerMs` is how long the server takes to answer now, `answers` the
    /// same over the last hour, `ticksPerSecond` how many prices of the symbol came in the last minute. null is unknown.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn get_connection(&self, Parameters(p): Parameters<PulseArgs>) -> CallToolResult {
        let read = async { Ok(json!({"connection": self.figures()?.pulse(&p.symbol).await})) };
        answer(read.await)
    }

    /// Where figures from outside the broker come from, and how each source is doing: whether it is on, when it was last
    /// read, what its newest figure is about, and why the last attempt failed.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn get_sources(&self, Parameters(NoArgs {}): Parameters<NoArgs>) -> CallToolResult {
        let read = async { Ok(json!({"sources": self.figures()?.sources().await})) };
        answer(read.await)
    }

    /// The COT report of the CFTC, once a week: long and short contracts of speculators, hedgers and small traders in the
    /// future behind a symbol. A pair without the dollar has two futures, each against the dollar. For USDJPY and the
    /// like the future is the other way round: long means a stronger yen. No markets means that there is no such future.
    /// `asOf` is the day it is about, `published` when everybody could know it. For the past, use only what was published.
    #[tool(annotations(read_only_hint = true, open_world_hint = true))]
    async fn get_cot(&self, Parameters(p): Parameters<CotArgs>) -> CallToolResult {
        let read = async {
            let weeks = p.weeks.unwrap_or(26);
            if !(1..=520).contains(&weeks) {
                return Err(invalid("weeks must be 1 to 520"));
            }
            let (from, to) = period(p.to, i64::from(weeks) * 7);
            Ok(json!({"cot": self.figures()?.cot(&p.symbol, from, to).await}))
        };
        answer(read.await)
    }

    /// Rates and risk: the yield of ten-year US government bonds in percent, one value a day by the US Treasury, and
    /// the broker's symbols that the user chose for US10Y, VIX and DXY. Those are CFDs: the one for US10Y mostly has
    /// a price, which falls when the yield rises. A missing symbol means that none was chosen, not that the value is 0.
    #[tool(annotations(read_only_hint = true, open_world_hint = true))]
    async fn get_rates(&self, Parameters(p): Parameters<RateArgs>) -> CallToolResult {
        let read = async {
            let days = p.days.unwrap_or(30);
            if !(1..=1000).contains(&days) {
                return Err(invalid("days must be 1 to 1000"));
            }
            let (from, to) = period(p.to, i64::from(days));
            let figures = self.figures()?;
            Ok(json!({"us10y": figures.yields(from, to).await, "broker": figures.gauges().await}))
        };
        answer(read.await)
    }
}
