//! Looks through many symbols for what stands out. All of LumenView shares
//! one connection to the broker, so this asks for one symbol after the other
//! and rests in between.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lumenview_api::{Candle, Core, ErrorCode, Timeframe};
use serde::Serialize;
use tokio::task::AbortHandle;

use crate::clock::DAY;
use crate::levels::{length, swept};
use crate::reading::Reading;
use crate::series::{atr, closed, closes, ema, last, rsi};
use crate::structure::find;
use crate::types::{BreakKind, LevelKind, StructureState};

/// At least so many, and three times as many as the long average has. It begins with the first ones, and with fewer
/// after them they would still pull it to their side.
const CANDLES: usize = 300;
/// Signals older than this many candles are not told.
const RECENT: usize = 20;
/// At least this long, and as long as the last answer took, nothing is asked.
const REST: Duration = Duration::from_millis(30);
const LONGEST_REST: Duration = Duration::from_secs(1);
/// Between two attempts without a connection.
const PAUSE: Duration = Duration::from_secs(5);
const ATTEMPTS: u32 = 24;
/// After so many failures in a row the rest will fail as well.
const MOST_FAILURES: u32 = 10;

/// Something that happened at a price.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Signal<K> {
    pub kind: K,
    /// Up: speaks for rising prices, like a low that was swept.
    pub up: bool,
    pub price: f64,
    /// Closed candles since then, 0 for the newest one.
    pub ago: usize,
}

/// What stands out about one symbol, by closed candles. Unknown is `None`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub symbol: String,
    /// Begin of the newest candle on the server's clock, and when it was asked for.
    pub time: i64,
    pub at: i64,
    /// Of the newest candle, also if it still runs.
    pub price: f64,
    /// Against the close of the day before, in percent.
    pub change: Option<f64>,
    pub rsi: Option<f64>,
    /// The average range of a candle, in percent of the price.
    pub atr: Option<f64>,
    /// Ticks of the newest closed candle against the 20 before it.
    pub volume: Option<f64>,
    pub trend: Option<StructureState>,
    /// Whether it closed above the long average (EMA), of 200 candles unless the user set another.
    pub above: Option<bool>,
    pub sweep: Option<Signal<LevelKind>>,
    /// `break` is a word of the language.
    #[serde(rename = "break")]
    pub broke: Option<Signal<BreakKind>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScanState {
    /// Nothing was looked for yet.
    Idle,
    Running,
    /// Without a connection. It goes on by itself.
    Waiting,
    Done,
    /// By the user.
    Stopped,
    /// Too many requests failed.
    Failed,
}

/// How far the scan is, with the findings the asker does not have yet.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    /// Another number means another scan, whose findings begin at 0.
    pub id: u64,
    pub state: ScanState,
    pub timeframe: Option<Timeframe>,
    /// When it began and ended, in milliseconds.
    pub began: i64,
    pub ended: Option<i64>,
    pub total: usize,
    /// Symbols that were asked for, with those that gave nothing.
    pub done: usize,
    /// Without an answer or without enough candles.
    pub empty: usize,
    /// Which findings follow.
    pub from: usize,
    pub findings: Vec<Finding>,
}

/// Timeframes whose candles tell the change of the day.
pub const SCANNED: [Timeframe; 6] =
    [Timeframe::M5, Timeframe::M15, Timeframe::M30, Timeframe::H1, Timeframe::H4, Timeframe::D1];

/// Runs one scan at a time. Clones share it.
#[derive(Clone)]
pub struct Scanner(Arc<Inner>);

struct Inner {
    core: Arc<dyn Core>,
    run: Mutex<Run>,
}

