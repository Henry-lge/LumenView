//! Keeps ticks and candles of a broker on this computer. Ticks have no other
//! source: what nobody recorded is gone.
//!
//! Recording never waits for the disk. Every few seconds a thread of its own
//! writes what came in the meantime. A failure costs data, but never an error
//! for whoever trades: it is in [`Overview::problem`].
//!
//! A source is a broker's server together with the account: two accounts of the
//! same broker can have different spreads, and their prices never mix.
//!
//! `docs/archive.md` describes the folder.

mod block;
mod clock;
mod files;
mod gaps;
mod import;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lumenview_api::{Candle, Missed, Recording, Tick, Timeframe};
use serde::{Deserialize, Serialize};

pub use block::Span;
use block::{Block, Content};
pub use clock::{Clock, Moment, Rule};
use clock::{DAY, date, union, without};
use files::{Files, folder, name};
use gaps::length;
pub use gaps::{Gap, GapKind, unrecorded, unusual};
pub use import::{Checked, HISTDATA, Import, Zone};

const LIMITS: &str = "limits.json";
/// Without a folder.
const IN_MEMORY: u32 = 50;
const WRITE_EVERY: Duration = Duration::from_secs(5);
const TIDY_EVERY: Duration = Duration::from_secs(3600);
/// Candles come again and again while a chart is open, so they wait longer.
const CANDLES_EVERY: Duration = Duration::from_secs(60);
/// Of one symbol while the disk takes nothing.
const MOST_WAITING: usize = 100_000;
/// A file of candles with more parts is written anew.
const MOST_BLOCKS: usize = 100;

/// How much to keep. Ticks go first, the oldest before all others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Limits {
    /// Record new ticks and candles.
    pub on: bool,
    /// Of all files together.
    pub megabytes: u32,
    /// How long ticks stay, `None` as long as there is room.
    pub tick_days: Option<u32>,
    /// The same for candles up to H1. Larger ones need hardly any room and stay.
    pub candle_days: Option<u32>,
}

impl Default for Limits {
    fn default() -> Self {
        Self { on: true, megabytes: 20_000, tick_days: Some(365), candle_days: None }
    }
}

