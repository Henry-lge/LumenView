//! The log of events in full: how strong each one was, and what the price did in the hour after it.
//!
//! Everything but `later` and `outcome` uses only candles up to `known`, so
//! nothing here changes once it is listed.

use lumenview_api::{Candle, Timeframe};

use crate::build::Units;
use crate::clock::{HOUR, MINUTE};
use crate::events::{Past, collect};
use crate::levels::length;
use crate::reading::Reading;
use crate::series::{ATR, atr, closed};
use crate::structure::find;
use crate::study::{DivergenceOf, absorption, divergences, efforts};
use crate::types::{BreakKind, Direction, LevelKind, Note, NoteKind, Unit, ZoneKind, round, types};
use crate::zones::{blocks_formed, gaps_formed};

/// Beyond the level by so many average true ranges, for a point each.
const FAR: [f64; 2] = [0.25, 0.75];
/// So many times the usual ticks, for one more.
const BUSY: f64 = 1.5;
/// Absorption has at least 2 points, whatever ticks the user lets it begin with. One more from each of these on.
const EFFORTS: [f64; 3] = [2.5, 3.0, 4.0];
const QUARTER: i64 = 15 * MINUTE;

types! {
    #[derive(Copy, Eq, Hash)]
    enum HappenedKind {
        Swept, Broken, Bos, Choch, SpreadHigh, SetupActive, Divergence, OrderBlock, FairValueGap, Absorption,
    }

    /// What became of the plan of a setup. In a candle that reached both, the stop counts.
    #[derive(Copy, Eq, Hash)]
    enum PlanOutcome { Running, Target, Stop }

    struct Happened {
        /// Begin of the candle, or the moment, on the server's clock.
        pub time: i64,
        /// When it was certain: the end of the candle that proved it.
        pub known: i64,
        pub kind: HappenedKind,
        pub timeframe: Option<Timeframe>,
        pub level: Option<LevelKind>,
        /// Whether `level` is a high.
        pub high: Option<bool>,
        /// Of a divergence, what did not follow the price.
        pub of: Option<DivergenceOf>,
        /// Where the price is expected to go. A swept high points down.
        pub direction: Option<Direction>,
        pub price: Option<f64>,
        /// 1 to `scale`. Unknown for divergences, spreads and without enough candles before.
        pub strength: Option<u8>,
        /// 5, or 10 for setups and zones.
        pub scale: u8,
        /// How far the price went within the hour after `known`, in `unit`. Unknown until that hour is over.
        pub later: Option<f64>,
        /// Only for setups.
        pub outcome: Option<PlanOutcome>,
    }

    struct EventLog {
        pub symbol: String,
        pub digits: u32,
        pub unit: Unit,
        /// Since when it is complete. `None` without any candles.
        pub from: Option<i64>,
        /// Without the broker's clock there are no levels of sessions.
        pub clock: bool,
        /// Newest first.
        pub events: Vec<Happened>,
    }
}

/// The plan of a setup when it became active.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Planned {
    pub time: i64,
    pub timeframe: Timeframe,
    pub stop: f64,
    pub target: f64,
    pub score: u8,
}

/// The candles of a timeframe with what is usual there.
struct Frame<'a> {
    tf: Timeframe,
    c: &'a [Candle],
    ranges: Vec<f64>,
    efforts: Vec<Option<f64>>,
}

impl<'a> Frame<'a> {
    fn new(tf: Timeframe, all: &'a [Candle]) -> Self {
        let c = closed(all);
        Self { tf, c, ranges: atr(c, ATR), efforts: efforts(c) }
    }

    fn at(&self, time: i64) -> Option<usize> {
        self.c.binary_search_by_key(&time, |k| k.time).ok()
    }

    fn end(&self, i: usize) -> i64 {
        self.c[i].time + length(self.tf)
    }

    /// 1 to 5 for a move of `far` beyond a level at candle `i`.
    fn strength(&self, i: usize, far: f64, heavy: bool) -> Option<u8> {
        // The candle itself must not make its own range usual.
        let range = self.ranges[i.checked_sub(1)?];
        let far = Some(far / range).filter(|f| f.is_finite())?;
        let busy = self.efforts[i].is_some_and(|e| e >= BUSY);
        Some(1 + FAR.iter().filter(|f| far >= **f).count() as u8 + u8::from(busy) + u8::from(heavy))
    }
}

