//! Keeps the candles an analysis needs, and asks the core for as few as
//! possible. Nothing runs by itself: without questions there is no work.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lumenview_api::{Candle, ConnectionState, Core, Deal, MAX_CANDLES, Quote, Result, Side, Timeframe, Watch};
use tokio::sync::broadcast;

use crate::build::{Input, Units, analyze, overlays};
use crate::clock::DAY;
use crate::events::{Events, Past, collect};
use crate::happened::{EventLog, Planned, happened};
use crate::levels::length;
use crate::reading::Reading;
use crate::risk::{Contract, RiskSettings};
use crate::study::{Studied, Studies, Study};
use crate::types::{Analysis, Bias, Note, NoteKind, Overlays, SetupKind, SetupState, Unit};

/// Symbols nobody asked about for this long are forgotten.
const IDLE: Duration = Duration::from_secs(300);
/// After a failed request, and between two attempts for a new candle.
const PAUSE: Duration = Duration::from_secs(5);
/// Spreads that make up the usual one, at most one every two seconds.
const SPREADS: usize = 900;
const FEWEST_SPREADS: usize = 30;
const MOST_NOTES: usize = 20;
/// The look back at the spread: four hours in parts of four minutes.
const PART: i64 = 4 * 60_000;
const PARTS: i64 = 60;

/// Answers what a chart means. Clones share what they know.
#[derive(Clone)]
pub struct Analyst(Arc<Inner>);

struct Inner {
    core: Arc<dyn Core>,
    symbols: Mutex<HashMap<(String, String), Entry>>,
    changes: broadcast::Sender<Change>,
    studies: Studies,
}

/// An analysis says something else than the one before.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub account: String,
    pub symbol: String,
    pub timeframe: Timeframe,
    /// That of the new [`Analysis`].
    pub revision: String,
    /// Setup, bias or the log changed, not only prices and distances.
    pub notable: bool,
}

struct Entry {
    used: Instant,
    market: Arc<tokio::sync::Mutex<Market>>,
}

/// What is known about one symbol.
#[derive(Default)]
pub(crate) struct Market {
    digits: u32,
    /// Keeps its quotes coming.
    watch: Option<Watch>,
    candles: HashMap<Timeframe, Kept>,
    spreads: VecDeque<f64>,
    sampled: Option<Instant>,
    wide: bool,
    pub(crate) past: VecDeque<SpreadPart>,
    active: HashMap<Timeframe, bool>,
    told: HashMap<Timeframe, Told>,
    notes: VecDeque<Note>,
    /// Those of the active setups among the notes, the newest first.
    plans: VecDeque<Planned>,
    deals: Option<(Instant, Option<f64>, Option<Vec<Deal>>)>,
    contract: Option<(Instant, Option<Contract>)>,
}

/// The spreads of the last hours, in `unit`.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadPast {
    pub unit: Unit,
    pub usual: Option<f64>,
    pub parts: Vec<SpreadPart>,
}

/// The widest spread within four minutes.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadPart {
    /// Begin, in UTC.
    pub time: i64,
    pub spread: f64,
    /// Against what was usual then. Unknown for the first minute.
    pub ratio: Option<f64>,
}

struct Kept {
    asked: Instant,
    all: Vec<Candle>,
}

/// What the last answer said.
struct Told {
    revision: String,
    setup: (SetupState, Option<Side>, Option<SetupKind>),
    bias: Bias,
    newest: Option<Note>,
}

struct Now {
    utc: i64,
    offset: Option<i64>,
    connected: bool,
}

fn count(tf: Timeframe) -> u32 {
    match tf {
        // A little more than the 20 days that volume is compared with.
        Timeframe::M15 => 2200,
        Timeframe::D1 => 500,
        Timeframe::W1 | Timeframe::MN1 => 300,
        _ => 1500,
    }
}

/// How old candles may be. In between, quotes move the last one.
fn lifetime(tf: Timeframe) -> Duration {
    Duration::from_secs(match length(tf) / 60_000 {
        0..=15 => 20,
        16..=60 => 60,
        _ => 120,
    })
}

impl Kept {
    /// Puts newer candles on top. `false` if there is a gap between.
    fn merge(&mut self, new: Vec<Candle>) -> bool {
        let (Some(first), Some(last)) = (new.first(), self.all.last()) else { return true };
        if first.time > last.time {
            return false;
        }
        self.all.truncate(self.all.partition_point(|c| c.time < first.time));
        self.all.extend(new);
        true
    }

    /// The price moves the running candle until the server tells its own.
    fn follow(&mut self, tf: Timeframe, q: &Quote) {
        let Some(last) = self.all.last_mut() else { return };
        if last.closed || q.stale || !(last.time..last.time + length(tf)).contains(&q.time) {
            return;
        }
        last.high = last.high.max(q.bid);
        last.low = last.low.min(q.bid);
        last.close = q.bid;
    }
}

