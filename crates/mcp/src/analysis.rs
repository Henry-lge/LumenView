//! Tools for what the charts mean, computed by `lumenview-analysis`.

use async_trait::async_trait;
use lumenview_analysis::{
    Analysis, Analyst, Change, Events, LONGEST_PERIOD, NoteKind, Overlays, Reading, RiskSettings,
    study::{Studied, Study},
};
use lumenview_api::{Core, Timeframe};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::broadcast::Receiver;
use tokio::time::{Duration, Instant, sleep};

use crate::wait::Chart;
use crate::{ApiResult, MAX_ROWS, Server, answer, invalid};

const CLOCK_WAIT: Duration = Duration::from_secs(3);

/// Where analyses come from. The program passes its own, so that an AI reads
/// the same as the user sees.
#[async_trait]
pub trait Analyses: Send + Sync {
    async fn analysis(&self, account: &str, symbol: &str, timeframe: Timeframe) -> ApiResult<Analysis>;
    async fn overlays(&self, account: &str, symbol: &str, timeframe: Timeframe) -> ApiResult<Overlays>;
    async fn events(&self, account: &str, symbol: &str, days: u32) -> ApiResult<Events>;
    /// May take several seconds, if much history has to be fetched.
    async fn study(&self, account: &str, study: Study) -> ApiResult<Studied>;
    fn changes(&self) -> Receiver<Change>;
}