/// `plans` and `m5` belong to the active setups among the notes.
pub(crate) fn happened(p: &Past, symbol: &str, digits: u32, plans: &[Planned], m5: &[Candle]) -> EventLog {
    let units = Units::of(symbol, digits);
    let base = collect(p);
    let mut out = EventLog {
        symbol: symbol.into(),
        digits,
        unit: units.unit,
        from: base.from,
        clock: base.clock,
        events: vec![],
    };
    let Some(from) = base.from else { return out };
    let frames = p.lists.map(|(tf, list)| Frame::new(tf, list));
    let m15 = &frames[0];

    for n in &base.events {
        // Breaks come from the candles below, with those of M15.
        let found = match n.kind {
            NoteKind::Swept | NoteKind::Broken => of_level(n, m15, p.reading.back),
            NoteKind::SetupActive | NoteKind::SpreadHigh => Some(of_moment(n, plans, m5)),
            NoteKind::Bos | NoteKind::Choch => None,
        };
        out.events.extend(found);
    }
    for f in &frames {
        out.events.extend(of_candles(f, &p.reading).into_iter().filter(|h| h.time >= from));
    }
    for h in &mut out.events {
        h.later = hour_after(h.known, m15.c).map(|v| units.pips(v));
    }
    out.events.sort_by_key(|h| std::cmp::Reverse((h.time, h.known)));
    out
}

fn plain(kind: HappenedKind, time: i64, known: i64) -> Happened {
    Happened {
        time,
        known,
        kind,
        timeframe: None,
        level: None,
        high: None,
        of: None,
        direction: None,
        price: None,
        strength: None,
        scale: 5,
        later: None,
        outcome: None,
    }
}

fn of_level(n: &Note, f: &Frame, back: usize) -> Option<Happened> {
    let (price, high, level) = (n.price?, n.high?, n.level?);
    // The running candle is not among the closed ones.
    let i = f.at(n.time)?;
    let sign = if high { 1.0 } else { -1.0 };
    let beyond = |v: f64| (v - price) * sign;
    let broken = n.kind == NoteKind::Broken;
    let (last, far) = if broken {
        (i + back - 1, beyond(f.c[i].close))
    } else {
        // Certain once a candle closes back.
        let back = (i..f.c.len()).find(|&k| beyond(f.c[k].close) <= 0.0)?;
        (back, f.c[i..=back].iter().map(|k| beyond(if high { k.high } else { k.low })).fold(0.0, f64::max))
    };
    (last < f.c.len()).then_some(())?;
    let heavy = matches!(level, LevelKind::PreviousDay | LevelKind::PreviousWeek);
    Some(Happened {
        timeframe: Some(f.tf),
        level: Some(level),
        high: Some(high),
        direction: Some(Direction::of(high == broken)),
        price: Some(price),
        strength: f.strength(i, far, heavy),
        ..plain(if broken { HappenedKind::Broken } else { HappenedKind::Swept }, n.time, f.end(last))
    })
}

fn of_moment(n: &Note, plans: &[Planned], m5: &[Candle]) -> Happened {
    let setup = n.kind == NoteKind::SetupActive;
    let plan = plans.iter().find(|x| setup && x.time == n.time && Some(x.timeframe) == n.timeframe);
    let up = n.direction == Some(Direction::Up);
    Happened {
        timeframe: n.timeframe,
        direction: n.direction,
        price: n.price,
        strength: plan.map(|x| x.score),
        scale: if setup { 10 } else { 5 },
        outcome: plan.and_then(|x| outcome(x, up, m5)),
        ..plain(if setup { HappenedKind::SetupActive } else { HappenedKind::SpreadHigh }, n.time, n.time)
    }
}

/// From the first candle that began after it: of the one before it is not known what came first.
/// The running one does not count, as it could still turn a target into a stop.
fn outcome(p: &Planned, up: bool, m5: &[Candle]) -> Option<PlanOutcome> {
    let m5 = closed(m5);
    m5.first().filter(|k| k.time <= p.time)?;
    let after = &m5[m5.partition_point(|k| k.time < p.time)..];
    let hit = after.iter().find_map(|k| {
        let (stop, target) =
            if up { (k.low <= p.stop, k.high >= p.target) } else { (k.high >= p.stop, k.low <= p.target) };
        if stop { Some(PlanOutcome::Stop) } else { target.then_some(PlanOutcome::Target) }
    });
    Some(hit.unwrap_or(PlanOutcome::Running))
}

