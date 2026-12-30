//! A table for training models: what was known when each candle closed, and
//! what came of it. Everything but the label only looks back.

use lumenview_api::{Candle, Side, Timeframe};

use super::activity::{CumulativeDelta, returns};
use super::{Basis, Caveat};
use crate::clock::{DAY, HOUR, follows_new_york, session_at, to_utc, weekday};
use crate::hours::Hours;
use crate::label::{Barrier, BarrierRule, every, triple_barrier};
use crate::levels::length;
use crate::reading::Reading;
use crate::series::{ATR, atr, closed, closes, ema, macd, rsi};
use crate::structure::{Found, find, ranges_at};
use crate::types::{BreakKind, Direction, SessionKind, round, types};
use crate::volume::{ratios, vwap};
use crate::zones::{block, gap};

/// Candles before the first row that only averages and zones look at.
pub const LEAD: usize = 500;
/// So many rows can one table have.
pub const MOST_ROWS: usize = 60_000;
/// `in_ote` is always this part of the move, whatever the user set: a column must always mean the same.
const OTE: (f64, f64) = (0.62, 0.79);
/// Candles that tell what is usual.
const USUAL: usize = 100;
const TRAIN: f64 = 0.7;
const VALIDATE: f64 = 0.15;

types! {
    #[derive(Copy, Eq, Hash)]
    enum FeatureGroup {
        /// Bias, BOS, CHoCH, sweeps, distances to averages and swings, momentum.
        Trend,
        /// Average true range, realized volatility and the shape of the candle.
        Volatility,
        /// Tick volume, absolute and against what is usual at this time of day.
        Volume,
        /// Session, hour and weekday.
        Time,
        /// Distances to open order blocks and fair value gaps, and the OTE zone.
        Zones,
        /// Ticks up minus ticks down. Only where ticks were recorded.
        Orderflow,
    }

    /// What a model is to learn. It looks into the future, so it must never be an input.
    #[derive(Copy)]
    #[serde(tag = "by")]
    enum Goal {
        /// For a purchase at the open of the next candle. 1: the target came first, -1: the stop, 0: neither in time.
        TripleBarrier(BarrierRule),
        /// How far the price moved after so many candles, in average true ranges.
        Return { candles: usize },
    }

    #[derive(Copy, Eq, Hash)]
    enum Part {
        Train,
        Validate,
        Test,
        /// Its label reaches into the next part, so it belongs to none.
        Gap,
    }

    struct Row {
        /// Begin of the candle on the broker's clock. All values are known at its end.
        pub time: i64,
        /// The same in UTC, if the broker's clock is known.
        pub utc: Option<i64>,
        /// In the order of `columns`. `None`: not known then, which is not the same as 0.
        pub values: Vec<Option<f64>>,
        /// `None`: not known yet.
        pub label: Option<f64>,
        /// When the label was known, on the broker's clock.
        pub known: Option<i64>,
        /// Overlapping labels tell the same story. 1: no overlap, near 0: many. Only for the triple barrier.
        pub weight: Option<f64>,
        pub part: Part,
    }

    struct Dataset {
        pub basis: Basis,
        pub columns: Vec<String>,
        /// Ascending: `count` of them, beginning with number `start`.
        pub rows: Vec<Row>,
        /// How many there are in all.
        pub total: usize,
        /// The first row, so that the next page begins with `start` plus the number of rows here.
        pub start: usize,
        pub goal: Goal,
        /// Rows left out before each new part, as long as a label takes.
        pub gap: usize,
    }
}

impl Goal {
    pub fn candles(&self) -> usize {
        match self {
            Self::TripleBarrier(rule) => rule.candles,
            Self::Return { candles } => *candles,
        }
    }

    pub fn valid(&self) -> bool {
        match self {
            Self::TripleBarrier(rule) => rule.valid(),
            Self::Return { candles } => (1..=1000).contains(candles),
        }
    }
}

/// Which rows of the table.
#[derive(Debug, Clone, Copy)]
pub struct Page {
    /// Begin of the first and the last candle at most, on the broker's clock.
    pub from: i64,
    pub to: i64,
    pub start: usize,
    pub count: usize,
}

type Column = Vec<Option<f64>>;

