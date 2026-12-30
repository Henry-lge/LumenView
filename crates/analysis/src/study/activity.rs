//! Where the market was busy, and what came of it.

use std::collections::BTreeMap;

use lumenview_api::{Candle, Timeframe};

use super::math::{mean, quantile, sorted};
use super::ticks::{Coverage, Tick, basis, coverage, directions};
use super::{Basis, Caveat, Source};
use crate::build::Units;
use crate::clock::{DAY, MINUTE};
use crate::levels::length;
use crate::reading::Reading;
use crate::series::{ATR, atr, closed};
use crate::structure::find;
use crate::types::{Direction, LevelKind, round, types};
use crate::volume::ratios;

const MOST: usize = 300;
/// Ticks that a bubble has at least.
const FEWEST: u32 = 5;
/// Candles to tell where the price came from, and whether the place held.
const AROUND: usize = 10;
/// Candles that tell what is usual if there are no days before.
const USUAL: usize = 50;
/// A minute counts as recorded with this part of the server's ticks.
const WHOLE: f64 = 0.8;

types! {
    struct Bubble {
        /// The middle of its ticks.
        pub time: i64,
        pub price: f64,
        /// Price changes, not traded volume.
        pub ticks: u32,
        /// Those that raised the price, in percent.
        pub up: f64,
        /// Against the largest one here, above 0 and up to 1.
        pub size: f64,
    }

    struct Bubbles {
        pub basis: Basis,
        pub coverage: Coverage,
        /// Ascending by time.
        pub bubbles: Vec<Bubble>,
    }

    /// Many ticks, but the price hardly moved: someone took everything.
    struct Absorbed {
        pub from: i64,
        /// End of the last candle.
        pub to: i64,
        pub high: f64,
        pub low: f64,
        /// Ticks against what is usual.
        pub effort: f64,
        /// Range against the average true range.
        pub result: f64,
        /// Up: the price came from above and was stopped. Unknown without a clear move before.
        pub direction: Option<Direction>,
        /// Whether no candle closed beyond it against `direction` within the next ten. Unknown until then.
        pub held: Option<bool>,
    }

    struct Absorption {
        pub basis: Basis,
        /// The newest first.
        pub places: Vec<Absorbed>,
    }

    /// The price went beyond a level and closed back within three candles.
    struct SweepEvent {
        /// The candle that went beyond it.
        pub time: i64,
        /// The candle that closed back.
        pub back: i64,
        /// Down after a high was swept, up after a low.
        pub direction: Direction,
        /// The most telling one of all levels that went at once.
        pub kind: LevelKind,
        pub price: f64,
        /// When the level came about.
        pub since: i64,
        pub levels: usize,
        /// How far it went, and that beyond `price` in pips.
        pub extreme: f64,
        pub depth: f64,
        /// Ticks of the candle against what is usual.
        pub ticks: Option<f64>,
    }

    struct Sweeps {
        pub basis: Basis,
        /// The newest first.
        pub sweeps: Vec<SweepEvent>,
    }

    struct DeltaBar {
        pub time: i64,
        pub delta: f64,
        /// Since the begin of the broker's day, or of the first bar.
        pub cumulative: f64,
        /// Minutes counted from recorded ticks, in percent. The rest was estimated from candles.
        pub recorded: f64,
    }

    /// Not from real purchases and sales.
    struct CumulativeDelta {
        pub basis: Basis,
        /// Only bars that begin from here on are made of recorded ticks alone.
        pub recorded_since: Option<i64>,
        pub bars: Vec<DeltaBar>,
    }

    struct PulseWindow {
        pub minutes: u32,
        pub ticks: usize,
        /// The last price against the average of the window, in pips.
        pub deviation: f64,
        /// Ticks up minus ticks down, from -100 to 100 percent of both.
        pub pressure: f64,
        /// Ticks a minute against the median of all recorded minutes.
        pub speed: Option<f64>,
    }

    struct Pulse {
        pub basis: Basis,
        pub coverage: Coverage,
        /// Only those the recording is long enough for.
        pub windows: Vec<PulseWindow>,
    }
}

