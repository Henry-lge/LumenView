//! Fetches what a question needs. The broker answers one request for candles
//! at a time, and the charts of the user need them as well, so questions wait
//! for each other and rest between two requests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use lumenview_api::{ApiError, Candle, Core, ErrorCode, Event, MAX_CANDLES, Result, Timeframe, Watch};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use tokio::task::AbortHandle;

use super::*;
use crate::build::Units;
use crate::clock::{DAY, HOUR, MINUTE, session};
use crate::label::BarrierRule;
use crate::levels::length;
use crate::risk::RiskSettings;
use crate::types::SessionKind;

const MOST_SYMBOLS: usize = 12;
const MOST_TRADES: usize = 2000;
/// Each may need its own request for candles.
const MOST_EXCURSIONS: usize = 60;
const REST: Duration = Duration::from_millis(30);
/// How old candles may be.
const FRESH: Duration = Duration::from_secs(30);
/// Candles nobody asked for in this time are forgotten.
const IDLE: Duration = Duration::from_secs(600);
/// How long a symbol keeps its quotes after a question about its ticks.
const LISTEN: Duration = Duration::from_secs(3600);
/// All symbols of the program share 50, most of them belong to the user's lists.
const MOST_LISTENED: usize = 5;
const MOST_DAYS: u32 = 3650;
/// Of one symbol for one question.
const MOST_TICKS: usize = 200_000;

fn features() -> Vec<FeatureGroup> {
    use FeatureGroup::*;
    vec![Trend, Volatility, Volume, Time, Zones]
}
fn goal() -> Goal {
    Goal::TripleBarrier(BarrierRule { profit: two(), stop: one(), candles: dozen() })
}
fn m15() -> Timeframe {
    Timeframe::M15
}
fn h1() -> Timeframe {
    Timeframe::H1
}
fn m1() -> Timeframe {
    Timeframe::M1
}
fn window() -> usize {
    100
}
fn lag() -> usize {
    10
}
fn day() -> usize {
    24
}
fn year() -> u32 {
    365
}
fn month() -> usize {
    20
}
fn runs() -> usize {
    5000
}
fn bars() -> usize {
    30
}
fn two() -> f64 {
    2.0
}
fn one() -> f64 {
    1.0
}
fn dozen() -> usize {
    12
}
fn five() -> usize {
    5
}