struct Table<'a> {
    c: &'a [Candle],
    range: Vec<f64>,
    names: Vec<&'static str>,
    columns: Vec<Column>,
}

impl Table<'_> {
    fn add(&mut self, name: &'static str, digits: u32, value: impl Fn(usize) -> f64) {
        self.names.push(name);
        let column = (0..self.c.len()).map(|i| Some(value(i)).filter(|v| v.is_finite()).map(|v| round(v, digits)));
        self.columns.push(column.collect());
    }

    /// A price difference in average true ranges, so that all symbols and years are alike.
    fn scaled(&mut self, name: &'static str, value: impl Fn(usize) -> f64) {
        let range = self.range.clone();
        self.add(name, 4, |i| if range[i] > 0.0 { value(i) / range[i] } else { f64::NAN });
    }
}

/// `all` may begin before `page.from`, which averages and zones need. `None`
/// without candles in that time.
#[allow(clippy::too_many_arguments)]
pub fn dataset(
    all: &[Candle],
    delta: Option<&CumulativeDelta>,
    tf: Timeframe,
    groups: &[FeatureGroup],
    goal: Goal,
    page: Page,
    clock: (i64, Option<i64>),
    reading: &Reading,
) -> Option<Dataset> {
    let c = closed(all);
    let first = c.partition_point(|k| k.time < page.from);
    let end = c.partition_point(|k| k.time <= page.to);
    let first = first.max(end.saturating_sub(MOST_ROWS));
    if first >= end || !goal.valid() {
        return None;
    }
    let mut t = Table { c, range: atr(c, ATR), names: vec![], columns: vec![] };
    let found = find(c, reading);
    let utc = |i: usize| clock.1.map(|offset| to_utc(c[i].time, clock.0, offset));
    let has = |g: FeatureGroup| groups.contains(&g);
    if has(FeatureGroup::Trend) {
        trend(&mut t, &found, tf);
    }
    if has(FeatureGroup::Volatility) {
        volatility(&mut t);
    }
    if has(FeatureGroup::Volume) {
        volume(&mut t);
    }
    if has(FeatureGroup::Time) {
        times(&mut t, tf, &utc, &reading.hours);
    }
    if has(FeatureGroup::Zones) {
        zones(&mut t, &found);
    }
    if has(FeatureGroup::Orderflow) {
        orderflow(&mut t, delta);
    }

    let labels = labels(c, &t.range, tf, goal);
    let total = end - first;
    let gap = goal.candles();
    let border = |part: f64| first + (total as f64 * part).round() as usize;
    let (validate, test) = (border(TRAIN), border(TRAIN + VALIDATE));
    let part = |i: usize| match i {
        // A trade begins with the next candle, so the label of `i` needs those up to `i + gap`.
        i if i < validate && i + gap >= validate => Part::Gap,
        i if i < validate => Part::Train,
        i if i < test && i + gap >= test => Part::Gap,
        i if i < test => Part::Validate,
        _ => Part::Test,
    };
    let start = page.start.min(total);
    let shown = first + start..(first + start + page.count).min(end);
    let rows = shown.map(|i| Row {
        time: c[i].time,
        utc: utc(i),
        values: t.columns.iter().map(|column| column[i]).collect(),
        label: labels[i].map(|l| l.0),
        known: labels[i].map(|l| l.1),
        weight: labels[i].and_then(|l| l.2),
        part: part(i),
    });
    let mut caveats = vec![];
    if [FeatureGroup::Volume, FeatureGroup::Orderflow].iter().any(|g| has(*g)) {
        caveats.push(Caveat::TickVolume);
    }
    if has(FeatureGroup::Orderflow) {
        caveats.push(Caveat::TickRule);
    }
    // Then the distance to UTC is only known for today.
    if clock.1.is_some_and(|offset| !follows_new_york(clock.0, offset)) {
        caveats.push(Caveat::ClockShift);
    }
    Some(Dataset {
        basis: Basis::candles(tf, &c[first..end], &caveats),
        rows: rows.collect(),
        columns: t.names.iter().map(|n| (*n).to_owned()).collect(),
        total,
        start,
        goal,
        gap,
    })
}

/// Value, when it was known, and its weight.
type Labeled = Option<(f64, i64, Option<f64>)>;

