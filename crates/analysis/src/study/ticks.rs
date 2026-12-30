//! Ticks that this program has seen itself. The broker has no history of them.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use lumenview_api::{Candle, Quote, Timeframe};

use super::math::{quantile, sorted};
use super::{Basis, Caveat, Source};
use crate::build::Units;
use crate::clock::MINUTE;
use crate::levels::length;
use crate::reading::Reading;
use crate::types::{Profile, round, types};
use crate::volume::tick_profile;

/// Of one symbol, and of all together. A tick has 40 bytes.
const MOST: usize = 200_000;
const MOST_IN_ALL: usize = 1_000_000;
/// Less than this part of what the server counted is a gap.
const WHOLE: f64 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    /// On the broker's clock, only whole seconds.
    pub time: i64,
    /// Arrival by this computer's clock, in milliseconds.
    pub at: i64,
    pub bid: f64,
    pub ask: f64,
    /// Before it some may be missing.
    pub gap: bool,
}

/// Keeps the newest ticks of each symbol in memory.
#[derive(Default)]
pub struct Tape {
    symbols: HashMap<String, VecDeque<Tick>>,
    /// Something was missed at some time. Then these had a tick since.
    broken: bool,
    since_break: HashSet<String>,
    count: usize,
}

impl Tape {
    pub fn add(&mut self, q: &Quote) {
        if q.stale || q.bid <= 0.0 || q.ask <= 0.0 {
            return;
        }
        let gap = self.broken && self.since_break.insert(q.symbol.clone());
        if !self.symbols.contains_key(&q.symbol) {
            self.symbols.insert(q.symbol.clone(), VecDeque::new());
        }
        let Some(own) = self.symbols.get_mut(&q.symbol) else { return };
        // Without an earlier tick nothing is missing.
        let gap = gap && !own.is_empty();
        own.push_back(Tick { time: q.time, at: q.received_at, bid: q.bid, ask: q.ask, gap });
        self.count += 1;
        if own.len() > MOST {
            own.pop_front();
            self.count -= 1;
        }
        while self.count > MOST_IN_ALL {
            // The longest tape gives.
            let Some(longest) = self.symbols.values_mut().max_by_key(|t| t.len()) else { return };
            let part = longest.len().div_ceil(10);
            longest.drain(..part);
            self.count -= part;
        }
    }