/// What to work out. Counts beyond what makes sense are cut.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "tool", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Study {
    /// Realized volatility of the last hour, 4 hours and day from M1 candles.
    RealizedVolatility { symbol: String },
    /// How volatile periods of 5 to 120 days were, and where the present one stands.
    VolatilityCones { symbol: String },
    /// How far the price usually goes until the end of the session, from the same hours of the days before.
    ExpectedMove { symbol: String },
    /// Daily ranges, and how often highs and lows of days and sessions are reached and swept, by hour and weekday.
    SessionStatistics { symbol: String },
    /// Change, range and ticks by hour, weekday or month.
    Seasonality { symbol: String, season: Season },
    /// Trend, range or high volatility, from variance ratios, the Hurst exponent and a hidden Markov model.
    Regime {
        symbol: String,
        #[serde(default = "h1")]
        timeframe: Timeframe,
    },
    /// Correlation of 2 to 12 symbols.
    Correlations {
        symbols: Vec<String>,
        #[serde(default = "h1")]
        timeframe: Timeframe,
        /// Candles, 10 to 1000, 100 if missing.
        #[serde(default = "window")]
        window: usize,
    },
    /// The eight major currencies against each other, from their pairs with the dollar.
    CurrencyStrength {
        #[serde(default = "h1")]
        timeframe: Timeframe,
        /// 1 to 1000, 24 if missing.
        #[serde(default = "day")]
        candles: usize,
    },
    /// Whether one symbol moves before the other.
    LeadLag {
        a: String,
        b: String,
        #[serde(default = "m1")]
        timeframe: Timeframe,
        /// In candles, 1 to 50, 10 if missing.
        #[serde(default = "lag")]
        most: usize,
    },
    /// New highs or lows that only one of two related symbols makes.
    SmtDivergence {
        a: String,
        b: String,
        #[serde(default = "m15")]
        timeframe: Timeframe,
    },
    /// What all open positions together bet on, by currency.
    Exposure {},
    /// Market Profile (TPO) of the last days or sessions, with initial balance and single prints.
    MarketProfile {
        symbol: String,
        /// 1 to 30, 5 if missing.
        #[serde(default = "five")]
        days: usize,
        /// Only this part of each day.
        session: Option<SessionKind>,
    },
    /// The average price since a moment, weighted by ticks, with its standard deviation.
    AnchoredVwap {
        symbol: String,
        #[serde(default = "m15")]
        timeframe: Timeframe,
        anchor: Anchor,
    },
    /// How far trades went against and for the user. Without `trades` those of the account.
    Excursions {
        /// How far back, 365 if missing.
        #[serde(default = "year")]
        days: u32,
        trades: Option<Vec<Trade>>,
    },
    /// How likely the user's own loss limits break if the days to come are like those before. Without `trades` those of the account.
    MonteCarlo {
        #[serde(default = "year")]
        days: u32,
        trades: Option<Vec<Trade>>,
        /// Days of trading to look ahead, 1 to 250, 20 if missing.
        #[serde(default = "month")]
        horizon: usize,
        /// 100 to 20000, 5000 if missing.
        #[serde(default = "runs")]
        runs: usize,
        /// A profit in money to reach.
        target: Option<f64>,
        /// Draws so many single trades a day, 1 to 100, instead of whole days.
        trades_per_day: Option<usize>,
        /// Every trade risks so many percent of the balance before it. Counts only trades with a stop loss, in R and without costs.
        risk_per_trade: Option<f64>,
    },
    /// How the account went trade by trade, with money paid in or out left aside, and where its profit came from.
    /// Without `trades` those of the account.
    Equity {
        /// How far back, 365 if missing.
        #[serde(default = "year")]
        days: u32,
        trades: Option<Vec<Trade>>,
        /// After the last of `trades`. Without it the values begin at 0.
        balance: Option<f64>,
    },
    /// Volume profile of the recorded ticks.
    TickProfile {
        symbol: String,
        /// Since when, on the broker's clock. Everything recorded if missing.
        from: Option<i64>,
    },
    /// Ticks up and down at each price, their difference and imbalances.
    Footprint {
        symbol: String,
        #[serde(default = "m1")]
        timeframe: Timeframe,
        /// Bars, 1 to 200, 30 if missing.
        #[serde(default = "bars")]
        count: usize,
        /// Height of a row as a price difference.
        step: Option<f64>,
    },
    /// How fast ticks come and how wide the spread is.
    Flow {
        symbol: String,
        #[serde(default = "m1")]
        timeframe: Timeframe,
        #[serde(default = "bars")]
        count: usize,
    },
    /// Bars made of ticks instead of time.
    TickBars {
        symbol: String,
        rule: BarRule,
        /// 1 to 5000, 100 if missing.
        #[serde(default = "window")]
        count: usize,
    },
    /// Places with many ticks at once, for bubbles in the chart.
    Bubbles {
        symbol: String,
        #[serde(default = "m1")]
        timeframe: Timeframe,
        /// How many candles back, 1 to 500, 100 if missing.
        #[serde(default = "window")]
        count: usize,
        /// Puts the ticks of so many seconds together, 1 to 3600, a fifth of a candle if missing.
        seconds: Option<u32>,
    },
    /// Candles with many ticks that hardly moved the price.
    Absorption {
        symbol: String,
        #[serde(default = "m15")]
        timeframe: Timeframe,
    },
    /// Every sweep of swings, equal highs and lows, and the day before in the chart.
    Sweeps {
        symbol: String,
        #[serde(default = "m15")]
        timeframe: Timeframe,
    },
    /// Ticks up minus ticks down, summed up over each day.
    CumulativeDelta {
        symbol: String,
        #[serde(default = "m1")]
        timeframe: Timeframe,
        /// Bars, 1 to 1000, 100 if missing. At most 10000 minutes.
        #[serde(default = "window")]
        count: usize,
    },
    /// Price against its average and ticks up against down, over 1, 5 and 15 minutes.
    Pulse { symbol: String },
    /// Higher highs and lower lows that cumulative delta, volume or RSI did not follow.
    Divergences {
        symbol: String,
        #[serde(default = "m15")]
        timeframe: Timeframe,
    },
    /// What became of the setups in the chart (sweep and CHoCH, retest of a fair value gap, BOS) if each one were a
    /// trade with a target, a stop and a time limit. The past only, without costs, and no advice.
    TripleBarrier {
        symbol: String,
        #[serde(default = "m15")]
        timeframe: Timeframe,
        /// Distance of the target in average true ranges, 2 if missing.
        #[serde(default = "two")]
        profit: f64,
        /// Distance of the stop in average true ranges, 1 if missing.
        #[serde(default = "one")]
        stop: f64,
        /// Candles until the trade ends anyway, 1 to 1000, 12 if missing.
        #[serde(default = "dozen")]
        candles: usize,
    },
    /// A table to train a model with: features as they were known when each candle closed, a label from the future,
    /// and a split by time with a gap. Read it page by page.
    Dataset {
        symbol: String,
        #[serde(default = "m15")]
        timeframe: Timeframe,
        /// First and last candle, in milliseconds on the broker's clock. The newest 5000 candles if missing. At most
        /// 60000 rows, the newest ones.
        from: Option<i64>,
        to: Option<i64>,
        /// All but `orderflow` if missing.
        #[serde(default = "features")]
        features: Vec<FeatureGroup>,
        /// Triple barrier with 2, 1 and 12 if missing.
        #[serde(default = "goal")]
        goal: Goal,
        /// The first row of this page.
        #[serde(default)]
        start: usize,
        /// Rows, 1 to 5000, 100 if missing.
        #[serde(default = "window")]
        count: usize,
    },
}

/// `None` in it: not enough data to say anything. That is no error.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "tool", content = "result", rename_all = "camelCase")]
pub enum Studied {
    RealizedVolatility(Option<RealizedVolatility>),
    VolatilityCones(Option<Cones>),
    ExpectedMove(Option<ExpectedMove>),
    SessionStatistics(Option<SessionStatistics>),
    Seasonality(Option<Seasonality>),
    Regime(Option<Regime>),
    Correlations(Option<Correlations>),
    CurrencyStrength(Option<Strengths>),
    LeadLag(Option<LeadLag>),
    SmtDivergence(Option<Smt>),
    Exposure(Option<Exposure>),
    MarketProfile(Option<MarketProfile>),
    AnchoredVwap(Option<AnchoredVwap>),
    Excursions(Option<Excursions>),
    MonteCarlo(Option<MonteCarlo>),
    Equity(Option<Equity>),
    TickProfile(Option<TickProfile>),
    Footprint(Option<Footprint>),
    Flow(Option<Flow>),
    TickBars(Option<TickBars>),
    Bubbles(Option<Bubbles>),
    Absorption(Option<Absorption>),
    Sweeps(Option<Sweeps>),
    CumulativeDelta(Option<CumulativeDelta>),
    Pulse(Option<Pulse>),
    Divergences(Option<Divergences>),
    TripleBarrier(Option<TripleBarrier>),
    Dataset(Option<Dataset>),
}