fn labels(c: &[Candle], range: &[f64], tf: Timeframe, goal: Goal) -> Vec<Labeled> {
    let mut out = vec![None; c.len()];
    match goal {
        Goal::TripleBarrier(rule) => {
            let Some(all) = triple_barrier(c, tf, &rule, &every(c.len(), Side::Buy)) else { return out };
            let mut at = 0;
            for l in all.labels {
                while c[at].time < l.time {
                    at += 1;
                }
                let value = match l.barrier {
                    Barrier::Profit => 1.0,
                    Barrier::Stop | Barrier::Unclear => -1.0,
                    Barrier::Time => 0.0,
                };
                out[at] = Some((value, l.known, Some(l.weight)));
            }
        }
        Goal::Return { candles } => {
            for i in 0..c.len().saturating_sub(candles) {
                let last = &c[i + candles];
                if range[i] > 0.0 {
                    let moved = round((last.close - c[i + 1].open) / range[i], 4);
                    out[i] = Some((moved, last.time + length(tf), None));
                }
            }
        }
    }
    out
}

fn sign(up: bool) -> f64 {
    if up { 1.0 } else { -1.0 }
}

fn trend(t: &mut Table, found: &Found, tf: Timeframe) {
    let (c, n) = (t.c, t.c.len());
    let mut bias = vec![0.0; n];
    let (mut bos, mut choch, mut age) = (vec![0.0; n], vec![0.0; n], vec![f64::NAN; n]);
    for (k, b) in found.breaks.iter().enumerate() {
        let way = sign(b.info.direction == Direction::Up);
        *if b.info.kind == BreakKind::Bos { &mut bos[b.at] } else { &mut choch[b.at] } = way;
        for i in b.at..found.breaks.get(k + 1).map_or(n, |next| next.at) {
            (bias[i], age[i]) = (way, (i - b.at) as f64);
        }
    }
    t.add("bias", 0, |i| bias[i]);
    t.add("bos", 0, |i| bos[i]);
    t.add("choch", 0, |i| choch[i]);
    t.add("since_break", 0, |i| age[i]);
    let mut sweep = vec![0.0; n];
    for (_, back, high) in returns(c, tf, &found.reading) {
        sweep[back] = sign(!high);
    }
    t.add("sweep", 0, |i| sweep[i]);
    let all = closes(c);
    for (name, length) in [("ema20_dist", 20), ("ema50_dist", 50), ("ema200_dist", 200)] {
        let line = ema(&all, length);
        t.scaled(name, |i| c[i].close - line[i]);
    }
    for (name, back) in [("move_1", 1), ("move_4", 4), ("move_16", 16)] {
        t.scaled(name, |i| if i < back { f64::NAN } else { c[i].close - c[i - back].close });
    }
    let strength = rsi(c, 14);
    t.add("rsi", 4, |i| (strength[i] - 50.0) / 50.0);
    let bars = macd(c);
    t.scaled("macd", |i| bars[i]);
    for (name, high) in [("swing_high_dist", true), ("swing_low_dist", false)] {
        let mut last = vec![f64::NAN; n];
        let own: Vec<(usize, f64)> = found
            .pivots
            .iter()
            .filter(|p| p.swing.high == high)
            .map(|p| (p.at + found.reading.wing, p.swing.price))
            .collect();
        for (k, &(known, price)) in own.iter().enumerate() {
            let until = own.get(k + 1).map_or(n, |next| next.0);
            last[known..until].fill(price);
        }
        t.scaled(name, |i| last[i] - c[i].close);
    }
}

/// Mean and standard deviation of the last `len` values, NaN before there are so many.
fn window(values: &[f64], len: usize) -> Vec<(f64, f64)> {
    (0..values.len())
        .map(|i| {
            if i + 1 < len {
                return (f64::NAN, f64::NAN);
            }
            let part = &values[i + 1 - len..=i];
            let mean = part.iter().sum::<f64>() / len as f64;
            (mean, (part.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (len - 1) as f64).sqrt())
        })
        .collect()
}