impl Limits {
    /// Whether they keep anything at all.
    pub fn sensible(&self) -> bool {
        self.megabytes >= 10 && self.tick_days != Some(0) && self.candle_days != Some(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    /// The disk is full, or the folder cannot be written.
    Write,
    Read,
    /// Even without old ticks there is no room within the limit. Nothing is recorded.
    Full,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candles {
    /// Only closed ones, ascending.
    pub candles: Vec<Candle>,
    /// Parts of the time asked for that nobody has fetched yet. Elsewhere the
    /// broker had no more than what is here.
    pub missing: Vec<Span>,
}

/// What is there of one symbol.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Holding {
    pub source: String,
    pub symbol: String,
    pub bytes: u64,
    /// The first and the last day with ticks, as their begin on the broker's clock.
    pub ticks: Option<Span>,
    pub tick_days: usize,
    /// The first candle of any timeframe.
    pub candles: Option<i64>,
    pub timeframes: Vec<Timeframe>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub limits: Limits,
    pub bytes: u64,
    pub problem: Option<Problem>,
    pub holdings: Vec<Holding>,
}

/// The ticks of one day on the broker's clock.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Day {
    /// Its begin.
    pub day: i64,
    pub count: usize,
    /// Times of the first and the last tick.
    pub first: i64,
    pub last: i64,
    /// Those that end on this day, also if they began before it.
    pub gaps: Vec<Gap>,
    /// Some could not be read.
    pub damaged: bool,
}

/// Source and symbol.
type Key = (String, String);

/// What the server told about a time.
struct Told {
    digits: u32,
    known: Span,
    candles: Vec<Candle>,
}

#[derive(Default)]
struct State {
    limits: Limits,
    bytes: u64,
    /// Nothing can be recorded within the limit.
    full: bool,
    problem: Option<Problem>,
    /// Waiting to be written, each part with its digits.
    ticks: HashMap<Key, Vec<(u32, Vec<Tick>)>>,
    candles: HashMap<(Key, Timeframe), Vec<Told>>,
    /// Every symbol with a tick in this run, and what was missed since the last one.
    joined: HashMap<Key, Option<Missed>>,
    /// Symbols that the user turned on or off, by source.
    chosen: HashMap<String, BTreeMap<String, bool>>,
    clocks: HashMap<String, Clock>,
    clocks_told: Option<Instant>,
    /// By file, as long as its size and the end of the day before are the same.
    days: HashMap<String, (u64, Option<i64>, Day)>,
}

impl State {
    /// The first reason stays: what came after it was missed anyway.
    fn missed(&mut self, why: Missed, which: impl Fn(&Key) -> bool) {
        for (_, missed) in self.joined.iter_mut().filter(|(k, _)| which(k)) {
            missed.get_or_insert(why);
        }
    }
}

struct Inner {
    files: Files,
    /// Held while working with files, always before `state`.
    disk: Mutex<()>,
    state: Mutex<State>,
}

/// Clones share it. The last one writes what is left.
#[derive(Clone)]
pub struct Archive(Arc<Inner>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn utc() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn day_file(source: &str, symbol: &str, time: i64) -> String {
    let (y, m, d) = date(time);
    format!("{}/ticks/{}/{y:04}{m:02}{d:02}.lvt", folder(source), folder(symbol))
}

/// The begin of the day that such a file is for.
fn day_of(file: &str) -> Option<i64> {
    let day: i64 = file.strip_suffix(".lvt")?.parse().ok()?;
    let (year, month, day) = (day / 10_000, day / 100 % 100, day % 100);
    // Close to it, and then day by day.
    let near = ((year - 1970) * 365 + (year - 1969) / 4 + (month - 1) * 30 + day - 1) * DAY;
    (-5..40).map(|n| near + n * DAY).find(|t| date(*t) == (year, month, day))
}

/// The part of a file name for a time, and the time that is in this file.
fn chunk(tf: Timeframe, time: i64) -> (String, Span) {
    let month = |t: i64| t.div_euclid(DAY) * DAY - (date(t).2 - 1) * DAY;
    let (y, m, _) = date(time);
    match tf {
        Timeframe::M1 => (format!("{y:04}{m:02}"), (month(time), month(month(time) + 32 * DAY))),
        Timeframe::M5 | Timeframe::M15 | Timeframe::M30 | Timeframe::H1 => {
            let first = (1..m).fold(month(time), |t, _| month(t - 1));
            (format!("{y:04}"), (first, month(month(first + 340 * DAY) + 32 * DAY)))
        }
        _ => ("all".into(), (i64::MIN / 4, i64::MAX / 4)),
    }
}

fn candle_folder(key: &Key) -> String {
    format!("{}/candles/{}", folder(&key.0), folder(&key.1))
}

fn frame(name: &str) -> Option<Timeframe> {
    serde_json::from_value(name.into()).ok()
}

fn ticks_of(block: Block) -> Option<Vec<Tick>> {
    if let Block::Ticks(t) = block { Some(t) } else { None }
}

/// Asks for no more than there can be.
fn within(span: Span) -> Span {
    const FAR: i64 = 100_000 * DAY;
    (span.0.clamp(-FAR, FAR), span.1.clamp(-FAR, FAR))
}

impl Archive {
    /// `None` keeps everything in memory. Something that cannot be read is no
    /// error, the program works without an archive.
    pub fn open(dir: Option<&Path>) -> Self {
        let files = dir.map_or_else(|| Files::Memory(Mutex::default()), |d| Files::Disk(d.into()));
        let inner = Arc::new(Inner { files, disk: Mutex::default(), state: Mutex::default() });
        {
            let mut state = lock(&inner.state);
            if dir.is_none() {
                state.limits.megabytes = IN_MEMORY;
            }
            let read = inner.files.read(LIMITS);
            // The file only exists once the user has changed something.
            let known = read.is_ok_and(|raw| match serde_json::from_slice(&raw) {
                _ if raw.is_empty() => true,
                Ok(limits) => {
                    state.limits = limits;
                    true
                }
                Err(_) => false,
            });
            if !known {
                // Without the user's limits nothing may be deleted or added.
                state.limits = Limits { on: false, megabytes: u32::MAX, tick_days: None, candle_days: None };
                state.problem = Some(Problem::Read);
            }
        }
        let weak = Arc::downgrade(&inner);
        let work = std::thread::Builder::new().name("archive".into());
        // Without the thread the last clone and every question for candles still write.
        let _ = work.spawn(move || write_on(&weak));
        Self(inner)
    }

    pub fn limits(&self) -> Limits {
        lock(&self.0.state).limits
    }

    /// Takes effect at once. `false` if it makes no sense or could not be stored.
    pub fn set_limits(&self, limits: Limits) -> bool {
        if !limits.sensible() {
            return false;
        }
        let _disk = lock(&self.0.disk);
        let raw = serde_json::to_vec(&limits).expect("plain numbers");
        if self.0.files.replace(LIMITS, raw).is_err() {
            return false;
        }
        {
            let mut state = lock(&self.0.state);
            if !limits.on {
                state.missed(Missed::NotFollowed, |_| true);
            }
            state.limits = limits;
        }
        self.0.tidy();
        true
    }

    /// Records a price. The first one after an interruption gets its mark here.
    pub fn tick(&self, source: &str, symbol: &str, digits: u32, mut tick: Tick) {
        let mut state = lock(&self.0.state);
        if !state.chosen.contains_key(source) {
            drop(state);
            self.chosen(source);
            state = lock(&self.0.state);
        }
        let off = state.chosen.get(source).is_some_and(|c| c.get(symbol) == Some(&false));
        if !state.limits.on || state.full || off || tick.bid <= 0.0 || tick.ask <= 0.0 {
            return;
        }
        let key = (source.to_owned(), symbol.to_owned());
        // A server that does not know them may send 0.
        tick.last = tick.last.filter(|v| v.is_finite() && *v > 0.0);
        tick.volume = tick.volume.filter(|v| v.is_finite() && *v > 0.0);
        match state.joined.get(&key) {
            None => tick.gap = Some(Missed::Closed),
            Some(missed) => tick.gap = tick.gap.or(*missed),
        }
        let waiting = state.ticks.entry(key.clone()).or_default();
        if waiting.iter().map(|p| p.1.len()).sum::<usize>() >= MOST_WAITING {
            state.joined.insert(key, Some(Missed::Lost));
            return;
        }
        match waiting.last_mut() {
            Some((d, all)) if *d == digits => all.push(tick),
            _ => waiting.push((digits, vec![tick])),
        }
        state.joined.insert(key, None);
    }

    /// The symbols that the user turned on or off. All others are recorded when their prices come anyway.
    pub fn chosen(&self, source: &str) -> BTreeMap<String, bool> {
        if let Some(c) = lock(&self.0.state).chosen.get(source) {
            return c.clone();
        }
        let raw = self.0.files.read(&format!("{}/symbols.json", folder(source))).unwrap_or_default();
        let chosen = serde_json::from_slice(&raw).unwrap_or_default();
        lock(&self.0.state).chosen.entry(source.into()).or_insert(chosen).clone()
    }

    /// `None`: no longer the user's choice. `false` if it could not be stored.
    pub fn choose(&self, source: &str, symbol: &str, on: Option<bool>) -> bool {
        let _disk = lock(&self.0.disk);
        let mut chosen = self.chosen(source);
        match on {
            Some(on) => _ = chosen.insert(symbol.into(), on),
            None => _ = chosen.remove(symbol),
        }
        let raw = serde_json::to_vec(&chosen).expect("plain text");
        if self.0.files.replace(&format!("{}/symbols.json", folder(source)), raw).is_err() {
            return false;
        }
        let mut state = lock(&self.0.state);
        if on == Some(false) {
            state.missed(Missed::NotFollowed, |k| k.0 == source && k.1 == symbol);
        }
        state.chosen.insert(source.into(), chosen);
        true
    }

    /// Prices of this source may have been missed, those of all symbols.
    pub fn interrupt(&self, source: &str) {
        lock(&self.0.state).missed(Missed::Connection, |k| k.0 == source);
    }

    /// From now on only prices of these symbols come.
    pub fn follow(&self, source: &str, symbols: impl Fn(&str) -> bool) {
        lock(&self.0.state).missed(Missed::NotFollowed, |k| k.0 == source && !symbols(&k.1));
    }

    /// The broker's clock is ahead of UTC by so many milliseconds right now.
    pub fn measured(&self, source: &str, ahead: i64) {
        self.measured_at(source, utc(), ahead);
    }

    fn measured_at(&self, source: &str, utc: i64, ahead: i64) {
        self.clock(source);
        let mut state = lock(&self.0.state);
        let new = state.clocks.entry(source.into()).or_default().measured(utc, ahead);
        if new {
            state.clocks_told = None;
        }
    }

    /// What is known about the clock of a broker.
    pub fn clock(&self, source: &str) -> Clock {
        if let Some(c) = lock(&self.0.state).clocks.get(source) {
            return c.clone();
        }
        let raw = self.0.files.read(&format!("{}/clock.json", folder(source))).unwrap_or_default();
        let clock: Clock = serde_json::from_slice(&raw).unwrap_or_default();
        lock(&self.0.state).clocks.entry(source.into()).or_insert(clock).clone()
    }

    /// Candles as the server sent them. `known`: the time in which there are no
    /// others. The one that is still running must not be in it.
    pub fn told(&self, source: &str, symbol: &str, tf: Timeframe, digits: u32, known: Span, candles: Vec<Candle>) {
        let mut state = lock(&self.0.state);
        if !state.limits.on || state.full || known.0 >= known.1 {
            return;
        }
        let waiting = state.candles.entry(((source.into(), symbol.into()), tf)).or_default();
        let mut candles = candles;
        candles.retain(|k| k.closed && (known.0..known.1).contains(&k.time));
        for k in &mut candles {
            // As they come back from a file, or each one would seem to be new.
            for v in [&mut k.open, &mut k.high, &mut k.low, &mut k.close] {
                *v = block::rounded(*v, digits);
            }
        }
        waiting.push(Told { digits, known: within(known), candles });
    }

    /// Writes everything that waits.
    pub fn flush(&self) {
        self.0.flush();
    }

    /// The newest `most` ticks with `from <= time < to` on the broker's clock.
    /// Reads files, so not for a thread that others wait for.
    pub fn ticks(&self, source: &str, symbol: &str, from: i64, to: i64, most: usize) -> io::Result<Recording> {
        let (from, to) = within((from, to));
        let _disk = lock(&self.0.disk);
        let waiting: Vec<Tick> = lock(&self.0.state)
            .ticks
            .get(&(source.into(), symbol.into()))
            .map_or_else(Vec::new, |p| p.iter().flat_map(|p| p.1.iter().copied()).collect());
        let inside = |t: &Tick| (from..to).contains(&t.time);
        let mut parts = vec![waiting.into_iter().filter(inside).collect::<Vec<_>>()];
        let (mut count, mut damaged) = (parts[0].len(), false);
        let place = format!("{}/ticks/{}/", folder(source), folder(symbol));
        let files = self.0.files.list()?;
        let days = files.range(place.clone()..).take_while(|f| f.0.starts_with(&place));
        let days: Vec<&String> = days.map(|f| f.0).collect();
        for file in days.into_iter().rev() {
            let Some(day) = day_of(&file[place.len()..]) else { continue };
            if day + DAY <= from || day >= to {
                continue;
            }
            // One more, to know whether there are more.
            if count > most {
                break;
            }
            let content = block::read(&self.0.files.read(file)?);
            damaged |= content.damaged;
            let all: Vec<Tick> = content.blocks.into_iter().filter_map(ticks_of).flatten().filter(inside).collect();
            count += all.len();
            parts.push(all);
        }
        let mut ticks: Vec<Tick> = parts.into_iter().rev().flatten().collect();
        let more = count > most;
        ticks.drain(..count.saturating_sub(most));
        Ok(Recording { ticks, more, damaged })
    }

    /// What was recorded of a symbol on the days that touch this time, without those that have nothing.
    pub fn days(&self, source: &str, symbol: &str, from: i64, to: i64) -> io::Result<Vec<Day>> {
        let _disk = lock(&self.0.disk);
        self.0.write_ticks();
        let place = format!("{}/ticks/{}/", folder(source), folder(symbol));
        let files = self.0.files.list()?;
        let mut all: Vec<(i64, &String, u64)> = files
            .iter()
            .filter_map(|(f, size)| Some((day_of(f.strip_prefix(&place)?)?, f, *size)))
            .filter(|f| f.0 < to)
            .collect();
        // The day before tells since when a gap goes on.
        let first = all.iter().position(|f| f.0 + DAY > from).unwrap_or(all.len());
        all.drain(..first.saturating_sub(1));
        let mut out: Vec<Day> = Vec::new();
        for (day, file, size) in all {
            let before = out.last().map(|d| d.last);
            let known =
                lock(&self.0.state).days.get(file).filter(|k| k.0 == size && k.1 == before).map(|k| k.2.clone());
            let own = match known {
                Some(own) => own,
                None => {
                    let content = block::read(&self.0.files.read(file)?);
                    let ticks: Vec<Tick> = content.blocks.into_iter().filter_map(ticks_of).flatten().collect();
                    let (Some(start), Some(end)) = (ticks.first(), ticks.last()) else { continue };
                    let early = before.and_then(|b| Some(Gap::between(b, start.time, start.gap?)));
                    let gaps = early.into_iter().chain(unrecorded(&ticks)).collect();
                    let (count, damaged) = (ticks.len(), content.damaged);
                    let own = Day { day, count, first: start.time, last: end.time, gaps, damaged };
                    lock(&self.0.state).days.insert(file.clone(), (size, before, own.clone()));
                    own
                }
            };
            out.push(own);
        }
        out.retain(|d| d.day + DAY > from);
        Ok(out)
    }

    /// The candles with `from <= time < to`. Reads files.
    pub fn candles(&self, source: &str, symbol: &str, tf: Timeframe, from: i64, to: i64) -> io::Result<Candles> {
        let span = within((from, to));
        let key = (source.to_owned(), symbol.to_owned());
        let _disk = lock(&self.0.disk);
        self.0.write_candles(Some((&key, tf)));
        let mut candles = Vec::new();
        for (part, _) in self.0.chunks(&key, tf)? {
            let period = part.1;
            if period.1 > span.0 && period.0 < span.1 {
                let all = self.0.read_candles(&key, tf, &part.0, period)?.0;
                candles.extend(all.into_values().filter(|k| (span.0..span.1).contains(&k.time)));
            }
        }
        // After reading: that may have found something damaged.
        let missing = without(span, &self.0.known(&key, tf)?);
        Ok(Candles { candles, missing })
    }

    /// The newest `count` candles that begin before `before`.
    pub fn candles_before(
        &self,
        source: &str,
        symbol: &str,
        tf: Timeframe,
        before: i64,
        count: usize,
    ) -> io::Result<Vec<Candle>> {
        let key = (source.to_owned(), symbol.to_owned());
        let _disk = lock(&self.0.disk);
        self.0.write_candles(Some((&key, tf)));
        let mut parts = Vec::new();
        let mut found = 0;
        for (part, _) in self.0.chunks(&key, tf)?.into_iter().rev() {
            if part.1.0 < before && found < count {
                let all = self.0.read_candles(&key, tf, &part.0, part.1)?.0;
                let all: Vec<Candle> = all.into_values().filter(|k| k.time < before).collect();
                found += all.len();
                parts.push(all);
            }
        }
        Ok(parts.into_iter().rev().flatten().skip(found.saturating_sub(count)).collect())
    }

    /// Everything that is missing or strange in the candles of a time.
    pub fn candle_gaps(&self, source: &str, symbol: &str, tf: Timeframe, from: i64, to: i64) -> io::Result<Vec<Gap>> {
        // Eight weeks more tell what is usual.
        let early = from - 56 * DAY;
        let got = self.candles(source, symbol, tf, early, to)?;
        let known = without(within((early, to)), &got.missing);
        let mut all: Vec<Gap> = unusual(&got.candles, tf, &known).into_iter().filter(|g| g.to > from).collect();
        let missing = got.missing.into_iter().filter(|m| m.1 > from);
        all.extend(missing.map(|(a, b)| Gap { from: a.max(from), to: b, kind: GapKind::NotStored }));
        all.sort_by_key(|g| g.from);
        Ok(all)
    }

    pub fn overview(&self) -> io::Result<Overview> {
        let _disk = lock(&self.0.disk);
        self.0.write_ticks();
        self.0.write_candles(None);
        let files = self.0.files.list()?;
        let mut all: BTreeMap<Key, Holding> = BTreeMap::new();
        for (path, size) in &files {
            let parts: Vec<&str> = path.split('/').collect();
            let [source, kind, symbol, file] = parts[..] else { continue };
            let Some(key) = name(source).zip(name(symbol)) else { continue };
            let (source, symbol) = key.clone();
            let own = all.entry(key).or_insert_with(|| Holding {
                source,
                symbol,
                bytes: 0,
                ticks: None,
                tick_days: 0,
                candles: None,
                timeframes: vec![],
            });
            own.bytes += size;
            if kind == "ticks"
                && let Some(day) = day_of(file)
            {
                own.ticks = Some((own.ticks.map_or(day, |t| t.0), day));
                own.tick_days += 1;
            } else if let Some(tf) = file.strip_suffix(".lvc").and_then(|f| frame(f.split('-').next()?)) {
                own.timeframes.push(tf);
            }
        }
        for (key, h) in &mut all {
            h.timeframes.sort_unstable();
            h.timeframes.dedup();
            for tf in &h.timeframes {
                let first = self.0.chunks(key, *tf)?.into_iter().next();
                let Some(((part, period), _)) = first else { continue };
                let begin = self.0.read_candles(key, *tf, &part, period)?.0.into_keys().next();
                h.candles = h.candles.into_iter().chain(begin).min();
            }
        }
        let state = lock(&self.0.state);
        Ok(Overview {
            limits: state.limits,
            bytes: files.values().sum(),
            problem: state.problem.or(state.full.then_some(Problem::Full)),
            holdings: all.into_values().collect(),
        })
    }

    /// Deletes everything of a symbol for good.
    pub fn delete(&self, source: &str, symbol: &str) -> io::Result<()> {
        let _disk = lock(&self.0.disk);
        let key = (source.to_owned(), symbol.to_owned());
        {
            let mut state = lock(&self.0.state);
            state.ticks.remove(&key);
            state.candles.retain(|k, _| k.0 != key);
            state.joined.remove(&key);
            state.days.clear();
        }
        let places = ["ticks", "candles"].map(|kind| format!("{}/{kind}/{}/", folder(source), folder(symbol)));
        let files = self.0.files.list()?;
        // What is known goes first, or a failure in the middle would leave holes that look complete.
        let (known, rest): (Vec<_>, Vec<_>) = files.keys().partition(|f| f.ends_with(".known"));
        for file in known.into_iter().chain(rest).filter(|f| places.iter().any(|p| f.starts_with(p))) {
            self.0.files.remove(file)?;
        }
        self.0.tidy();
        Ok(())
    }
}

/// Until the archive is gone.
fn write_on(archive: &Weak<Inner>) {
    let (mut tidied, mut candles): (Option<Instant>, Instant) = (None, Instant::now());
    loop {
        {
            let Some(inner) = archive.upgrade() else { return };
            let _disk = lock(&inner.disk);
            if tidied.is_none_or(|t| t.elapsed() > TIDY_EVERY) {
                tidied = Some(Instant::now());
                inner.tidy();
            }
            inner.write_ticks();
            if candles.elapsed() > CANDLES_EVERY {
                candles = Instant::now();
                inner.write_candles(None);
            }
            inner.write_clocks(false);
        }
        std::thread::sleep(WRITE_EVERY);
    }
}

/// The part of a file name and its time.
type Chunk = (String, Span);

// All of these are called with `disk` held.
impl Inner {
    fn flush(&self) {
        let _disk = lock(&self.disk);
        self.write_ticks();
        self.write_candles(None);
        self.write_clocks(true);
    }

    /// Notes how it went.
    fn wrote(&self, result: io::Result<()>, bytes: usize) -> bool {
        let mut state = lock(&self.state);
        match result {
            Ok(()) => {
                state.bytes += bytes as u64;
                if state.problem == Some(Problem::Write) {
                    state.problem = None;
                }
                true
            }
            Err(_) => {
                state.problem = Some(Problem::Write);
                false
            }
        }
    }

    fn write_ticks(&self) {
        let waiting = std::mem::take(&mut lock(&self.state).ticks);
        for (key, parts) in waiting {
            let mut failed: Vec<(u32, Vec<Tick>)> = Vec::new();
            for (digits, all) in parts {
                for day in all.chunk_by(|a, b| a.time.div_euclid(DAY) == b.time.div_euclid(DAY)) {
                    let raw = block::ticks(day, digits);
                    let done = self.files.append(&day_file(&key.0, &key.1, day[0].time), &raw);
                    if !self.wrote(done, raw.len()) {
                        failed.push((digits, day.to_vec()));
                    }
                }
            }
            if !failed.is_empty() {
                // The next attempt has them all, before what came meanwhile.
                let mut state = lock(&self.state);
                let newer = state.ticks.remove(&key).unwrap_or_default();
                failed.extend(newer);
                state.ticks.insert(key, failed);
            }
        }
    }

    fn write_clocks(&self, all: bool) {
        let clocks = {
            let mut state = lock(&self.state);
            if !all && state.clocks_told.is_some_and(|t| t.elapsed() < TIDY_EVERY) {
                return;
            }
            state.clocks_told = Some(Instant::now());
            state.clocks.clone()
        };
        for (source, clock) in clocks {
            if clock != Clock::default() {
                let raw = serde_json::to_vec(&clock).expect("plain numbers");
                let done = self.files.replace(&format!("{}/clock.json", folder(&source)), raw);
                self.wrote(done, 0);
            }
        }
    }

    fn known(&self, key: &Key, tf: Timeframe) -> io::Result<Vec<Span>> {
        let raw = self.files.read(&format!("{}/{tf:?}.known", candle_folder(key)))?;
        let spans = block::read(&raw).blocks.into_iter().filter_map(|b| match b {
            Block::Spans(s) => Some(s),
            _ => None,
        });
        Ok(union(spans.flatten().collect()))
    }

    fn set_known(&self, key: &Key, tf: Timeframe, known: &[Span]) -> io::Result<()> {
        self.files.replace(&format!("{}/{tf:?}.known", candle_folder(key)), block::spans(known))
    }

    /// All files of a series with their sizes, from old to new.
    fn chunks(&self, key: &Key, tf: Timeframe) -> io::Result<Vec<(Chunk, u64)>> {
        let place = format!("{}/{tf:?}-", candle_folder(key));
        let mut out = Vec::new();
        for (file, size) in self.files.list()? {
            let Some(part) = file.strip_prefix(&place).and_then(|f| f.strip_suffix(".lvc")) else { continue };
            if part == "all" {
                out.push((chunk(tf, 0), size));
                continue;
            }
            let day = match part.len() {
                4 => format!("{part}0101.lvt"),
                6 => format!("{part}01.lvt"),
                _ => continue,
            };
            if let Some(begin) = day_of(&day) {
                out.push((chunk(tf, begin), size));
            }
        }
        Ok(out)
    }

    /// The candles of one file, and of how many parts and digits it is. What is
    /// damaged counts as not known from then on.
    fn read_candles(
        &self,
        key: &Key,
        tf: Timeframe,
        part: &str,
        period: Span,
    ) -> io::Result<(BTreeMap<i64, Candle>, usize)> {
        let path = format!("{}/{tf:?}-{part}.lvc", candle_folder(key));
        let Content { blocks, damaged } = block::read(&self.files.read(&path)?);
        let count = blocks.len();
        let mut all = BTreeMap::new();
        for b in blocks {
            if let Block::Candles(c) = b {
                all.extend(c.into_iter().map(|k| (k.time, k)));
            }
        }
        if damaged {
            let known = self.known(key, tf)?;
            let left: Vec<Span> = known.into_iter().flat_map(|k| without(k, &[period])).collect();
            self.set_known(key, tf, &left)?;
        }
        Ok((all, if damaged { usize::MAX } else { count }))
    }

    fn write_candles(&self, only: Option<(&Key, Timeframe)>) {
        let waiting: Vec<_> = {
            let mut state = lock(&self.state);
            match only {
                Some((key, tf)) => state.candles.remove_entry(&(key.clone(), tf)).into_iter().collect(),
                None => state.candles.drain().collect(),
            }
        };
        for ((key, tf), told) in waiting {
            let done = self.merge(&key, tf, &told);
            // If it failed the broker still has them.
            self.wrote(done, 0);
        }
    }

    fn merge(&self, key: &Key, tf: Timeframe, told: &[Told]) -> io::Result<()> {
        let mut parts: BTreeMap<i64, (Chunk, BTreeMap<i64, Candle>)> = BTreeMap::new();
        let mut digits = 0;
        for t in told {
            digits = digits.max(t.digits);
            for k in &t.candles {
                let own = chunk(tf, k.time);
                parts.entry(own.1.0).or_insert_with(|| (own, BTreeMap::new())).1.insert(k.time, k.clone());
            }
        }
        for ((part, period), new) in parts.into_values() {
            let (mut all, count) = self.read_candles(key, tf, &part, period)?;
            let news: Vec<&Candle> = new.values().filter(|k| all.get(&k.time) != Some(k)).collect();
            if news.is_empty() && count != usize::MAX {
                continue;
            }
            let path = format!("{}/{tf:?}-{part}.lvc", candle_folder(key));
            if count >= MOST_BLOCKS {
                all.extend(new);
                // Digits of the past may have been more.
                self.files.replace(
                    &path,
                    block::candles(
                        all.values(),
                        digits.max(places(all.values().flat_map(|k| [k.open, k.high, k.low, k.close]))),
                    ),
                )?;
            } else {
                let raw = block::candles(news, digits);
                self.files.append(&path, &raw)?;
                lock(&self.state).bytes += raw.len() as u64;
            }
        }
        // Last, so that a failure before never leaves a hole that looks complete.
        let before = self.known(key, tf)?;
        let known = union(before.iter().copied().chain(told.iter().map(|t| t.known)).collect());
        if known != before { self.set_known(key, tf, &known) } else { Ok(()) }
    }

    /// Deletes what is too old or too much.
    fn tidy(&self) {
        let limits = lock(&self.state).limits;
        let done = self.tidied(limits, utc());
        let mut state = lock(&self.state);
        match done {
            Ok(bytes) => {
                state.bytes = bytes;
                state.full = bytes > u64::from(limits.megabytes) * 1_000_000;
                if state.full {
                    state.missed(Missed::Lost, |_| true);
                }
            }
            Err(_) => state.problem = Some(Problem::Write),
        }
    }

    /// Returns how many bytes are left.
    fn tidied(&self, limits: Limits, now: i64) -> io::Result<u64> {
        let mut files = self.files.list()?;
        let mut total: u64 = files.values().sum();
        let mut days: Vec<(i64, String)> = Vec::new();
        for file in files.keys() {
            if let Some(day) = file.rsplit('/').next().and_then(day_of) {
                days.push((day, file.clone()));
            }
        }
        days.sort_unstable();
        let most = u64::from(limits.megabytes) * 1_000_000;
        let oldest = limits.tick_days.map(|d| now - i64::from(d) * DAY);
        let imported = format!("{}/", folder(HISTDATA));
        for (day, file) in days {
            // A clock ahead of UTC ends its day earlier, one behind later. Never the current one.
            // An import is old on purpose, only its room counts.
            let old = oldest.is_some_and(|o| day + 2 * DAY <= o) && !file.starts_with(&imported);
            if !(old || total > most && day + 2 * DAY <= now) {
                continue;
            }
            self.files.remove(&file)?;
            total -= files.remove(&file).unwrap_or(0);
        }
        if let Some(oldest) = limits.candle_days.map(|d| now - i64::from(d) * DAY) {
            for (path, size) in &files {
                let parts: Vec<&str> = path.split('/').collect();
                let [source, "candles", symbol, file] = parts[..] else { continue };
                let Some(tf) = file.split('-').next().and_then(frame).filter(|tf| length(*tf) <= length(Timeframe::H1))
                else {
                    continue;
                };
                let Some(key) = name(source).zip(name(symbol)) else { continue };
                let place = format!("{}/{tf:?}-", candle_folder(&key));
                for ((part, period), _) in self.chunks(&key, tf)? {
                    if period.1 <= oldest && *path == format!("{place}{part}.lvc") {
                        let known = self.known(&key, tf)?;
                        let left: Vec<Span> = known.into_iter().flat_map(|k| without(k, &[period])).collect();
                        self.set_known(&key, tf, &left)?;
                        self.files.remove(path)?;
                        total -= size;
                    }
                }
            }
        }
        Ok(total)
    }
}

/// The fewest digits that all prices need.
fn places(all: impl Iterator<Item = f64> + Clone) -> u32 {
    let exact = |v: f64, d: u32| {
        let scaled = v * 10f64.powi(d as i32);
        (scaled - scaled.round()).abs() < 1e-3
    };
    (0..10).find(|d| all.clone().all(|v| exact(v, *d))).unwrap_or(10)
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.flush();
    }
}