impl Studied {
    /// Cuts lists that grow with time to their newest `most` entries. The basis
    /// still tells what all of it was made of.
    pub fn shorten(&mut self, most: usize) {
        fn newest<T>(all: &mut Vec<T>, most: usize) {
            all.drain(..all.len().saturating_sub(most));
        }
        match self {
            Self::Correlations(Some(x)) => x.rolling.iter_mut().for_each(|r| newest(&mut r.points, most)),
            Self::CurrencyStrength(Some(x)) => {
                newest(&mut x.times, most);
                x.currencies.iter_mut().for_each(|c| newest(&mut c.path, most));
            }
            Self::AnchoredVwap(Some(x)) => {
                newest(&mut x.times, most);
                newest(&mut x.vwap, most);
                newest(&mut x.deviation, most);
            }
            // These have the newest first.
            Self::Excursions(Some(x)) => x.trades.truncate(most),
            Self::Equity(Some(x)) => {
                newest(&mut x.points, most);
                x.days.truncate(most);
            }
            Self::SmtDivergence(Some(x)) => x.divergences.truncate(most),
            Self::Absorption(Some(x)) => x.places.truncate(most),
            Self::Sweeps(Some(x)) => x.sweeps.truncate(most),
            Self::Divergences(Some(x)) => x.divergences.truncate(most),
            Self::TripleBarrier(Some(x)) => x.trades.truncate(most),
            // The next page begins where this one ends.
            Self::Dataset(Some(x)) => x.rows.truncate(most),
            Self::MarketProfile(Some(x)) => newest(&mut x.days, most),
            Self::Footprint(Some(x)) => newest(&mut x.bars, most),
            Self::Flow(Some(x)) => newest(&mut x.slots, most),
            Self::TickBars(Some(x)) => newest(&mut x.bars, most),
            Self::Bubbles(Some(x)) => newest(&mut x.bubbles, most),
            Self::CumulativeDelta(Some(x)) => newest(&mut x.bars, most),
            _ => {}
        }
    }
}

struct Kept {
    asked: Instant,
    used: Instant,
    all: Vec<Candle>,
    /// There is nothing older.
    whole: bool,
}

#[derive(Default)]
struct Recorder {
    account: String,
    task: Option<AbortHandle>,
    tape: Arc<Mutex<Tape>>,
    /// Symbols whose quotes are kept coming.
    watched: HashMap<String, (Instant, Watch)>,
    /// What the archive has from before the tape of a symbol. It never changes.
    older: HashMap<String, Older>,
}

pub(crate) struct Studies {
    core: Arc<dyn Core>,
    /// Held while asking the broker, so that there is one request at a time.
    candles: tokio::sync::Mutex<HashMap<(String, String, Timeframe), Kept>>,
    recorder: Mutex<Recorder>,
    /// Held by the one calculation that may run.
    pub(super) busy: Arc<tokio::sync::Mutex<()>>,
}

/// Everything is fetched, what is left only computes.
type Work = Box<dyn FnOnce() -> Studied + Send>;

/// The part in front of a tape.
struct Older {
    /// Arrival of the first tick of that tape.
    before: Option<i64>,
    from: i64,
    /// Whether something is missing between the two.
    gap: bool,
    ticks: Vec<Tick>,
}

fn joined(mut older: Vec<Tick>, gap: bool, mut tape: Vec<Tick>) -> Vec<Tick> {
    if let Some(first) = tape.first_mut().filter(|_| !older.is_empty()) {
        first.gap |= gap;
    }
    older.append(&mut tape);
    older
}

/// Twice as long as the candles shown, so that there is something usual to compare with.
fn span(tf: Timeframe, count: usize) -> Option<i64> {
    Some((2 * count.clamp(1, 1000) as i64 * length(tf)).max(HOUR))
}

fn work(f: impl FnOnce() -> Studied + Send + 'static) -> Result<Work> {
    Ok(Box::new(f))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn invalid(message: &str) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}

/// How far it is ahead of UTC, as far as known, and what follows from it.
struct Clock {
    utc: i64,
    offset: Option<i64>,
}

impl Clock {
    /// Now on the broker's clock.
    fn server(&self) -> i64 {
        self.utc + self.offset.unwrap_or(0)
    }
}

impl Drop for Studies {
    fn drop(&mut self) {
        if let Some(task) = &lock(&self.recorder).task {
            task.abort();
        }
    }
}

impl Studies {
    pub fn new(core: Arc<dyn Core>) -> Self {
        Self { core, candles: tokio::sync::Mutex::default(), recorder: Mutex::default(), busy: Arc::default() }
    }