fn volatility(t: &mut Table) {
    let c = t.c;
    let range = t.range.clone();
    t.add("atr", 8, |i| range[i]);
    let usual = window(&range, USUAL);
    t.add("atr_rel", 4, |i| range[i] / usual[i].0);
    let moves: Vec<f64> =
        (0..c.len()).map(|i| if i == 0 { f64::NAN } else { (c[i].close / c[i - 1].close).ln() }).collect();
    let realized = window(&moves, 20);
    t.add("realized", 6, |i| 100.0 * realized[i].1);
    t.scaled("range", |i| c[i].high - c[i].low);
    t.scaled("body", |i| c[i].close - c[i].open);
    t.scaled("wick_up", |i| c[i].high - c[i].open.max(c[i].close));
    t.scaled("wick_down", |i| c[i].open.min(c[i].close) - c[i].low);
}

fn volume(t: &mut Table) {
    let c = t.c;
    t.add("tick_volume", 0, |i| c[i].tick_volume as f64);
    let usual = ratios(c);
    t.add("vol_rel", 4, |i| usual[i].unwrap_or(f64::NAN));
    let logs: Vec<f64> = c.iter().map(|k| (k.tick_volume as f64).ln_1p()).collect();
    let normal = window(&logs, USUAL);
    t.add("vol_z", 4, |i| if normal[i].1 > 1e-9 { (logs[i] - normal[i].0) / normal[i].1 } else { f64::NAN });
    let mean = vwap(c);
    t.scaled("vwap_dist", |i| c[i].close - mean[i]);
}

fn times(t: &mut Table, tf: Timeframe, utc: &dyn Fn(usize) -> Option<i64>, hours: &Hours) {
    let c = t.c;
    let day = |i: usize| (weekday(c[i].time) + 6) % 7 + 1;
    t.add("weekday", 0, |i| day(i) as f64);
    if length(tf) >= DAY {
        return;
    }
    // On a circle, so that 23 and 0 o'clock are neighbours.
    let angle = |i: usize| c[i].time.rem_euclid(DAY) as f64 / DAY as f64 * std::f64::consts::TAU;
    t.add("hour", 2, |i| c[i].time.rem_euclid(DAY) as f64 / HOUR as f64);
    t.add("hour_sin", 4, |i| angle(i).sin());
    t.add("hour_cos", 4, |i| angle(i).cos());
    let at: Vec<Option<Option<SessionKind>>> = (0..c.len()).map(|i| utc(i).map(|t| session_at(t, hours))).collect();
    let both = SessionKind::Overlap;
    for (name, kinds) in [
        ("asia", [SessionKind::Asia, SessionKind::Asia]),
        ("london", [SessionKind::London, both]),
        ("new_york", [SessionKind::NewYork, both]),
    ] {
        let one = |now: Option<SessionKind>| f64::from(u8::from(now.is_some_and(|s| kinds.contains(&s))));
        t.add(name, 0, |i| at[i].map_or(f64::NAN, one));
    }
}

/// Distance of the price to the nearest open zone below or above, 0 within.
fn nearest(open: &[(f64, f64)], close: f64, below: bool) -> f64 {
    let far = |&(bottom, top): &(f64, f64)| if below { close - top } else { bottom - close };
    open.iter().map(far).map(|d| d.max(0.0)).fold(f64::NAN, f64::min)
}