/// Without the risk rules of the user.
#[async_trait]
impl Analyses for Analyst {
    async fn analysis(&self, account: &str, symbol: &str, timeframe: Timeframe) -> ApiResult<Analysis> {
        self.analysis(account, symbol, timeframe, &RiskSettings::default(), async { None }).await
    }
    async fn overlays(&self, account: &str, symbol: &str, timeframe: Timeframe) -> ApiResult<Overlays> {
        self.overlays(account, symbol, timeframe, &Reading::USUAL).await
    }
    async fn events(&self, account: &str, symbol: &str, days: u32) -> ApiResult<Events> {
        self.events(account, symbol, days, &Reading::USUAL).await
    }
    async fn study(&self, account: &str, study: Study) -> ApiResult<Studied> {
        self.study(account, study, &RiskSettings::default()).await
    }
    fn changes(&self) -> Receiver<Change> {
        self.changes()
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AnalysisArgs {
    account_id: Option<String>,
    symbol: String,
    timeframe: Timeframe,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OverlayArgs {
    account_id: Option<String>,
    symbol: String,
    timeframe: Timeframe,
    /// How many of the newest values of each list, 1 to 500, 50 if missing.
    count: Option<usize>,
}

/// `swept` and `broken` are about levels, `bos` and `choch` about structure.
#[derive(Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum EventKind {
    Swept,
    Broken,
    Bos,
    Choch,
    SpreadHigh,
    SetupActive,
}

impl EventKind {
    fn of(kind: NoteKind) -> Self {
        match kind {
            NoteKind::Swept => Self::Swept,
            NoteKind::Broken => Self::Broken,
            NoteKind::Bos => Self::Bos,
            NoteKind::Choch => Self::Choch,
            NoteKind::SpreadHigh => Self::SpreadHigh,
            NoteKind::SetupActive => Self::SetupActive,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EventArgs {
    account_id: Option<String>,
    symbol: String,
    /// How far to look back, 1 to 30, 7 if missing.
    days: Option<u32>,
    /// All kinds if missing.
    kinds: Option<Vec<EventKind>>,
    /// Only events of this timeframe. Those of levels and of the spread have none.
    timeframe: Option<Timeframe>,
    /// The newest so many, 1 to 500, 100 if missing.
    count: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StudyArgs {
    account_id: Option<String>,
    study: Study,
    /// How many of the newest entries of each list that grows with time, 1 to 500, 50 if missing.
    most: Option<usize>,
}

#[tool_router(router = analysis_tools, vis = "pub(crate)")]
impl Server {
    /// Everything on the analysis page for a symbol and timeframe, as of now: data quality, spread and session, the
    /// matrix of M15, H1, H4 and D1, bias, market structure, liquidity levels, tick volume with VWAP and profile,
    /// volatility, the setup with its checks and plan, risk by the user's own rules, and the latest notes. Null means
    /// unknown. A level is `reached` when the price first goes beyond it, and `broken` once candles keep closing there.
    /// Without `data.clock` the broker's clock is not known yet, and sessions and their levels are missing.
    /// Volume counts ticks, and `delta` is always null. A setup is an idea from past candles, not advice.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn get_analysis(&self, Parameters(p): Parameters<AnalysisArgs>) -> CallToolResult {
        let read = async {
            let a = self.account_id(p.account_id).await?;
            self.clock_known(&a, &p.symbol).await;
            Ok(json!({"analysis": self.analyses.analysis(&a, &p.symbol, p.timeframe).await?}))
        };
        answer(read.await)
    }

    /// What the analysis can draw into a chart, whether or not it is shown: two EMA (lengths in `averages`), VWAP, sessions, levels,
    /// order blocks and fair value gaps, swings, breaks of structure, the range, the zone of an optimal trade entry
    /// (`ote`, 62 to 79 percent of the trend's last move unless the user set others), killzones by New York's clock and the volume profile.
    /// Killzones have the usual hours here, those of the user are inputs of the indicator `sessions`. In `ema50`,
    /// `ema200` and `vwap` the last value belongs to the candle that began at `end`, the one before it to the candle
    /// before. Levels and sessions leave out what is too short for the timeframe, get_analysis has all levels.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn get_overlays(&self, Parameters(p): Parameters<OverlayArgs>) -> CallToolResult {
        let read = async {
            let count = p.count.unwrap_or(50);
            if !(1..=MAX_ROWS).contains(&count) {
                return Err(invalid("count must be 1 to 500"));
            }
            let a = self.account_id(p.account_id).await?;
            self.clock_known(&a, &p.symbol).await;
            let mut o = self.analyses.overlays(&a, &p.symbol, p.timeframe).await?;
            newest(&mut o.ema50, count);
            newest(&mut o.ema200, count);
            newest(&mut o.vwap, count);
            o.swings.sort_by_key(|s| s.time);
            newest(&mut o.swings, count);
            o.breaks.sort_by_key(|b| b.time);
            newest(&mut o.breaks, count);
            Ok(json!({"overlays": o}))
        };
        answer(read.await)
    }

    /// What happened to a symbol within the last days, newest first: levels of the previous day, week and sessions that
    /// were swept or broken, each until the next level of its kind took its place, breaks of structure on H1, H4 and D1,
    /// changes of character also on M15. Complete since `from`. Wide spreads and active setups are only there since
    /// LumenView has been looking at the symbol. Without `clock` the levels of sessions are missing.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn get_market_events(&self, Parameters(p): Parameters<EventArgs>) -> CallToolResult {
        let read = async {
            let (days, count) = (p.days.unwrap_or(7), p.count.unwrap_or(100));
            if !(1..=LONGEST_PERIOD).contains(&days) || !(1..=MAX_ROWS).contains(&count) {
                return Err(invalid("days must be 1 to 30 and count 1 to 500"));
            }
            let a = self.account_id(p.account_id).await?;
            self.clock_known(&a, &p.symbol).await;
            let mut found = self.analyses.events(&a, &p.symbol, days).await?;
            found.events.retain(|n| {
                p.kinds.as_ref().is_none_or(|k| k.contains(&EventKind::of(n.kind)))
                    && p.timeframe.is_none_or(|t| n.timeframe == Some(t))
            });
            let truncated = found.events.len() > count;
            found.events.truncate(count);
            Ok(json!({"from": found.from, "clock": found.clock, "events": found.events, "truncated": truncated}))
        };
        answer(read.await)
    }

    /// Statistics and tools beyond one chart, chosen by `study.tool`: volatility, cones and the expected move,
    /// sessions, seasons and regimes, correlations, currency strength, lead and lag, SMT divergence, exposure of all
    /// positions, Market Profile, anchored VWAP, excursions and Monte Carlo of trades, and from ticks the volume
    /// profile, footprint, cumulative delta, bubbles, flow, pulse and bars without time. Also divergences of delta,
    /// volume and RSI, what became of the setups in the chart with target, stop and time limit (triple barrier), the
    /// equity curve and where its profit came from, and a table to train models with (`dataset`), page by page.
    ///
    /// `result` is null if there is not enough data. `basis.caveats` tells why a result is only an approximation: say
    /// so when you use it. The broker sends no trades, so volume counts price changes, and who bought or sold is
    /// guessed from the direction of the price. Ticks exist only since LumenView runs. For a symbol nobody watched,
    /// the first question begins the recording. Monte Carlo uses only the loss limits the user has set.
    #[tool(annotations(read_only_hint = true, open_world_hint = false))]
    async fn run_study(&self, Parameters(p): Parameters<StudyArgs>) -> CallToolResult {
        let read = async {
            let most = p.most.unwrap_or(50);
            if !(1..=MAX_ROWS).contains(&most) {
                return Err(invalid("most must be 1 to 500"));
            }
            let a = self.account_id(p.account_id).await?;
            let mut studied = self.analyses.study(&a, p.study).await?;
            studied.shorten(most);
            Ok(json!({"study": studied}))
        };
        answer(read.await)
    }
}

impl Server {
    /// Waits a moment for the broker's clock, which is unknown until the first
    /// tick after a login. Until then an analysis lacks all sessions, and an AI
    /// may ask only once. In a closed market there may be no tick.
    async fn clock_known(&self, a: &str, symbol: &str) {
        let known = async || {
            // Errors show up in the question itself.
            let accounts = self.guard.accounts().await.unwrap_or_default();
            accounts.iter().all(|x| x.account_id != a || x.server_utc_offset_minutes.is_some())
        };
        if known().await {
            return;
        }
        let Ok(_ticks) = self.guard.watch(a, &[symbol.to_owned()]).await else { return };
        let end = Instant::now() + CLOCK_WAIT;
        while Instant::now() < end && !known().await {
            sleep(Duration::from_millis(100)).await;
        }
    }
}

fn newest<T>(all: &mut Vec<T>, count: usize) {
    all.drain(..all.len().saturating_sub(count));
}

/// Whether `change` is news about one of the charts.
pub(crate) fn concerns(charts: &[Chart], symbol: &str, timeframe: Timeframe) -> bool {
    charts.iter().any(|c| c.symbol == symbol && c.timeframe == timeframe)
}