impl Market {
    async fn refresh(&mut self, core: &dyn Core, a: &str, symbol: &str, tf: Timeframe, now: &Now) -> Result<()> {
        let count = count(tf).min(MAX_CANDLES);
        if let Some(kept) = self.candles.get_mut(&tf) {
            let age = kept.asked.elapsed();
            // The running candle is over, so there should be a new one.
            let over = now.offset.zip(kept.all.last()).is_some_and(|(o, c)| now.utc + o >= c.time + length(tf));
            if !now.connected || age < PAUSE || (age < lifetime(tf) && !over) {
                return Ok(());
            }
            kept.asked = Instant::now();
            let few = 5 + (age.as_millis() as i64 / length(tf)).min(count.into()) as u32;
            // An error is no reason to forget what is known. The quote tells that it is old.
            let Ok(new) = core.candles(a, symbol, tf, None, few).await else { return Ok(()) };
            if kept.merge(new) {
                let extra = kept.all.len().saturating_sub(count as usize);
                // In larger steps, as each one moves the begin of all averages.
                if extra > 200 {
                    kept.all.drain(..extra);
                }
                return Ok(());
            }
        }
        let all = core.candles(a, symbol, tf, None, count).await?;
        self.candles.insert(tf, Kept { asked: Instant::now(), all });
        Ok(())
    }

    fn list(&self, tf: Timeframe) -> &[Candle] {
        self.candles.get(&tf).map_or(&[], |k| &k.all)
    }

    fn usual_spread(&self) -> Option<f64> {
        if self.spreads.len() < FEWEST_SPREADS {
            return None;
        }
        let mut all: Vec<f64> = self.spreads.iter().copied().collect();
        let middle = all.len() / 2;
        Some(*all.select_nth_unstable_by(middle, f64::total_cmp).1)
    }

    /// Whether this answer differs from the last one, and if so notably. The first is always news.
    pub(crate) fn news(&mut self, tf: Timeframe, a: &Analysis) -> Option<bool> {
        let new = Told {
            revision: a.revision.clone(),
            setup: (a.setup.state, a.setup.side, a.setup.kind),
            bias: a.bias.bias,
            newest: a.log.first().cloned(),
        };
        let Some(old) = self.told.get(&tf) else {
            self.told.insert(tf, new);
            return Some(true);
        };
        if old.revision == new.revision {
            return None;
        }
        let notable = (old.setup, old.bias, &old.newest) != (new.setup, new.bias, &new.newest);
        self.told.insert(tf, new);
        Some(notable)
    }

    /// Whether this setup was active before within the same candle. At its limit a price turns it on and off with
    /// every tick, and that is one setup.
    pub(crate) fn told_setup(&self, tf: Timeframe, direction: Option<crate::types::Direction>, time: i64) -> bool {
        let candle = |t: i64| t.div_euclid(length(tf));
        self.notes.iter().any(|n| {
            n.kind == NoteKind::SetupActive
                && n.timeframe == Some(tf)
                && n.direction == direction
                && candle(n.time) == candle(time)
        })
    }

    pub(crate) fn note(&mut self, note: Note) {
        self.notes.push_front(note);
        self.notes.truncate(MOST_NOTES);
    }

    /// Keeps the widest one of each part.
    pub(crate) fn remember(&mut self, utc: i64, spread: f64, ratio: Option<f64>) {
        let time = utc.div_euclid(PART) * PART;
        match self.past.back_mut() {
            Some(p) if p.time == time => {
                p.spread = p.spread.max(spread);
                if ratio > p.ratio {
                    p.ratio = ratio;
                }
            }
            _ => self.past.push_back(SpreadPart { time, spread, ratio }),
        }
        self.past.retain(|p| p.time > time - PARTS * PART);
    }

    fn sample(&mut self, q: &Quote) {
        if q.stale || self.sampled.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        }
        self.sampled = Some(Instant::now());
        let spread = q.ask - q.bid;
        let usual = self.usual_spread().filter(|u| *u > 0.0);
        self.spreads.push_back(spread);
        if self.spreads.len() > SPREADS {
            self.spreads.pop_front();
        }
        let ratio = usual.map(|u| spread / u);
        self.remember(utc(), spread, ratio);
        // Once each time it widens.
        if ratio.is_some_and(|r| r > 2.0) && !self.wide {
            self.wide = true;
            self.note(Note {
                time: q.time,
                kind: NoteKind::SpreadHigh,
                timeframe: None,
                level: None,
                high: None,
                direction: None,
                price: None,
            });
        } else if ratio.is_some_and(|r| r < 1.5) {
            self.wide = false;
        }
    }
}