struct Run {
    account: String,
    scan: Scan,
    task: Option<AbortHandle>,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Scanner {
    pub fn new(core: Arc<dyn Core>) -> Self {
        Self(Arc::new(Inner { core, run: Mutex::new(Run { account: String::new(), scan: Scan::none(), task: None }) }))
    }

    /// Ends the scan before. `false`: not with this timeframe or without symbols.
    pub fn start(&self, account: &str, symbols: Vec<String>, timeframe: Timeframe, reading: Reading) -> bool {
        if symbols.is_empty() || !SCANNED.contains(&timeframe) {
            return false;
        }
        let mut run = self.run();
        run.task.take().inspect(AbortHandle::abort);
        run.account = account.into();
        run.scan = Scan {
            // Not from 1, so that a page which outlived the program notices.
            id: (run.scan.id + 1).max(now() as u64),
            state: ScanState::Running,
            timeframe: Some(timeframe),
            began: now(),
            ended: None,
            total: symbols.len(),
            done: 0,
            empty: 0,
            from: 0,
            findings: vec![],
        };
        let (id, me, account) = (run.scan.id, self.clone(), account.to_owned());
        run.task =
            Some(tokio::spawn(async move { me.work(id, &account, symbols, timeframe, &reading).await }).abort_handle());
        true
    }

    /// Keeps what was found.
    pub fn stop(&self) {
        let mut run = self.run();
        if let Some(task) = run.task.take() {
            task.abort();
            run.scan.end(ScanState::Stopped);
        }
    }

    /// The scan of this account, with its findings from the one numbered `from` on if the asker means scan `id`.
    pub fn read(&self, account: &str, id: u64, from: usize) -> Scan {
        let run = self.run();
        if run.account != account {
            return Scan::none();
        }
        let all = &run.scan.findings;
        let from = if id == run.scan.id { from.min(all.len()) } else { 0 };
        Scan { from, findings: all[from..].to_vec(), ..run.scan }
    }

    fn run(&self) -> MutexGuard<'_, Run> {
        self.0.run.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes scan `id`, unless another one began.
    fn change(&self, id: u64, f: impl FnOnce(&mut Scan)) {
        let mut run = self.run();
        if run.scan.id == id {
            f(&mut run.scan);
            if run.scan.ended.is_some() {
                run.task = None;
            }
        }
    }

    async fn work(&self, id: u64, account: &str, symbols: Vec<String>, tf: Timeframe, reading: &Reading) {
        let count = CANDLES.max(3 * reading.slow) as u32;
        let mut failures = 0;
        for symbol in symbols {
            let mut attempts = 0;
            let (found, took) = loop {
                let began = Instant::now();
                match self.0.core.candles(account, &symbol, tf, None, count).await {
                    Ok(candles) => {
                        failures = 0;
                        break (examine(&symbol, &candles, tf, now(), reading), began.elapsed());
                    }
                    Err(e) if e.code == ErrorCode::NotConnected && attempts < ATTEMPTS => {
                        attempts += 1;
                        self.change(id, |s| s.state = ScanState::Waiting);
                        tokio::time::sleep(PAUSE).await;
                    }
                    Err(e) => {
                        failures += 1;
                        if e.code == ErrorCode::NotConnected || failures >= MOST_FAILURES {
                            return self.change(id, |s| s.end(ScanState::Failed));
                        }
                        break (None, began.elapsed());
                    }
                }
            };
            self.change(id, |s| {
                s.state = ScanState::Running;
                s.done += 1;
                match found {
                    Some(f) => s.findings.push(f),
                    None => s.empty += 1,
                }
            });
            tokio::time::sleep(took.clamp(REST, LONGEST_REST)).await;
        }
        self.change(id, |s| s.end(ScanState::Done));
    }
}

impl Scan {
    fn none() -> Self {
        Self {
            id: 0,
            state: ScanState::Idle,
            timeframe: None,
            began: 0,
            ended: None,
            total: 0,
            done: 0,
            empty: 0,
            from: 0,
            findings: vec![],
        }
    }

    fn end(&mut self, state: ScanState) {
        self.state = state;
        self.ended = Some(now());
    }
}

/// `None` without enough candles to say anything.
pub fn examine(symbol: &str, all: &[Candle], tf: Timeframe, at: i64, reading: &Reading) -> Option<Finding> {
    let c = closed(all);
    let (newest, last_closed) = (all.last()?, c.last()?);
    if c.len() < 30 {
        return None;
    }
    let today = newest.time.div_euclid(DAY) * DAY;
    let before = all.iter().rfind(|k| k.time < today).map(|k| k.close).filter(|v| *v > 0.0);
    let found = find(c, reading);
    let ranges = atr(c, 14);
    let average = ema(&closes(c), reading.slow).last().copied().filter(|v| v.is_finite());
    let recent = |i: usize| (c.len() - 1 - i <= RECENT).then(|| c.len() - 1 - i);
    let broke = found.breaks.last().and_then(|b| {
        let up = b.info.direction == crate::types::Direction::Up;
        Some(Signal { kind: b.info.kind, up, price: b.info.price, ago: recent(b.at)? })
    });
    let (_, earlier) = c.split_last()?;
    let ticks = &earlier[earlier.len().saturating_sub(20)..];
    let usual = ticks.iter().map(|k| k.tick_volume as f64).sum::<f64>() / ticks.len() as f64;
    let sweep = swept(c, &found.pivots, last(&ranges).unwrap_or(0.0), length(tf) < DAY, reading)
        .and_then(|(level, i)| Some(Signal { kind: level.kind, up: !level.high, price: level.price, ago: recent(i)? }));
    Some(Finding {
        symbol: symbol.into(),
        time: newest.time,
        at,
        price: newest.close,
        change: before.map(|b| 100.0 * (newest.close - b) / b),
        rsi: rsi(c, reading.rsi).last().copied().filter(|v| v.is_finite()),
        atr: last(&ranges).filter(|_| newest.close > 0.0).map(|v| 100.0 * v / newest.close),
        volume: (usual > 0.0).then_some(last_closed.tick_volume as f64 / usual),
        trend: found.state,
        above: average.map(|v| last_closed.close > v),
        sweep,
        broke,
    })
}