/// Puts the ticks of so many `seconds` together, or else those of a fifth of a candle.
pub fn bubbles(
    t: &[Tick],
    m1: &[Candle],
    tf: Timeframe,
    count: usize,
    seconds: Option<u32>,
    digits: u32,
    reading: &Reading,
) -> Option<Bubbles> {
    let tick = 10f64.powi(-(digits as i32));
    let long = length(tf);
    let from = t.last()?.time.div_euclid(long) * long - (count.clamp(1, 500) as i64 - 1) * long;
    let ways = directions(t, tick);
    let shown = t.partition_point(|t| t.time < from);
    let mut ranges: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    for t in &t[shown..] {
        let own = ranges.entry(t.time.div_euclid(long)).or_insert((f64::MIN, f64::MAX));
        *own = (own.0.max(t.bid), own.1.min(t.bid));
    }
    // A candle has about five places above each other and five beside each other.
    let usual = quantile(&sorted(ranges.values().map(|(h, l)| h - l).collect()), 0.5)?;
    let step = (usual / 5.0 / tick).ceil().max(1.0) * tick;
    let slot = seconds.map_or(long / 5, |s| i64::from(s) * 1000).max(1000);
    #[derive(Default)]
    struct Place {
        up: u32,
        down: u32,
        price: f64,
        time: i64,
    }
    let mut places: BTreeMap<(i64, i64), Place> = BTreeMap::new();
    for (t, way) in t[shown..].iter().zip(&ways[shown..]) {
        let Some(up) = way else { continue };
        let slot = t.time.div_euclid(slot);
        let p = places.entry((slot, (t.bid / step + 1e-6).floor() as i64)).or_default();
        if *up {
            p.up += 1
        } else {
            p.down += 1
        }
        p.price += t.bid;
        p.time += t.time - from;
    }
    let ticks = |p: &Place| p.up + p.down;
    let busy = quantile(&sorted(places.values().map(|p| ticks(p).into()).collect()), 1.0 - reading.busy / 100.0)?;
    let mut all: Vec<Place> =
        places.into_values().filter(|p| ticks(p) >= FEWEST && f64::from(ticks(p)) >= busy).collect();
    all.sort_by_key(|p| std::cmp::Reverse(ticks(p)));
    all.truncate(MOST);
    let most = all.first().map_or(1, ticks);
    let mut bubbles: Vec<Bubble> = all
        .iter()
        .map(|p| {
            let n = ticks(p);
            Bubble {
                time: from + p.time / i64::from(n),
                price: round(p.price / f64::from(n), digits + 1),
                ticks: n,
                up: round(100.0 * f64::from(p.up) / f64::from(n), 0),
                size: round(f64::from(n) / f64::from(most), 3),
            }
        })
        .collect();
    bubbles.sort_by_key(|b| b.time);
    let coverage = coverage(&t[shown..], m1);
    let basis = basis(&t[shown..], Some(tf), &coverage, &[Caveat::TickVolume, Caveat::TickRule]);
    Some(Bubbles { basis, coverage, bubbles })
}

/// Ticks against the same time of day on the days before, or else against the candles before.
pub(crate) fn efforts(c: &[Candle]) -> Vec<Option<f64>> {
    let near = |i: usize| {
        let before = &c[i.checked_sub(USUAL)?..i];
        let usual = quantile(&sorted(before.iter().map(|k| k.tick_volume as f64).collect()), 0.5)?;
        (usual > 0.0).then(|| c[i].tick_volume as f64 / usual)
    };
    ratios(c).into_iter().enumerate().map(|(i, r)| r.or_else(|| near(i))).collect()
}