fn zones(t: &mut Table, found: &Found) {
    let (c, n) = (t.c, t.c.len());
    let range = t.range.clone();
    // Bottom and top of what is open: demand below the price and supply above.
    let mut blocks: [Vec<(f64, f64)>; 2] = Default::default();
    let mut gaps: [Vec<(f64, f64)>; 2] = Default::default();
    let mut far = [[vec![f64::NAN; n], vec![f64::NAN; n]], [vec![f64::NAN; n], vec![f64::NAN; n]]];
    let mut breaks = found.breaks.iter().peekable();
    for i in 0..n {
        for up in [true, false] {
            let side = usize::from(!up);
            // A close beyond ends a block, a touch takes its part of a gap.
            blocks[side].retain(|z| if up { c[i].close >= z.0 } else { c[i].close <= z.1 });
            gaps[side].iter_mut().for_each(|z| if up { z.1 = z.1.min(c[i].low) } else { z.0 = z.0.max(c[i].high) });
            gaps[side].retain(|z| z.1 > z.0);
            // Only this candle completes the gap of the one before.
            if i >= 2 {
                gaps[side].extend(gap(c, &range, found, i - 1, up));
            }
        }
        while let Some(b) = breaks.next_if(|b| b.at == i) {
            let (_, bottom, top) = block(c, b);
            let own = &mut blocks[usize::from(b.info.direction != Direction::Up)];
            if !own.contains(&(bottom, top)) {
                own.push((bottom, top));
            }
        }
        for side in 0..2 {
            far[0][side][i] = nearest(&blocks[side], c[i].close, side == 0);
            far[1][side][i] = nearest(&gaps[side], c[i].close, side == 0);
        }
    }
    let names = [["ob_below_dist", "ob_above_dist"], ["fvg_below_dist", "fvg_above_dist"]];
    for (names, far) in names.iter().zip(&far) {
        for (name, far) in names.iter().zip(far) {
            t.scaled(name, |i| far[i]);
        }
    }
    let ranges = ranges_at(c, found);
    // How much of the last move the price has taken back, and whether that is the zone of an optimal entry.
    let back = |i: usize| {
        let (up, low, high) = ranges[i]?;
        (high > low).then(|| (if up { high - c[i].close } else { c[i].close - low }) / (high - low))
    };
    t.add("retraced", 4, |i| back(i).unwrap_or(f64::NAN));
    t.add("in_ote", 0, |i| back(i).map_or(f64::NAN, |b| f64::from(u8::from((OTE.0..=OTE.1).contains(&b)))));
}