fn of_candles(f: &Frame, r: &Reading) -> Vec<Happened> {
    let (tf, c) = (f.tf, f.c);
    let found = find(c, r);
    let mut out = Vec::new();
    for b in &found.breaks {
        let kind = if b.info.kind == BreakKind::Bos { HappenedKind::Bos } else { HappenedKind::Choch };
        let far = (c[b.at].close - b.info.price).abs();
        out.push(Happened {
            direction: Some(b.info.direction),
            price: Some(b.info.price),
            strength: f.strength(b.at, far, length(tf) >= HOUR),
            ..plain(kind, b.info.time, f.end(b.at))
        });
    }
    let zones = blocks_formed(c, &f.ranges, &found).into_iter().chain(gaps_formed(c, &f.ranges, &found));
    for (at, z) in zones {
        let kind = if z.kind == ZoneKind::OrderBlock { HappenedKind::OrderBlock } else { HappenedKind::FairValueGap };
        out.push(Happened {
            direction: Some(z.direction),
            // The edge that the price reaches first when it comes back.
            price: Some(if z.direction == Direction::Up { z.top } else { z.bottom }),
            strength: Some(z.strength),
            scale: 10,
            ..plain(kind, c[at].time, f.end(at))
        });
    }
    for d in divergences(c, None, tf, r).map(|d| d.divergences).unwrap_or_default() {
        out.push(Happened {
            direction: Some(d.direction),
            price: Some(d.prices[1]),
            of: Some(d.of),
            ..plain(HappenedKind::Divergence, d.times[1], d.known)
        });
    }
    for a in absorption(c, tf, r).map(|a| a.places).unwrap_or_default() {
        // It may still go on with the next candle.
        if c.last().is_none_or(|k| k.time + length(tf) <= a.to) {
            continue;
        }
        let strength = 2 + EFFORTS.iter().filter(|e| a.effort >= **e).count() as u8;
        out.push(Happened {
            direction: a.direction,
            price: Some(if a.direction == Some(Direction::Down) { a.high } else { a.low }),
            strength: Some(strength),
            ..plain(HappenedKind::Absorption, a.from, a.to + length(tf))
        });
    }
    for h in &mut out {
        h.timeframe = Some(tf);
    }
    out
}