pub fn absorption(all: &[Candle], tf: Timeframe, reading: &Reading) -> Option<Absorption> {
    let c = closed(all);
    if c.len() <= USUAL {
        return None;
    }
    let (efforts, ranges) = (efforts(c), atr(c, ATR));
    // The candle itself must not make its own range usual.
    let result = |i: usize| Some((c[i].high - c[i].low) / ranges[i.checked_sub(1)?]).filter(|r| r.is_finite());
    let hit =
        |i: usize| Some((efforts[i].filter(|e| *e >= reading.effort)?, result(i).filter(|r| *r <= reading.result)?));
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for i in (0..c.len()).filter(|&i| hit(i).is_some()) {
        match groups.last_mut() {
            Some(g) if g.1 + 1 == i => g.1 = i,
            _ => groups.push((i, i)),
        }
    }
    let one = |&(a, b): &(usize, usize)| {
        let part = &c[a..=b];
        let high = part.iter().fold(f64::MIN, |v, k| v.max(k.high));
        let low = part.iter().fold(f64::MAX, |v, k| v.min(k.low));
        let before = a.checked_sub(AROUND + 1).map(|from| (c[a - 1].close - c[from].close) / ranges[a - 1]);
        let direction = before.filter(|m| m.abs() >= 1.0).map(|m| Direction::of(m < 0.0));
        let next = &c[b + 1..c.len().min(b + 1 + AROUND)];
        let held = direction.and_then(|d| {
            let lost = next.iter().any(|k| if d == Direction::Up { k.close < low } else { k.close > high });
            (lost || next.len() == AROUND).then_some(!lost)
        });
        let hits: Vec<(f64, f64)> = (a..=b).filter_map(hit).collect();
        let average = |f: fn(&(f64, f64)) -> f64| round(mean(&hits.iter().map(f).collect::<Vec<_>>()), 1);
        Absorbed {
            from: c[a].time,
            to: c[b].time + length(tf),
            high,
            low,
            effort: average(|h| h.0),
            result: average(|h| h.1),
            direction,
            held,
        }
    };
    Some(Absorption {
        basis: Basis::candles(tf, c, &[Caveat::TickVolume, Caveat::Estimate]),
        places: groups.iter().rev().take(MOST).map(one).collect(),
    })
}

struct Rest {
    kind: LevelKind,
    high: bool,
    price: f64,
    time: i64,
    /// The first candle that could go beyond it.
    from: usize,
}

/// All sweeps in the chart, also those of levels that were lost later.
pub fn sweep_events(all: &[Candle], tf: Timeframe, units: Units, reading: &Reading) -> Option<Sweeps> {
    let c = closed(all);
    if c.len() <= USUAL {
        return None;
    }
    let basis = Basis::candles(tf, c, &[]);
    Some(Sweeps { basis, sweeps: sweeps_in(c, tf, units, reading).into_iter().rev().take(MOST).collect() })
}

/// The levels that wait for a sweep. `c`: closed candles only.
fn rests_in(c: &[Candle], tf: Timeframe, reading: &Reading) -> Vec<Rest> {
    let (ranges, pivots) = (atr(c, ATR), find(c, reading).pivots);
    let mut rests: Vec<Rest> = Vec::new();
    for (n, p) in pivots.iter().enumerate() {
        let (high, price) = (p.swing.high, p.swing.price);
        let near = |o: &f64| (o - price).abs() <= reading.equal * ranges[p.at];
        // The one before it on the same side, with nothing beyond both in between.
        let before = pivots[..n].iter().rev().find(|o| o.swing.high == high).map(|o| o.swing.price);
        let equal = before.is_some_and(|o| near(&o));
        let kind = if equal { LevelKind::Equal } else { LevelKind::Swing };
        rests.push(Rest { kind, high, price, time: p.swing.time, from: p.at + 1 });
    }
    if length(tf) < DAY {
        let day = |i: usize| c[i].time.div_euclid(DAY);
        let starts: Vec<usize> = (1..c.len()).filter(|&i| day(i) != day(i - 1)).collect();
        // What came before the first start may be cut off.
        for w in starts.windows(2) {
            let part = &c[w[0]..w[1]];
            for high in [true, false] {
                let price = if high {
                    part.iter().fold(f64::MIN, |v, k| v.max(k.high))
                } else {
                    part.iter().fold(f64::MAX, |v, k| v.min(k.low))
                };
                rests.push(Rest { kind: LevelKind::PreviousDay, high, price, time: c[w[1]].time, from: w[1] });
            }
        }
    }
    rests
}