fn orderflow(t: &mut Table, delta: Option<&CumulativeDelta>) {
    let c = t.c;
    // Bars that were estimated from candles would repeat what the candle says.
    let since = delta.and_then(|d| d.recorded_since);
    let own = |i: usize| {
        let d = delta?;
        since.filter(|s| *s <= c[i].time)?;
        d.bars.binary_search_by_key(&c[i].time, |b| b.time).ok().map(|k| &d.bars[k])
    };
    t.add("delta", 0, |i| own(i).map_or(f64::NAN, |b| b.delta));
    t.add("delta_rel", 4, |i| own(i).map_or(f64::NAN, |b| b.delta / (c[i].tick_volume.max(1)) as f64));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::MINUTE;
    use crate::entry::ote;
    use crate::study::math::Dice;

    const EVERY: [FeatureGroup; 6] = [
        FeatureGroup::Trend,
        FeatureGroup::Volatility,
        FeatureGroup::Volume,
        FeatureGroup::Time,
        FeatureGroup::Zones,
        FeatureGroup::Orderflow,
    ];
    const GOAL: Goal = Goal::TripleBarrier(BarrierRule { profit: 2.0, stop: 1.0, candles: 12 });
    const PAGE: Page = Page { from: 0, to: i64::MAX, start: 0, count: usize::MAX / 2 };
    /// Monday, 12 January 2026, in winter: the broker's clock is two hours ahead.
    const NOW: (i64, Option<i64>) = (1_768_176_000_000, Some(2 * HOUR));

    fn history(n: usize) -> Vec<Candle> {
        let mut dice = Dice(7);
        let mut p = 1.1;
        let mut noise = move |size: f64| (dice.below(2_001) as f64 / 1000.0 - 1.0) * size;
        (0..n)
            .map(|i| {
                let open = p;
                p += noise(0.0008);
                let (high, low) = (open.max(p) + noise(0.0003).abs(), open.min(p) - noise(0.0003).abs());
                let tick_volume = (500.0 + noise(300.0)) as u64;
                Candle { time: NOW.0 + i as i64 * 15 * MINUTE, open, high, low, close: p, tick_volume, closed: true }
            })
            .collect()
    }

    fn made(c: &[Candle], page: Page) -> Dataset {
        dataset(c, None, Timeframe::M15, &EVERY, GOAL, page, NOW, &Reading::USUAL).unwrap()
    }

    #[test]
    fn no_row_knows_the_future() {
        past_only(&Reading::USUAL);
        // A swing with more candles on each side is known later.
        past_only(&Reading { wing: 9, back: 6, gap: 0.0, quiet: 40, ..Reading::USUAL });
    }

    fn past_only(reading: &Reading) {
        let c = history(1500);
        let made = |c: &[Candle]| dataset(c, None, Timeframe::M15, &EVERY, GOAL, PAGE, NOW, reading).unwrap();
        let whole = made(&c);
        assert_eq!(whole.rows.len(), 1500);
        for cut in (300..1500).step_by(37) {
            let then = made(&c[..cut]);
            for (a, b) in then.rows.iter().zip(&whole.rows) {
                assert_eq!((a.time, &a.values), (b.time, &b.values), "cut at {cut}");
                // A label is missing until it is known, but never another one.
                assert!(a.label.is_none() || (a.label, a.known) == (b.label, b.known));
                assert!(a.known.is_none_or(|k| k <= c[cut - 1].time + 15 * MINUTE));
            }
            assert!(then.rows[cut - 1].label.is_none(), "the result of the last one is missing");
        }
        // Each column says something in the end, but for ticks that nobody recorded.
        for (k, name) in whole.columns.iter().enumerate() {
            let known = whole.rows.iter().filter(|r| r.values[k].is_some()).count();
            assert_eq!(known > 700, !name.starts_with("delta"), "{name}: {known}");
        }
    }

    #[test]
    fn the_zone_is_the_one_in_the_chart() {
        let c = history(900);
        let all = made(&c, PAGE);
        let at = all.columns.iter().position(|n| n == "in_ote").unwrap();
        let mut seen = 0;
        for i in (100..900).step_by(7) {
            let Some(zone) = ote(&c[..=i], &find(&c[..=i], &Reading::USUAL), 9, &Reading::USUAL) else {
                assert_eq!(all.rows[i].values[at], None);
                continue;
            };
            let close = c[i].close;
            let inside = (zone.bottom..=zone.top).contains(&close);
            assert_eq!(all.rows[i].values[at], Some(f64::from(u8::from(inside))), "{i}");
            seen += usize::from(inside);
        }
        assert!(seen > 3);
    }

    #[test]
    fn parts_follow_each_other_with_a_gap() {
        let c = history(1000);
        let all = made(&c, PAGE);
        let count = |p: Part| all.rows.iter().filter(|r| r.part == p).count();
        assert_eq!((count(Part::Train), count(Part::Validate), count(Part::Gap)), (688, 138, 24));
        assert_eq!(count(Part::Test), 150);
        let order: Vec<Part> = all.rows.iter().map(|r| r.part).fold(vec![], |mut v, p| {
            if v.last() != Some(&p) {
                v.push(p);
            }
            v
        });
        assert_eq!(order, [Part::Train, Part::Gap, Part::Validate, Part::Gap, Part::Test]);
        // No label of one part looks at a candle of the next.
        let first = all.rows.iter().find(|r| r.part == Part::Validate).unwrap().time;
        assert!(all.rows.iter().filter(|r| r.part == Part::Train).filter_map(|r| r.known).all(|known| known <= first));
    }

    #[test]
    fn pages_are_parts_of_the_whole() {
        let c = history(700);
        let page = Page { from: c[LEAD].time, ..PAGE };
        let all = made(&c, page);
        assert_eq!((all.total, all.rows.len(), all.rows[0].time), (200, 200, c[LEAD].time));
        let second = made(&c, Page { start: 150, count: 100, ..page });
        assert_eq!((second.start, second.rows.len(), second.total), (150, 50, 200));
        assert_eq!(second.rows[..], all.rows[150..]);
        assert_eq!(all.rows[0].utc, Some(c[LEAD].time - 2 * HOUR));
        let past = Page { from: i64::MAX, ..PAGE };
        assert!(dataset(&c, None, Timeframe::M15, &EVERY, GOAL, past, NOW, &Reading::USUAL).is_none());
        let far =
            dataset(&c, None, Timeframe::M15, &[], Goal::Return { candles: 4 }, PAGE, NOW, &Reading::USUAL).unwrap();
        let (i, moved) = (200, far.rows[200].label.unwrap());
        assert_eq!(moved, round((c[i + 4].close - c[i + 1].open) / atr(&c, ATR)[i], 4));
        assert!(far.columns.is_empty() && far.rows[695].label.is_some() && far.rows[696].label.is_none());
    }
}