/// From the last close before `known` to the last one within the hour after it.
/// `None` until a candle proves that the hour is over, and without any in it.
fn hour_after(known: i64, m15: &[Candle]) -> Option<f64> {
    // Moments lie within a candle, then its end counts.
    let known = known + (-known).rem_euclid(QUARTER);
    let until = known + HOUR;
    m15.last().filter(|k| k.time + QUARTER >= until)?;
    let start = m15.partition_point(|k| k.time < known);
    let end = m15.partition_point(|k| k.time < until);
    let before = m15.get(start.checked_sub(1)?)?;
    // After a pause that is no longer the price at that time.
    (end > start && before.time + QUARTER == known).then(|| round(m15[end - 1].close - before.close, 8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::DAY;
    use crate::levels::bounds;

    /// Monday, 12 January 2026.
    const MONDAY: i64 = 1_768_176_000_000;

    /// Ten days that go up and down in waves of several lengths, with ticks that vary.
    fn m15(n: i64) -> Vec<Candle> {
        let at = |i: i64| {
            let x = i as f64;
            1.1 + (x / 17.0).sin() * 0.004 + (x / 5.3).sin() * 0.0015 + (x * 1.7).sin() * 0.0004 + x * 0.000_004
        };
        let one = |i: i64| Candle {
            time: MONDAY + i * QUARTER,
            open: at(i),
            high: at(i).max(at(i + 1)) + 0.0002 * (1 + i % 3) as f64,
            low: at(i).min(at(i + 1)) - 0.0002 * (1 + i % 4) as f64,
            close: at(i + 1),
            tick_volume: (100 + (i * 37) % 90 + if i % 23 == 0 { 400 } else { 0 }) as u64,
            closed: true,
        };
        (0..n).map(one).collect()
    }

    /// The same as longer candles. The last one is still running if it is not complete.
    fn longer(c: &[Candle], tf: Timeframe) -> Vec<Candle> {
        let per = (length(tf) / QUARTER) as usize;
        let one = |p: &[Candle]| {
            let (high, low) = bounds(p);
            Candle {
                time: p[0].time,
                open: p[0].open,
                high,
                low,
                close: p[p.len() - 1].close,
                tick_volume: p.iter().map(|k| k.tick_volume).sum(),
                closed: p.len() == per,
            }
        };
        c.chunks(per).map(one).collect()
    }

    fn log(c: &[Candle]) -> EventLog {
        let [h1, h4, d1] = [Timeframe::H1, Timeframe::H4, Timeframe::D1].map(|tf| longer(c, tf));
        let lists = [(Timeframe::M15, c), (Timeframe::H1, &h1[..]), (Timeframe::H4, &h4[..]), (Timeframe::D1, &d1[..])];
        let now = c.last().unwrap().time + QUARTER;
        happened(
            &Past { lists, offset: Some(0), now, notes: vec![], days: 30, reading: Reading::USUAL },
            "EURUSD",
            5,
            &[],
            &[],
        )
    }

    #[test]
    fn nothing_changes_once_it_is_known() {
        let all = m15(10 * 96);
        let whole = log(&all);
        for kind in [
            HappenedKind::Swept,
            HappenedKind::Broken,
            HappenedKind::Bos,
            HappenedKind::Choch,
            HappenedKind::Divergence,
            HappenedKind::OrderBlock,
            HappenedKind::FairValueGap,
            HappenedKind::Absorption,
        ] {
            assert!(whole.events.iter().any(|h| h.kind == kind), "{kind:?} is missing in the test data");
        }
        for n in (300..960).step_by(7) {
            let end = MONDAY + n as i64 * QUARTER;
            let then = log(&all[..n]);
            assert!(then.events.iter().all(|h| h.known <= end), "known only later, at {n}");
            let blank = |h: &Happened| Happened { later: None, ..h.clone() };
            let before: Vec<_> = whole.events.iter().filter(|h| h.known <= end).map(blank).collect();
            assert_eq!(then.events.iter().map(blank).collect::<Vec<_>>(), before, "at {n}");
            // The hour after is either the same as later, or still open.
            let later = whole.events.iter().filter(|h| h.known <= end);
            for (a, b) in then.events.iter().zip(later) {
                assert_eq!(a.later, if a.known + HOUR <= end { b.later } else { None });
            }
        }
    }

    #[test]
    fn the_hour_has_to_be_over_and_to_have_candles() {
        let all = m15(40);
        let known = MONDAY + 10 * QUARTER;
        let moved = round(all[13].close - all[9].close, 8);
        assert_eq!(hour_after(known, &all[..13]), None);
        assert_eq!(hour_after(known, &all[..14]), Some(moved));
        // A moment counts from the end of its candle.
        assert_eq!(hour_after(known - 1, &all), Some(moved));
        // The market closed at that time and opened two days later.
        let mut pause = all[..10].to_vec();
        pause.extend(all[10..].iter().map(|k| Candle { time: k.time + 2 * DAY, ..k.clone() }));
        assert_eq!(hour_after(known, &pause), None);
        assert_eq!(hour_after(known + 2 * DAY, &pause), None);
    }

    #[test]
    fn a_setup_ends_at_the_first_of_stop_and_target() {
        let k = |i: i64, high: f64, low: f64| Candle {
            time: MONDAY + i * 5 * MINUTE,
            open: 1.0,
            high,
            low,
            close: 1.0,
            tick_volume: 1,
            closed: true,
        };
        let plan = Planned { time: MONDAY + MINUTE, timeframe: Timeframe::M15, stop: 0.9, target: 1.2, score: 8 };
        let quiet = [k(0, 1.3, 0.8), k(1, 1.1, 0.95)];
        assert_eq!(outcome(&plan, true, &quiet), Some(PlanOutcome::Running), "the first one began before");
        let with = |last: Candle| [quiet[0].clone(), quiet[1].clone(), last];
        assert_eq!(outcome(&plan, true, &with(k(2, 1.2, 0.95))), Some(PlanOutcome::Target));
        assert_eq!(outcome(&plan, true, &with(k(2, 1.2, 0.9))), Some(PlanOutcome::Stop), "both at once");
        let open = Candle { closed: false, ..k(2, 1.2, 0.95) };
        assert_eq!(outcome(&plan, true, &with(open)), Some(PlanOutcome::Running), "not over yet");
        let short = Planned { stop: 1.2, target: 0.9, ..plan };
        assert_eq!(outcome(&short, false, &with(k(2, 1.1, 0.9))), Some(PlanOutcome::Target));
        assert_eq!(outcome(&plan, true, &quiet[1..]), None, "older than the candles");
    }
}