/// The candle that went beyond a level first, and the one that closed back.
fn returned(c: &[Candle], r: &Rest, within: usize) -> Option<(usize, usize)> {
    let beyond = |v: f64| if r.high { v > r.price } else { v < r.price };
    // The high of yesterday is of interest today only.
    let end = if r.kind == LevelKind::PreviousDay {
        c.partition_point(|k| k.time.div_euclid(DAY) <= r.time.div_euclid(DAY))
    } else {
        c.len()
    };
    let i = (r.from..end).find(|&i| beyond(if r.high { c[i].high } else { c[i].low }))?;
    let back = (i..c.len().min(i + within)).find(|&k| !beyond(c[k].close))?;
    Some((i, back))
}

/// Every single level that was swept: the candle beyond it, the one that closed
/// back, and whether it was a high. Known with the second candle and never
/// changed by later ones, unlike events that sum up several levels.
pub(super) fn returns(c: &[Candle], tf: Timeframe, reading: &Reading) -> Vec<(usize, usize, bool)> {
    let rests = rests_in(c, tf, reading);
    rests.iter().filter_map(|r| returned(c, r, reading.back).map(|(i, back)| (i, back, r.high))).collect()
}

/// Ascending by the candle that went beyond. `c`: closed ones only.
pub(super) fn sweeps_in(c: &[Candle], tf: Timeframe, units: Units, reading: &Reading) -> Vec<SweepEvent> {
    let efforts = efforts(c);
    let rests = rests_in(c, tf, reading);
    let rank = |k: LevelKind| match k {
        LevelKind::PreviousDay => 2,
        LevelKind::Equal => 1,
        _ => 0,
    };
    let mut events: BTreeMap<(usize, bool), SweepEvent> = BTreeMap::new();
    for r in &rests {
        let outer = |k: &Candle| if r.high { k.high } else { k.low };
        let Some((i, back)) = returned(c, r, reading.back) else { continue };
        let extreme = c[i..=back].iter().map(outer).fold(r.price, |a, b| if r.high { a.max(b) } else { a.min(b) });
        let event = SweepEvent {
            time: c[i].time,
            back: c[back].time,
            direction: Direction::of(!r.high),
            kind: r.kind,
            price: r.price,
            since: r.time,
            levels: 1,
            extreme,
            depth: units.pips((extreme - r.price).abs()),
            ticks: efforts[i].map(|e| round(e, 1)),
        };
        let own = events.entry((i, r.high)).or_insert_with(|| SweepEvent { levels: 0, ..event.clone() });
        let levels = own.levels + 1;
        if rank(event.kind) > rank(own.kind) {
            *own = event;
        }
        own.levels = levels;
    }
    events.into_values().collect()
}