    /// Records every quote that comes anyway, from now on. Asks the broker for
    /// nothing. Calling it again changes nothing.
    pub fn record(&self, a: &str) {
        let mut r = lock(&self.recorder);
        r.watched.retain(|_, w| w.0.elapsed() < LISTEN);
        if r.account == a && r.task.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        let Ok(mut events) = self.core.events(a) else { return };
        if let Some(old) = r.task.take() {
            old.abort();
        }
        if r.account != a {
            // An old task may still hold the old tape.
            r.tape = Arc::default();
            r.watched.clear();
            r.older.clear();
            r.account = a.into();
        } else {
            lock(&r.tape).interrupt();
        }
        let tape = r.tape.clone();
        let task = tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(Event::Quote(q)) => lock(&tape).add(&q),
                    Ok(Event::Connection(_)) | Err(RecvError::Lagged(_)) => lock(&tape).interrupt(),
                    Ok(_) => {}
                    Err(RecvError::Closed) => return,
                }
            }
        });
        r.task = Some(task.abort_handle());
    }

    /// Recorded ticks since `from`. The archive gives those of the last `span`
    /// before the newest one, `None` for as many as fit. Keeps the quotes of
    /// the symbol coming for a while.
    pub(super) async fn ticks(&self, a: &str, symbol: &str, from: i64, span: Option<i64>) -> Result<Vec<Tick>> {
        self.record(a);
        let listens = {
            let mut r = lock(&self.recorder);
            r.watched.get_mut(symbol).map(|w| w.0 = Instant::now()).is_some()
        };
        if !listens {
            let watch = self.core.watch(a, &[symbol.into()]).await?;
            let mut r = lock(&self.recorder);
            if r.account == a {
                if r.watched.len() >= MOST_LISTENED
                    && let Some(oldest) = r.watched.iter().min_by_key(|w| w.1.0).map(|w| w.0.clone())
                {
                    r.watched.remove(&oldest);
                }
                r.watched.insert(symbol.into(), (Instant::now(), watch));
            }
        }
        let tape = {
            let r = lock(&self.recorder);
            let tape = lock(&r.tape);
            tape.read(symbol, 0)
        };
        let mut all = self.with_older(a, symbol, from, span, tape).await;
        all.drain(..all.partition_point(|t| t.time < from));
        Ok(all)
    }

    /// Puts what the archive has in front of the tape. Without an archive the tape is all there is.
    async fn with_older(&self, a: &str, symbol: &str, from: i64, span: Option<i64>, mut tape: Vec<Tick>) -> Vec<Tick> {
        let room = MOST_TICKS.saturating_sub(tape.len());
        let first = tape.first().copied();
        // Of the same second some can be in both.
        let to = first.map_or(i64::MAX, |t| t.time.saturating_add(1));
        let newest = match tape.last() {
            Some(t) => Some(t.time),
            None => match self.core.ticks(a, symbol, from, to, 1).await {
                Ok(r) => r.ticks.last().map(|t| t.time),
                Err(_) => None,
            },
        };
        let Some(newest) = newest else { return tape };
        let begin = span.map_or(from, |s| from.max(newest.saturating_sub(s)));
        if room == 0 || first.is_some_and(|t| t.time < begin) {
            return tape;
        }
        let since = first.map(|t| t.at);
        if let Some(older) = lock(&self.recorder).older.get(symbol).filter(|o| since.is_some() && o.before == since) {
            // The longest question so far has the answer to the shorter ones.
            if older.from <= begin {
                let part = &older.ticks[older.ticks.partition_point(|t| t.time < begin)..];
                return joined(part.to_vec(), older.gap, tape);
            }
        }
        let Ok(mut found) = self.core.ticks(a, symbol, begin, to, room).await else { return tape };
        // The first one of the tape is in the archive as well, and only there it says whether something is missing before it.
        let same =
            first.and_then(|f| found.ticks.iter().position(|t| t.at == f.at && t.bid == f.bid && t.ask == f.ask));
        let gap = same.is_none_or(|i| found.ticks[i].gap.is_some());
        found.ticks.truncate(same.unwrap_or(found.ticks.len()));
        if let Some(since) = since {
            found.ticks.retain(|t| t.at <= since);
        }
        let ticks: Vec<Tick> = found
            .ticks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                // Where the answer begins nothing is missing, unless something could not be read.
                let gap = if i == 0 { found.damaged } else { t.gap.is_some() };
                Tick { time: t.time, at: t.at, bid: t.bid, ask: t.ask, gap }
            })
            .collect();
        if since.is_some() {
            let mut r = lock(&self.recorder);
            if r.account == a {
                r.older.insert(symbol.into(), Older { before: since, from: begin, gap, ticks: ticks.clone() });
            }
        } else {
            tape.clear();
        }
        joined(ticks, gap, tape)
    }

    /// The newest `count` candles, ascending, or all there are.
    async fn candles(&self, a: &str, symbol: &str, tf: Timeframe, count: usize) -> Result<Vec<Candle>> {
        let mut all = self.candles.lock().await;
        all.retain(|k, v| k.0 == a && v.used.elapsed() < IDLE);
        let key = (a.to_owned(), symbol.to_owned(), tf);
        let newest = |c: &[Candle]| c[c.len().saturating_sub(count)..].to_vec();
        if let Some(kept) = all.get_mut(&key).filter(|k| k.whole || k.all.len() >= count) {
            kept.used = Instant::now();
            if kept.asked.elapsed() >= FRESH {
                let few = 5 + kept.asked.elapsed().as_millis() as i64 / length(tf);
                let new = self.fetch(a, symbol, tf, None, few.min(MAX_CANDLES.into()) as u32).await?;
                let joins = new.first().zip(kept.all.last()).is_none_or(|(n, k)| n.time <= k.time);
                if joins {
                    if let Some(first) = new.first() {
                        kept.all.truncate(kept.all.partition_point(|k| k.time < first.time));
                    }
                    kept.all.extend(new);
                    kept.asked = Instant::now();
                    return Ok(newest(&kept.all));
                }
            } else {
                return Ok(newest(&kept.all));
            }
        }
        let asked = Instant::now();
        let mut out: Vec<Candle> = Vec::new();
        let mut whole = false;
        while out.len() < count {
            let page = (count - out.len()).min(MAX_CANDLES as usize) as u32;
            let mut older = self.fetch(a, symbol, tf, out.first().map(|k| k.time), page).await?;
            if let Some(first) = out.first() {
                older.retain(|k| k.time < first.time);
            }
            whole = older.is_empty();
            if whole {
                break;
            }
            older.append(&mut out);
            out = older;
        }
        all.insert(key, Kept { asked, used: asked, all: out.clone(), whole });
        Ok(out)
    }

    async fn fetch(&self, a: &str, symbol: &str, tf: Timeframe, to: Option<i64>, count: u32) -> Result<Vec<Candle>> {
        let began = Instant::now();
        let got = self.core.candles(a, symbol, tf, to, count).await;
        // The chart of the user goes first, a slow broker gets longer rests.
        tokio::time::sleep(began.elapsed().clamp(REST, Duration::from_secs(1))).await;
        got
    }

    /// For many symbols one unknown name must not spoil the rest.
    async fn several(
        &self,
        a: &str,
        symbols: Vec<String>,
        tf: Timeframe,
        n: usize,
    ) -> Result<Vec<(String, Vec<Candle>)>> {
        let mut out = Vec::new();
        for s in symbols {
            let c = match self.candles(a, &s, tf, n).await {
                Err(e) if e.code == ErrorCode::UnknownSymbol => vec![],
                other => other?,
            };
            out.push((s, c));
        }
        Ok(out)
    }

    async fn units(&self, a: &str, symbol: &str) -> Result<Units> {
        let all = self.core.symbols(a).await?;
        let found = all.iter().find(|s| s.name == symbol);
        let found = found.ok_or_else(|| ApiError::new(ErrorCode::UnknownSymbol, "no such symbol"))?;
        Ok(Units::of(symbol, found.digits))
    }

    async fn clock(&self, a: &str) -> Result<Clock> {
        let account = self.core.accounts().await?.into_iter().find(|x| x.account_id == a);
        let offset = account.and_then(|x| x.server_utc_offset_minutes).map(|o| i64::from(o) * MINUTE);
        Ok(Clock { utc: crate::service::utc(), offset })
    }

    /// Those given, or the closed trades of the account.
    async fn trades(&self, a: &str, given: Option<Vec<Trade>>, days: u32) -> Result<Vec<Trade>> {
        if let Some(mut given) = given {
            let good = |t: &Trade| {
                let numbers = [t.volume, t.open_price, t.close_price];
                numbers.iter().all(|v| v.is_finite() && *v > 0.0)
                    && t.profit.is_finite()
                    && t.close_time >= t.open_time
                    && t.stop_loss.is_none_or(|v| v.is_finite() && v > 0.0)
            };
            if given.len() > MOST_TRADES || !given.iter().all(good) {
                return Err(invalid(
                    "at most 2000 trades, with prices and volumes above 0, each closed after it was opened",
                ));
            }
            given.sort_by_key(|t| t.close_time);
            return Ok(given);
        }
        let now = self.clock(a).await?.server();
        let from = now - i64::from(days.clamp(1, MOST_DAYS)) * DAY;
        let mut all = trades_of(&self.core.deals(a, from, now + DAY).await?);
        all.drain(..all.len().saturating_sub(MOST_TRADES));
        Ok(all)
    }

    async fn excursions(&self, a: &str, trades: Vec<Trade>) -> Result<Option<Excursions>> {
        let symbols = self.core.symbols(a).await?;
        let now = self.clock(a).await?.server();
        let (mut out, mut skipped) = (Vec::new(), trades.len().saturating_sub(MOST_EXCURSIONS));
        // Neighbours in time share candles.
        let mut last: Option<(String, Timeframe, i64, Vec<Candle>)> = None;
        for t in trades.iter().rev().take(MOST_EXCURSIONS) {
            let Some(info) = symbols.iter().find(|s| s.name == t.symbol) else {
                skipped += 1;
                continue;
            };
            let tf = frame(t);
            let fits = |l: &(String, Timeframe, i64, Vec<Candle>)| {
                l.0 == t.symbol && l.1 == tf && l.3.first().is_some_and(|k| k.time <= t.open_time) && t.close_time < l.2
            };
            if !last.as_ref().is_some_and(fits) {
                let end = t.close_time + length(tf);
                let _one = self.candles.lock().await;
                // Finer candles than M5 do not go back forever, but a missing one only skips this trade.
                let c = self.fetch(a, &t.symbol, tf, Some(end.min(now + DAY)), 1500).await?;
                last = Some((t.symbol.clone(), tf, end, c));
            }
            let units = Units::of(&t.symbol, info.digits);
            match last.as_ref().and_then(|l| excursion(t, &l.3, tf, units)) {
                Some(e) => out.push(e),
                None => skipped += 1,
            }
        }
        Ok(excursions(out, skipped))
    }

    pub async fn study(&self, a: &str, study: Study, rules: &RiskSettings) -> Result<Studied> {
        self.record(a);
        let work = self.gather(a, study, rules).await?;
        self.compute(work).await
    }

    /// Orders and heartbeats share the few threads of the program, so nothing
    /// that takes long may run on them. The lock goes along, because the work
    /// goes on even if nobody waits for it any more.
    pub(super) async fn compute<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        let one = self.busy.clone().lock_owned().await;
        let done = tokio::task::spawn_blocking(move || {
            let _one = one;
            work()
        });
        done.await.map_err(|_| ApiError::new(ErrorCode::Internal, "the calculation failed"))
    }

    async fn gather(&self, a: &str, study: Study, rules: &RiskSettings) -> Result<Work> {
        let reading = rules.reading;
        match study {
            Study::RealizedVolatility { symbol } => {
                let units = self.units(a, &symbol).await?;
                let c = self.candles(a, &symbol, Timeframe::M1, 10_000).await?;
                work(move || Studied::RealizedVolatility(realized(&c, units)))
            }
            Study::VolatilityCones { symbol } => {
                let c = self.candles(a, &symbol, Timeframe::D1, 1000).await?;
                work(move || Studied::VolatilityCones(cones(&c)))
            }
            Study::ExpectedMove { symbol } => {
                let units = self.units(a, &symbol).await?;
                let c = self.candles(a, &symbol, Timeframe::M15, 5000).await?;
                let clock = self.clock(a).await?;
                let until = session_end(clock.utc, clock.offset, &reading.hours);
                // Without the clock the time of day is unknown.
                let price = c.last().map(|k| k.close).filter(|_| clock.offset.is_some());
                work(move || Studied::ExpectedMove(price.and_then(|p| expected(&c, p, clock.server(), until, units))))
            }
            Study::SessionStatistics { symbol } => {
                let units = self.units(a, &symbol).await?;
                let d1 = self.candles(a, &symbol, Timeframe::D1, 500).await?;
                let m15 = self.candles(a, &symbol, Timeframe::M15, 10_000).await?;
                let offset = self.clock(a).await?.offset;
                work(move || {
                    let (basis, sweeps, asia_sweeps) = sweeps(&m15, offset, reading.back, &reading.hours);
                    let days = day_ranges(&d1, units);
                    let any = days.is_some() || !sweeps.is_empty();
                    Studied::SessionStatistics(any.then_some(SessionStatistics { days, sweeps, asia_sweeps, basis }))
                })
            }
            Study::Seasonality { symbol, season } => {
                let units = self.units(a, &symbol).await?;
                let (tf, count) = match season {
                    Season::Hour => (Timeframe::H1, 5000),
                    Season::Weekday => (Timeframe::D1, 1000),
                    Season::Month => (Timeframe::MN1, 300),
                };
                let c = self.candles(a, &symbol, tf, count).await?;
                work(move || Studied::Seasonality(seasonality(&c, season, units)))
            }
            Study::Regime { symbol, timeframe } => {
                let c = self.candles(a, &symbol, timeframe, 1000).await?;
                work(move || Studied::Regime(regime(&c, timeframe)))
            }
            Study::Correlations { mut symbols, timeframe, window } => {
                let mut seen = std::collections::HashSet::new();
                symbols.retain(|s| seen.insert(s.clone()));
                if !(2..=MOST_SYMBOLS).contains(&symbols.len()) {
                    return Err(invalid("needs 2 to 12 different symbols"));
                }
                let window = window.clamp(10, 1000);
                let all = self.several(a, symbols, timeframe, 3 * window + 50).await?;
                work(move || Studied::Correlations(correlations(&all, timeframe, window)))
            }
            Study::CurrencyStrength { timeframe, candles } => {
                let names: Vec<String> = self.core.symbols(a).await?.into_iter().map(|s| s.name).collect();
                let candles = candles.clamp(1, 1000);
                let mut pairs = Vec::new();
                for (currency, pair, dollar_first) in DOLLAR_PAIRS {
                    // The plain name first, then the shortest with an ending of the broker.
                    let same = |n: &&String| exposure::currencies(n) == exposure::currencies(pair);
                    let c = match names.iter().filter(same).min_by_key(|n| n.len()) {
                        Some(name) => self.candles(a, name, timeframe, candles + 20).await?,
                        None => vec![],
                    };
                    pairs.push((currency, dollar_first, c));
                }
                work(move || Studied::CurrencyStrength(strengths(&pairs, timeframe, candles)))
            }
            Study::LeadLag { a: x, b: y, timeframe, most } => {
                let c = self.candles(a, &x, timeframe, 2000).await?;
                let d = self.candles(a, &y, timeframe, 2000).await?;
                work(move || Studied::LeadLag(lead_lag((&x, &c), (&y, &d), timeframe, most)))
            }
            Study::SmtDivergence { a: x, b: y, timeframe } => {
                let c = self.candles(a, &x, timeframe, 500).await?;
                let d = self.candles(a, &y, timeframe, 500).await?;
                work(move || Studied::SmtDivergence(smt((&x, &c), (&y, &d), timeframe, &reading)))
            }
            Study::Exposure {} => {
                let positions = self.core.positions(a).await?;
                let symbols = self.core.symbols(a).await?;
                let account = self.core.accounts().await?.into_iter().find(|x| x.account_id == a);
                let currency = account.map_or_else(String::new, |x| x.currency);
                work(move || Studied::Exposure(Some(exposure(&positions, &symbols, &currency))))
            }
            Study::MarketProfile { symbol, days, session: part } => {
                let units = self.units(a, &symbol).await?;
                let days = days.clamp(1, 30);
                let clock = self.clock(a).await?;
                let within = match (part, clock.offset) {
                    (None, _) => None,
                    (Some(kind), Some(offset)) => {
                        let (from, to) = session(kind, clock.utc.div_euclid(DAY) * DAY, &reading.hours);
                        let begin = (from + offset).rem_euclid(DAY);
                        Some((begin, begin + to - from))
                    }
                    (Some(_), None) => return work(|| Studied::MarketProfile(None)),
                };
                // Weekends have none, so this is enough.
                let c = self.candles(a, &symbol, Timeframe::M30, (days + 2) * 48).await?;
                work(move || {
                    let mut out = if c.is_empty() {
                        None
                    } else {
                        market_profile(&c, days, within, clock.server(), units.digits, reading.area)
                    };
                    if let (Some(out), true) = (&mut out, within.is_some()) {
                        out.basis.caveats.push(Caveat::ClockShift);
                    }
                    Studied::MarketProfile(out)
                })
            }
            Study::AnchoredVwap { symbol, timeframe, anchor } => {
                let units = self.units(a, &symbol).await?;
                let offset = self.clock(a).await?.offset;
                let m15 = match anchor {
                    Anchor::Session { .. } => self.candles(a, &symbol, Timeframe::M15, 1000).await?,
                    _ => vec![],
                };
                let c = self.candles(a, &symbol, timeframe, MAX_CANDLES as usize).await?;
                work(move || {
                    let from = resolve(anchor, &c, &m15, offset, &reading);
                    Studied::AnchoredVwap(from.and_then(|from| anchored(&c, timeframe, from, units.digits)))
                })
            }
            Study::Excursions { days, trades } => {
                let trades = self.trades(a, trades, days).await?;
                let done = self.excursions(a, trades).await?;
                work(move || Studied::Excursions(done))
            }
            Study::MonteCarlo { days, trades, horizon, runs, target, trades_per_day, risk_per_trade } => {
                if target.is_some_and(|t| !t.is_finite() || t <= 0.0) {
                    return Err(invalid("target must be above 0"));
                }
                if trades_per_day == Some(0) {
                    return Err(invalid("tradesPerDay must be at least 1"));
                }
                if risk_per_trade.is_some_and(|r| !(r > 0.0 && r <= 100.0)) {
                    return Err(invalid("riskPerTrade must be above 0 and at most 100 percent"));
                }
                let of = Simulation { horizon, runs, target, trades_per_day, risk_per_trade };
                let trades = self.trades(a, trades, days).await?;
                let account = self.core.accounts().await?.into_iter().find(|x| x.account_id == a);
                let balance = account.and_then(|x| x.balance).ok_or_else(|| {
                    ApiError::new(ErrorCode::Unconfirmed, "the balance of the account is not known for certain")
                })?;
                let rules = rules.clone();
                work(move || Studied::MonteCarlo(monte_carlo(&trades, &rules, balance, of)))
            }
            Study::Equity { days, trades, balance } => {
                if balance.is_some_and(|b| !b.is_finite()) {
                    return Err(invalid("balance must be a number"));
                }
                let clock = self.clock(a).await?;
                let (trades, balance) = if trades.is_some() {
                    (self.trades(a, trades, days).await?, balance)
                } else {
                    let now = clock.server();
                    let from = now - i64::from(days.clamp(1, MOST_DAYS)) * DAY;
                    let deals = self.core.deals(a, from, now + DAY).await?;
                    let account = self.core.accounts().await?.into_iter().find(|x| x.account_id == a);
                    let mut trades = trades_of(&deals);
                    trades.drain(..trades.len().saturating_sub(MOST_TRADES));
                    (trades, account.and_then(|x| x.balance))
                };
                work(move || Studied::Equity(equity(&trades, balance, (clock.utc, clock.offset), &reading.hours)))
            }
            Study::TickProfile { symbol, from } => {
                let (units, t, m1) = self.recorded(a, &symbol, from.unwrap_or(0), None).await?;
                work(move || Studied::TickProfile(recorded_profile(&t, &m1, units.digits, &reading)))
            }
            Study::Footprint { symbol, timeframe, count, step } => {
                let (units, t, m1) = self.recorded(a, &symbol, 0, span(timeframe, count)).await?;
                work(move || {
                    let any = !t.is_empty();
                    Studied::Footprint(
                        any.then(|| footprint(&t, &m1, timeframe, count, step, units.digits, &reading)).flatten(),
                    )
                })
            }
            Study::Flow { symbol, timeframe, count } => {
                let (units, t, m1) = self.recorded(a, &symbol, 0, span(timeframe, count)).await?;
                work(move || Studied::Flow(flow(&t, &m1, timeframe, count, units)))
            }
            Study::TickBars { symbol, rule, count } => {
                let (units, t, m1) = self.recorded(a, &symbol, 0, None).await?;
                work(move || Studied::TickBars(tick_bars(&t, &m1, rule, count, units.digits)))
            }
            Study::Bubbles { symbol, timeframe, count, seconds } => {
                if seconds.is_some_and(|s| !(1..=3600).contains(&s)) {
                    return Err(invalid("seconds must be from 1 to 3600"));
                }
                let (units, t, m1) = self.recorded(a, &symbol, 0, span(timeframe, count)).await?;
                work(move || Studied::Bubbles(bubbles(&t, &m1, timeframe, count, seconds, units.digits, &reading)))
            }
            Study::Absorption { symbol, timeframe } => {
                let c = self.candles(a, &symbol, timeframe, 2000).await?;
                work(move || Studied::Absorption(absorption(&c, timeframe, &reading)))
            }
            Study::Sweeps { symbol, timeframe } => {
                let units = self.units(a, &symbol).await?;
                let c = self.candles(a, &symbol, timeframe, 2000).await?;
                work(move || Studied::Sweeps(sweep_events(&c, timeframe, units, &reading)))
            }
            Study::CumulativeDelta { symbol, timeframe, count } => {
                let units = self.units(a, &symbol).await?;
                // One day more, so that the sum of the first day shown begins at midnight if possible.
                let minutes = count.clamp(1, 1000) as i64 * length(timeframe) / MINUTE + DAY / MINUTE;
                let t = self.ticks(a, &symbol, 0, Some(minutes.min(10_000) * MINUTE)).await?;
                let m1 = self.candles(a, &symbol, Timeframe::M1, minutes.min(10_000) as usize).await?;
                work(move || Studied::CumulativeDelta(cumulative_delta(&t, &m1, timeframe, count, units.digits)))
            }
            Study::Divergences { symbol, timeframe } => {
                let c = self.candles(a, &symbol, timeframe, 1000).await?;
                // The sum of ticks begins anew each day, so longer candles have none to compare.
                let delta = if length(timeframe) <= 60 * MINUTE {
                    let units = self.units(a, &symbol).await?;
                    let t = self.ticks(a, &symbol, 0, Some(10_000 * MINUTE)).await?;
                    let m1 = self.candles(a, &symbol, Timeframe::M1, 10_000).await?;
                    Some((t, m1, units.digits))
                } else {
                    None
                };
                work(move || {
                    let delta = delta.and_then(|(t, m1, digits)| cumulative_delta(&t, &m1, timeframe, 1000, digits));
                    Studied::Divergences(divergences(&c, delta.as_ref(), timeframe, &reading))
                })
            }
            Study::TripleBarrier { symbol, timeframe, profit, stop, candles } => {
                let rule = BarrierRule { profit, stop, candles };
                if !rule.valid() {
                    return Err(invalid("profit and stop must be above 0 and at most 100, candles 1 to 1000"));
                }
                let units = self.units(a, &symbol).await?;
                let t = self.ticks(a, &symbol, 0, None).await?;
                let c = self.candles(a, &symbol, timeframe, 5000).await?;
                work(move || Studied::TripleBarrier(setups(&c, &t, timeframe, rule, units, &reading)))
            }
            Study::Dataset { symbol, timeframe, from, to, features, goal, start, count } => {
                if !goal.valid() {
                    return Err(invalid("profit and stop must be above 0 and at most 100, candles 1 to 1000"));
                }
                let clock = self.clock(a).await?;
                let units = self.units(a, &symbol).await?;
                // Weekends have no candles, so there are always enough before the first row.
                let since = |from: i64| ((clock.server() - from).max(0) / length(timeframe)) as usize + 1;
                let rows = from.map_or(5000, since).clamp(1, MOST_ROWS);
                let c = self.candles(a, &symbol, timeframe, rows + LEAD).await?;
                let from = from.unwrap_or_else(|| c.get(c.len().saturating_sub(rows)).map_or(0, |k| k.time));
                let delta = if features.contains(&FeatureGroup::Orderflow) && length(timeframe) <= 60 * MINUTE {
                    let t = self.ticks(a, &symbol, 0, Some(10_000 * MINUTE)).await?;
                    let m1 = self.candles(a, &symbol, Timeframe::M1, 10_000).await?;
                    Some((t, m1))
                } else {
                    None
                };
                let page = Page { from, to: to.unwrap_or(i64::MAX), start, count: count.clamp(1, 5000) };
                work(move || {
                    let delta = delta.and_then(|(t, m1)| cumulative_delta(&t, &m1, timeframe, 1000, units.digits));
                    let now = (clock.utc, clock.offset);
                    Studied::Dataset(dataset(&c, delta.as_ref(), timeframe, &features, goal, page, now, &reading))
                })
            }
            Study::Pulse { symbol } => {
                let (units, t, m1) = self.recorded(a, &symbol, 0, Some(4 * HOUR)).await?;
                work(move || Studied::Pulse(pulse(&t, &m1, units)))
            }
        }
    }

    /// The ticks of a symbol, and candles of the same time to compare with.
    async fn recorded(
        &self,
        a: &str,
        symbol: &str,
        from: i64,
        span: Option<i64>,
    ) -> Result<(Units, Vec<Tick>, Vec<Candle>)> {
        let units = self.units(a, symbol).await?;
        let t = self.ticks(a, symbol, from, span).await?;
        let minutes = t.first().zip(t.last()).map_or(0, |(x, y)| (y.time - x.time) / MINUTE + 3);
        // Two whole minutes at least, or there is nothing to compare.
        let m1 = if minutes < 5 {
            vec![]
        } else {
            self.candles(a, symbol, Timeframe::M1, minutes.min(5000) as usize).await?
        };
        Ok((units, t, m1))
    }
}