pub(crate) fn utc() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Analyst {
    pub fn new(core: Arc<dyn Core>) -> Self {
        let studies = Studies::new(core.clone());
        Self(Arc::new(Inner { core, symbols: Mutex::default(), changes: broadcast::channel(64).0, studies }))
    }

    /// Tells when an answer of [`Self::analysis`] is a new one, whoever asked.
    /// Nothing is computed without a question: who wants to hear of changes
    /// also has to ask, every few seconds and only while someone listens. A
    /// moving price makes nearly every answer a new one, so look at `notable`,
    /// and ask once more after `Lagged`.
    pub fn changes(&self) -> broadcast::Receiver<Change> {
        self.0.changes.subscribe()
    }

    fn market(&self, a: &str, symbol: &str) -> Arc<tokio::sync::Mutex<Market>> {
        let mut all = self.0.symbols.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Those of another account end with it.
        all.retain(|k, e| k.0 == a && e.used.elapsed() < IDLE);
        let entry = all
            .entry((a.into(), symbol.into()))
            .or_insert_with(|| Entry { used: Instant::now(), market: Arc::default() });
        entry.used = Instant::now();
        entry.market.clone()
    }

    async fn prepare(&self, m: &mut Market, a: &str, symbol: &str, tfs: &[Timeframe]) -> Result<(Now, Option<Quote>)> {
        // There is no history of ticks, so every minute counts.
        self.0.studies.record(a);
        let core = &*self.0.core;
        let account = core.accounts().await?.into_iter().find(|x| x.account_id == a);
        let offset = account.and_then(|x| x.server_utc_offset_minutes).map(|o| i64::from(o) * 60_000);
        let connected = core.connection(a).await? == ConnectionState::Connected;
        let now = Now { utc: utc(), offset, connected };
        if m.watch.is_none() {
            m.watch = Some(core.watch(a, &[symbol.into()]).await?);
        }
        if m.digits == 0 {
            // 0 digits are possible, then this repeats, which is cheap enough.
            m.digits = core.symbols(a).await?.into_iter().find(|s| s.name == symbol).map_or(0, |s| s.digits);
        }
        for &tf in tfs {
            m.refresh(core, a, symbol, tf, &now).await?;
        }
        let quote = core.quote(a, symbol).await.ok();
        if let Some(q) = &quote {
            for (tf, kept) in &mut m.candles {
                kept.follow(*tf, q);
            }
            m.sample(q);
        }
        Ok((now, quote))
    }

    /// Everything about one chart. `contract` is only asked for now and then.
    pub async fn analysis(
        &self,
        a: &str,
        symbol: &str,
        tf: Timeframe,
        risk: &RiskSettings,
        contract: impl Future<Output = Option<Contract>>,
    ) -> Result<Analysis> {
        let core = &*self.0.core;
        let market = self.market(a, symbol);
        let mut m = market.lock().await;
        let frames = [tf, Timeframe::M5, Timeframe::M15, Timeframe::H1, Timeframe::H4, Timeframe::D1];
        let (now, quote) = self.prepare(&mut m, a, symbol, &frames).await?;
        let account = core.accounts().await?.into_iter().find(|x| x.account_id == a);

        if risk.percent.is_some() {
            let old = |(at, c): &(Instant, Option<Contract>)| {
                at.elapsed() > Duration::from_secs(if c.is_some() { 60 } else { 15 })
            };
            if m.contract.as_ref().is_none_or(old) {
                m.contract = Some((Instant::now(), contract.await));
            }
        }
        if let (Some(_), Some(offset), Some(account)) = (risk.daily, now.offset, &account) {
            // A closed trade changes the balance.
            let old = |(at, balance, _): &(Instant, Option<f64>, Option<Vec<Deal>>)| {
                *balance != account.balance || at.elapsed() > Duration::from_secs(60)
            };
            if now.connected && m.deals.as_ref().is_none_or(old) {
                let server = now.utc + offset;
                let deals = core.deals(a, server - server.rem_euclid(DAY), server + DAY).await.ok();
                m.deals = Some((Instant::now(), account.balance, deals));
            }
        }

        let input = Input {
            symbol,
            digits: m.digits,
            timeframe: Some(tf),
            chart: m.list(tf),
            m5: m.list(Timeframe::M5),
            m15: m.list(Timeframe::M15),
            h1: m.list(Timeframe::H1),
            h4: m.list(Timeframe::H4),
            d1: m.list(Timeframe::D1),
            quote: quote.as_ref(),
            connected: now.connected,
            offset: now.offset,
            now: now.utc,
            usual_spread: m.usual_spread(),
            account: account.as_ref(),
            deals: m.deals.as_ref().and_then(|d| d.2.as_deref()),
            contract: m.contract.as_ref().and_then(|c| c.1.as_ref()),
            risk: risk.clone(),
            notes: m.notes.iter().cloned().collect(),
        };
        let out = analyze(&input);
        if let Some(notable) = m.news(tf, &out) {
            let revision = out.revision.clone();
            // Nobody listening is fine.
            _ = self.0.changes.send(Change {
                account: a.into(),
                symbol: symbol.into(),
                timeframe: tf,
                revision,
                notable,
            });
        }
        let active = out.setup.state == SetupState::Active;
        let was = m.active.insert(tf, active);
        let direction = out.setup.side.map(|s| crate::types::Direction::of(s == Side::Buy));
        if active && was != Some(true) && !m.told_setup(tf, direction, quote.as_ref().map_or(0, |q| q.time)) {
            if let Some(p) = &out.setup.plan {
                let time = quote.as_ref().map_or(0, |q| q.time);
                m.plans.push_front(Planned {
                    time,
                    timeframe: tf,
                    stop: p.stop,
                    target: p.target,
                    score: out.setup.score,
                });
                m.plans.truncate(MOST_NOTES);
            }
            // Shows up with the next answer.
            m.note(Note {
                time: quote.map_or(0, |q| q.time),
                kind: NoteKind::SetupActive,
                timeframe: Some(tf),
                level: None,
                high: None,
                direction,
                price: out.setup.plan.as_ref().map(|p| p.entry),
            });
        }
        Ok(out)
    }

    /// What happened within the last days, further back than the log of an
    /// analysis. The same for every chart.
    pub async fn events(&self, a: &str, symbol: &str, days: u32, reading: &Reading) -> Result<Events> {
        let market = self.market(a, symbol);
        let mut m = market.lock().await;
        let frames = [Timeframe::M15, Timeframe::H1, Timeframe::H4, Timeframe::D1];
        let (now, _) = self.prepare(&mut m, a, symbol, &frames).await?;
        Ok(collect(&Past {
            lists: frames.map(|tf| (tf, m.list(tf))),
            offset: now.offset,
            now: now.utc,
            notes: m.notes.iter().cloned().collect(),
            days,
            reading: *reading,
        }))
    }

    /// The same in full: also zones, divergences and absorption, how strong
    /// each one was, and what the price did in the hour after it.
    pub async fn event_log(&self, a: &str, symbol: &str, days: u32, reading: &Reading) -> Result<EventLog> {
        let market = self.market(a, symbol);
        let mut m = market.lock().await;
        let frames = [Timeframe::M15, Timeframe::H1, Timeframe::H4, Timeframe::D1];
        let (now, _) = self.prepare(&mut m, a, symbol, &frames).await?;
        if !m.plans.is_empty() {
            self.prepare(&mut m, a, symbol, &[Timeframe::M5]).await?;
        }
        let past = Past {
            lists: frames.map(|tf| (tf, m.list(tf))),
            offset: now.offset,
            now: now.utc,
            notes: m.notes.iter().cloned().collect(),
            days,
            reading: *reading,
        };
        let plans: Vec<Planned> = m.plans.iter().copied().collect();
        Ok(happened(&past, symbol, m.digits, &plans, m.list(Timeframe::M5)))
    }

    /// How wide the spread was within the last four hours, the oldest first.
    /// Only what was seen while somebody asked about this symbol.
    pub async fn spreads(&self, a: &str, symbol: &str) -> Result<SpreadPast> {
        let market = self.market(a, symbol);
        let mut m = market.lock().await;
        self.prepare(&mut m, a, symbol, &[]).await?;
        let units = Units::of(symbol, m.digits);
        Ok(SpreadPast {
            unit: units.unit,
            usual: m.usual_spread().map(|s| units.pips(s)),
            parts: m.past.iter().map(|p| SpreadPart { spread: units.pips(p.spread), ..*p }).collect(),
        })
    }

    /// One of the tools that look at more than one chart. Answers that need
    /// much history can take several seconds, then nobody else has to wait.
    pub async fn study(&self, a: &str, study: Study, risk: &RiskSettings) -> Result<Studied> {
        self.0.studies.study(a, study, risk).await
    }

    /// What to draw into one chart.
    pub async fn overlays(&self, a: &str, symbol: &str, tf: Timeframe, reading: &Reading) -> Result<Overlays> {
        let market = self.market(a, symbol);
        let mut m = market.lock().await;
        let (now, quote) = self.prepare(&mut m, a, symbol, &[tf, Timeframe::M5, Timeframe::M15, Timeframe::D1]).await?;
        Ok(overlays(&Input {
            symbol,
            digits: m.digits,
            timeframe: Some(tf),
            chart: m.list(tf),
            m5: m.list(Timeframe::M5),
            m15: m.list(Timeframe::M15),
            d1: m.list(Timeframe::D1),
            quote: quote.as_ref(),
            connected: now.connected,
            offset: now.offset,
            now: now.utc,
            risk: RiskSettings { reading: *reading, ..RiskSettings::default() },
            ..Input::default()
        }))
    }
}