/// `m1`: candles of the server. Minutes that were recorded count by their
/// ticks, all others by where the candle closed within its range.
pub fn cumulative_delta(
    t: &[Tick],
    m1: &[Candle],
    tf: Timeframe,
    count: usize,
    digits: u32,
) -> Option<CumulativeDelta> {
    let ways = directions(t, 10f64.powi(-(digits as i32)));
    let minute = |time: i64| time.div_euclid(MINUTE) * MINUTE;
    // Ticks, their balance, and whether something is missing.
    let mut own: BTreeMap<i64, (u32, i32, bool)> = BTreeMap::new();
    for (t, way) in t.iter().zip(&ways) {
        let m = own.entry(minute(t.time)).or_default();
        m.0 += 1;
        m.1 += way.map_or(0, |up| if up { 1 } else { -1 });
        m.2 |= t.gap;
    }
    if let Some(mut first) = own.first_entry() {
        first.get_mut().2 = true;
    }
    let begin = |time: i64| time.div_euclid(length(tf)) * length(tf);
    let mut bars: BTreeMap<i64, (f64, usize, usize)> = BTreeMap::new();
    let mut since = None;
    for k in m1 {
        let seen = own.get(&k.time).filter(|m| !m.2 && f64::from(m.0) >= WHOLE * k.tick_volume as f64);
        let range = k.high - k.low;
        let delta = match seen {
            Some(m) => f64::from(m.1),
            None if range > 0.0 => k.tick_volume as f64 * (k.close - k.open) / range,
            None => 0.0,
        };
        since = if seen.is_some() { since.or(Some(k.time)) } else { None };
        let bar = bars.entry(begin(k.time)).or_default();
        *bar = (bar.0 + delta, bar.1 + 1, bar.2 + usize::from(seen.is_some()));
    }
    let (mut day, mut sum) = (i64::MIN, 0.0);
    let mut out: Vec<DeltaBar> = bars
        .into_iter()
        .map(|(time, (delta, minutes, recorded))| {
            if time.div_euclid(DAY) != day {
                (day, sum) = (time.div_euclid(DAY), 0.0);
            }
            sum += delta;
            let recorded = round(100.0 * recorded as f64 / minutes as f64, 0);
            DeltaBar { time, delta: round(delta, 0), cumulative: round(sum, 0), recorded }
        })
        .collect();
    out.drain(..out.len().saturating_sub(count.clamp(1, 1000)));
    let first = out.first()?.time;
    let used = &m1[m1.partition_point(|k| k.time < first)..];
    let mut caveats = vec![Caveat::TickVolume, Caveat::TickRule];
    if out.iter().any(|b| b.recorded < 100.0) {
        caveats.push(Caveat::CandleRule);
    }
    let source = if out.iter().all(|b| b.recorded == 0.0) { Source::Candles } else { Source::Ticks };
    let basis = Basis { source, timeframe: Some(tf), ..Basis::candles(Timeframe::M1, used, &caveats) };
    Some(CumulativeDelta { basis, recorded_since: since, bars: out })
}

pub fn pulse(t: &[Tick], m1: &[Candle], units: Units) -> Option<Pulse> {
    let last = t.last()?;
    let ways = directions(t, 10f64.powi(-(units.digits as i32)));
    let mut each: BTreeMap<i64, u32> = BTreeMap::new();
    t.iter().for_each(|t| *each.entry(t.time.div_euclid(MINUTE)).or_default() += 1);
    // The first and the last minute are not whole.
    let whole: Vec<f64> = each.values().skip(1).take(each.len().saturating_sub(2)).map(|n| f64::from(*n)).collect();
    let usual = quantile(&sorted(whole.clone()), 0.5).filter(|_| whole.len() >= 5);
    let windows = [1u32, 5, 15].into_iter().filter_map(|minutes| {
        let from = last.time - i64::from(minutes) * MINUTE;
        // Otherwise it would pretend to be longer than it is.
        let first = t.partition_point(|t| t.time <= from).checked_sub(1)? + 1;
        let part = &t[first..];
        let average = mean(&part.iter().map(|t| t.bid).collect::<Vec<_>>());
        let count = |up: bool| ways[first..].iter().filter(|w| **w == Some(up)).count() as f64;
        let (up, down) = (count(true), count(false));
        Some(PulseWindow {
            minutes,
            ticks: part.len(),
            deviation: units.pips(last.bid - average),
            pressure: if up + down > 0.0 { round(100.0 * (up - down) / (up + down), 0) } else { 0.0 },
            speed: usual.map(|u| round(part.len() as f64 / f64::from(minutes) / u, 2)),
        })
    });
    let windows: Vec<_> = windows.collect();
    let coverage = coverage(t, m1);
    let basis = basis(t, None, &coverage, &[Caveat::TickVolume, Caveat::TickRule]);
    (!windows.is_empty()).then_some(Pulse { basis, coverage, windows })
}