    /// Some ticks were missed.
    pub fn interrupt(&mut self) {
        self.broken = true;
        self.since_break.clear();
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Those since `from` on the broker's clock.
    pub fn read(&self, symbol: &str, from: i64) -> Vec<Tick> {
        self.symbols.get(symbol).map_or_else(Vec::new, |t| t.iter().filter(|t| t.time >= from).copied().collect())
    }
}

types! {
    /// How much of the market the recording holds.
    struct Coverage {
        /// Recorded price changes against those the server counted in the same whole minutes, in percent.
        /// `None` before the first whole minute.
        pub percent: Option<f64>,
        /// Times when something was missed.
        pub gaps: usize,
    }

    struct TickProfile {
        pub basis: Basis,
        pub coverage: Coverage,
        pub profile: Profile,
    }

    #[derive(Copy, Eq, Hash)]
    enum Imbalance { Buy, Sell }

    struct FootprintRow {
        /// Lower edge.
        pub price: f64,
        /// Ticks up and ticks down at this price.
        pub up: u32,
        pub down: u32,
        /// So many more ticks up than down one row below, or the other way round one row above. How many is up to the user.
        pub imbalance: Option<Imbalance>,
    }

    struct FootprintBar {
        pub time: i64,
        /// From the bottom up, without empty ones.
        pub rows: Vec<FootprintRow>,
        /// Ticks up minus ticks down, of the bar and since the begin.
        pub delta: i64,
        pub cumulative: i64,
        pub ticks: u32,
        /// Its begin was not recorded, or it still runs.
        pub partial: bool,
    }

    /// Not from real purchases and sales: a tick that raises the price counts
    /// as bought, one that lowers it as sold.
    struct Footprint {
        pub basis: Basis,
        pub coverage: Coverage,
        /// Height of a row.
        pub step: f64,
        pub bars: Vec<FootprintBar>,
    }

    struct FlowSlot {
        pub time: i64,
        pub ticks: u32,
        /// In pips.
        pub spread: f64,
        pub widest: f64,
        /// Against the median of all slots before it.
        pub speed: Option<f64>,
        pub spread_ratio: Option<f64>,
    }

    struct Flow {
        pub basis: Basis,
        pub coverage: Coverage,
        /// Each lasts one candle of `basis.timeframe`.
        pub slots: Vec<FlowSlot>,
        /// Of the last minute against the median minute before.
        pub speed_now: Option<f64>,
        /// Of the last tick against the median of all.
        pub spread_now: Option<f64>,
    }

    #[derive(Copy)]
    #[serde(tag = "by")]
    enum BarRule {
        /// So many price changes each.
        Ticks { size: u32 },
        /// From high to low as a price difference.
        Range { size: f64 },
        /// Bricks of this height, a turn takes two.
        Renko { size: f64 },
    }

    struct TickBar {
        /// Of its first tick. Several may begin in the same second.
        pub time: i64,
        pub open: f64,
        pub high: f64,
        pub low: f64,
        pub close: f64,
        pub ticks: u32,
        pub closed: bool,
    }

    struct TickBars {
        pub basis: Basis,
        pub coverage: Coverage,
        pub bars: Vec<TickBar>,
    }
}

/// `m1`: candles of the server, to compare with.
pub(super) fn coverage(t: &[Tick], m1: &[Candle]) -> Coverage {
    let mut minutes: HashMap<i64, u32> = HashMap::new();
    t.iter().for_each(|t| *minutes.entry(t.time.div_euclid(MINUTE) * MINUTE).or_default() += 1);
    let first = t.first().map_or(i64::MAX, |t| t.time.div_euclid(MINUTE) * MINUTE);
    // The first minute began before the recording. Minutes without any tick of ours count as well.
    let last = t.last().map_or(0, |t| t.time);
    let whole = m1.iter().filter(|k| k.closed && k.time > first && k.time <= last);
    let (ours, theirs) = whole
        .fold((0u64, 0u64), |(a, b), k| (a + u64::from(minutes.get(&k.time).copied().unwrap_or(0)), b + k.tick_volume));
    Coverage {
        percent: (theirs > 0).then(|| round(100.0 * ours as f64 / theirs as f64, 0)),
        gaps: t.iter().filter(|t| t.gap).count(),
    }
}

pub(super) fn basis(t: &[Tick], tf: Option<Timeframe>, cover: &Coverage, more: &[Caveat]) -> Basis {
    let mut caveats = vec![Caveat::RecordedOnly];
    caveats.extend(more);
    if cover.gaps > 0 || cover.percent.is_some_and(|p| p < 100.0 * WHOLE) {
        caveats.push(Caveat::Gaps);
    }
    Basis {
        source: Source::Ticks,
        timeframe: tf,
        from: t.first().map(|t| t.time),
        to: t.last().map(|t| t.time),
        count: t.len(),
        caveats,
    }
}

pub fn recorded_profile(t: &[Tick], m1: &[Candle], digits: u32, reading: &Reading) -> Option<TickProfile> {
    let prices: Vec<(i64, f64)> = t.iter().map(|t| (t.time, t.bid)).collect();
    let profile = tick_profile(&prices, 10f64.powi(-(digits as i32)), reading)?;
    let coverage = coverage(t, m1);
    Some(TickProfile { basis: basis(t, None, &coverage, &[Caveat::TickVolume]), coverage, profile })
}

/// Whether each tick raised the price, by the tick rule. Without a move it
/// counts like the one before, and the first ones are unknown.
pub(super) fn directions(t: &[Tick], tick: f64) -> Vec<Option<bool>> {
    let (mut last, mut up): (Option<&Tick>, Option<bool>) = (None, None);
    t.iter()
        .map(|t| {
            if t.gap {
                (last, up) = (None, None);
            }
            // The middle, so that a spread that widens to both sides is no direction.
            let moved = last.map_or(0.0, |l| (t.bid + t.ask) - (l.bid + l.ask));
            if moved.abs() > tick * 1e-3 {
                up = Some(moved > 0.0);
            }
            last = Some(t);
            up
        })
        .collect()
}

/// `step`: height of a row, otherwise a round one is chosen.
pub fn footprint(
    t: &[Tick],
    m1: &[Candle],
    tf: Timeframe,
    count: usize,
    step: Option<f64>,
    digits: u32,
    reading: &Reading,
) -> Option<Footprint> {
    let tick = 10f64.powi(-(digits as i32));
    let start = |time: i64| time.div_euclid(length(tf)) * length(tf);
    let mut groups: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    for t in t {
        let own = groups.entry(start(t.time)).or_insert((f64::MIN, f64::MAX));
        *own = (own.0.max(t.bid), own.1.min(t.bid));
    }
    let newest = *groups.last_key_value()?.0;
    let step = step.filter(|s| s.is_finite() && *s > 0.0).unwrap_or_else(|| {
        let usual = quantile(&sorted(groups.values().map(|(h, l)| h - l).collect()), 0.5).unwrap_or(0.0);
        usual / 12.0
    });
    // Rows of whole points, and never more than a bar can sensibly show.
    let widest = groups.values().map(|(h, l)| h - l).fold(0.0, f64::max);
    let step = (step.max(widest / 200.0) / tick).ceil().max(1.0) * tick;
    let mut bars: BTreeMap<i64, BTreeMap<i64, (u32, u32)>> = BTreeMap::new();
    for (t, way) in t.iter().zip(directions(t, tick)) {
        let Some(up) = way else { continue };
        let row = bars.entry(start(t.time)).or_default().entry((t.bid / step + 1e-6).floor() as i64).or_default();
        if up { row.0 += 1 } else { row.1 += 1 }
    }
    let first = start(t[0].time);
    let mut cumulative = 0;
    let mut out: Vec<FootprintBar> = bars
        .into_iter()
        .map(|(time, rows)| {
            let at = |r: i64| rows.get(&r).copied().unwrap_or_default();
            let more = |a: u32, b: u32| a >= reading.outweigh_from && f64::from(a) >= reading.outweigh * f64::from(b);
            let list: Vec<FootprintRow> = rows
                .iter()
                .map(|(&r, &(up, down))| FootprintRow {
                    price: round(r as f64 * step, digits),
                    up,
                    down,
                    imbalance: match (more(up, at(r - 1).1), more(down, at(r + 1).0)) {
                        (true, false) => Some(Imbalance::Buy),
                        (false, true) => Some(Imbalance::Sell),
                        _ => None,
                    },
                })
                .collect();
            let (ups, downs) = rows.values().fold((0, 0), |(a, b), r| (a + r.0, b + r.1));
            let delta = i64::from(ups) - i64::from(downs);
            cumulative += delta;
            let partial = time == first || time == newest;
            FootprintBar { time, rows: list, delta, cumulative, ticks: ups + downs, partial }
        })
        .collect();
    out.drain(..out.len().saturating_sub(count.clamp(1, 200)));
    let coverage = coverage(t, m1);
    let basis = basis(t, Some(tf), &coverage, &[Caveat::TickVolume, Caveat::TickRule]);
    (!out.is_empty()).then_some(Footprint { basis, coverage, step, bars: out })
}

/// Begin, ticks, mean and widest spread.
type Slot = (i64, u32, f64, f64);

pub fn flow(t: &[Tick], m1: &[Candle], tf: Timeframe, count: usize, units: Units) -> Option<Flow> {
    let newest = t.last()?;
    let middle = |v: Vec<f64>, least: usize| {
        if v.len() < least { None } else { quantile(&sorted(v), 0.5).filter(|m| *m > 0.0) }
    };
    let group = |long: i64| {
        let mut out: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
        t.iter().for_each(|t| out.entry(t.time.div_euclid(long) * long).or_default().push(t.ask - t.bid));
        out
    };
    let all: Vec<Slot> = group(length(tf))
        .into_iter()
        .map(|(time, s)| {
            let widest = s.iter().copied().fold(0.0, f64::max);
            (time, s.len() as u32, s.iter().sum::<f64>() / s.len() as f64, widest)
        })
        .collect();
    let slots = all.iter().enumerate().map(|(i, &(time, ticks, spread, widest))| {
        // The first one was not recorded from its begin.
        let before = &all[1.min(i)..i];
        let ratio =
            |v: f64, of: &dyn Fn(&Slot) -> f64| middle(before.iter().map(of).collect(), 5).map(|m| round(v / m, 2));
        FlowSlot {
            time,
            ticks,
            spread: units.pips(spread),
            widest: units.pips(widest),
            speed: ratio(ticks.into(), &|s| s.1.into()),
            spread_ratio: ratio(spread, &|s| s.2),
        }
    });
    let mut slots: Vec<_> = slots.collect();
    slots.drain(..slots.len().saturating_sub(count.clamp(1, 500)));
    let minutes: Vec<f64> = group(MINUTE).values().skip(1).map(|s| s.len() as f64).collect();
    let recent = t.iter().rev().take_while(|x| x.at > newest.at - MINUTE).count();
    let usual = minutes.split_last().and_then(|(_, before)| middle(before.to_vec(), 5));
    let spreads = middle(t.iter().map(|t| t.ask - t.bid).collect(), 30);
    let coverage = coverage(t, m1);
    Some(Flow {
        basis: basis(t, Some(tf), &coverage, &[]),
        coverage,
        slots,
        speed_now: usual.map(|u| round(recent as f64 / u, 2)),
        spread_now: spreads.map(|u| round((newest.ask - newest.bid) / u, 2)),
    })
}

/// From bids, like the candles of the server.
pub fn tick_bars(t: &[Tick], m1: &[Candle], rule: BarRule, count: usize, digits: u32) -> Option<TickBars> {
    let tick = 10f64.powi(-(digits as i32));
    let size = match rule {
        BarRule::Ticks { size } => f64::from(size),
        BarRule::Range { size } | BarRule::Renko { size } => size,
    };
    let first = t.first()?;
    let least = if matches!(rule, BarRule::Ticks { .. }) { 1.0 } else { tick };
    if !size.is_finite() || size < least * 0.999 {
        return None;
    }
    let r = |v: f64| round(v, digits);
    let begin =
        |time, price| TickBar { time, open: price, high: price, low: price, close: price, ticks: 0, closed: false };
    let mut out: Vec<TickBar> = Vec::new();
    match rule {
        BarRule::Ticks { size } => {
            for part in t.chunks(size as usize) {
                let mut bar = begin(part[0].time, r(part[0].bid));
                for t in part {
                    grow(&mut bar, r(t.bid));
                }
                bar.closed = part.len() == size as usize;
                out.push(bar);
            }
        }
        BarRule::Range { size } => {
            let mut bar = begin(first.time, r(first.bid));
            for t in t {
                let p = r(t.bid);
                // A jump leaves a gap instead of bars that never traded.
                if bar.high.max(p) - bar.low.min(p) > size + tick * 0.5 {
                    bar.closed = true;
                    out.push(std::mem::replace(&mut bar, begin(t.time, p)));
                }
                grow(&mut bar, p);
            }
            bar.closed = false;
            out.push(bar);
        }
        BarRule::Renko { size } => {
            // On round prices, so that bricks do not depend on when the recording began.
            let mut edge = (first.bid / size).round() as i64;
            let mut rising: Option<bool> = None;
            let mut ticks = 0;
            let mut from = first.time;
            for t in t {
                ticks += 1;
                loop {
                    let away = (t.bid - edge as f64 * size) / size;
                    let needed = |up| if rising.is_some_and(|r| r != up) { 2.0 } else { 1.0 };
                    let up = away > 0.0;
                    if away.abs() + 1e-6 < needed(up) {
                        break;
                    }
                    let way = if up { 1 } else { -1 };
                    // After a turn the brick begins at the other side of the last one.
                    let open = if needed(up) > 1.0 { edge + way } else { edge };
                    edge = open + way;
                    let (open, close) = (r(open as f64 * size), r(edge as f64 * size));
                    let (high, low) = (open.max(close), open.min(close));
                    out.push(TickBar { time: from, open, high, low, close, ticks, closed: true });
                    (rising, ticks, from) = (Some(up), 0, t.time);
                }
            }
        }
    }
    out.drain(..out.len().saturating_sub(count.clamp(1, 5000)));
    let coverage = coverage(t, m1);
    let basis = basis(t, None, &coverage, &[Caveat::TickVolume]);
    (!out.is_empty()).then_some(TickBars { basis, coverage, bars: out })
}

fn grow(bar: &mut TickBar, price: f64) {
    bar.high = bar.high.max(price);
    bar.low = bar.low.min(price);
    bar.close = price;
    bar.ticks += 1;
}
