//! Finds what is missing in candles and ticks.

use std::collections::{HashMap, HashSet};

use lumenview_api::{Candle, Missed, Tick, Timeframe};
use serde::Serialize;

use crate::block::Span;
use crate::clock::{DAY, MINUTE};

const WEEK: i64 = 7 * DAY;
/// Fewer weeks tell nothing about what is usual.
const WEEKS: usize = 3;
/// Of the weeks have a candle at this time.
const USUAL: f64 = 0.75;

pub(crate) fn length(tf: Timeframe) -> i64 {
    MINUTE
        * match tf {
            Timeframe::M1 => 1,
            Timeframe::M5 => 5,
            Timeframe::M15 => 15,
            Timeframe::M30 => 30,
            Timeframe::H1 => 60,
            Timeframe::H4 => 240,
            Timeframe::D1 => 1440,
            Timeframe::W1 => 10_080,
            Timeframe::MN1 => 43_200,
        }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GapKind {
    /// Never asked for, or lost. The broker may still have it.
    NotStored,
    /// The broker has no candles there, although it has some at this time in
    /// most weeks.
    Unusual,
    /// A whole day or more without one: most likely a holiday.
    Holiday,
    /// Between two ticks.
    NotRecorded(Missed),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    /// On the broker's clock.
    pub from: i64,
    pub to: i64,
    pub kind: GapKind,
}

impl Gap {
    /// Between two ticks.
    pub(crate) fn between(from: i64, to: i64, why: Missed) -> Self {
        Self { from, to: to.max(from), kind: GapKind::NotRecorded(why) }
    }
}

/// Where a market that is usually open had no candle. `known`: the times in
/// which `all` is complete. Weekends and daily breaks repeat every week, so
/// they are no gaps. Empty with less than three weeks of candles, and for
/// weeks and months.
pub fn unusual(all: &[Candle], tf: Timeframe, known: &[Span]) -> Vec<Gap> {
    let long = length(tf);
    if long >= WEEK {
        return vec![];
    }
    let there: HashSet<i64> = all.iter().map(|k| k.time.div_euclid(long)).collect();
    // How many weeks were looked at, and in how many of them there was a candle.
    let mut slots: HashMap<i64, (usize, usize)> = HashMap::new();
    let within = || {
        known.iter().flat_map(|k| {
            // Before the first candle of all the symbol may not have existed.
            let from = k.0.max(all.first().map_or(i64::MAX, |f| f.time));
            (from.div_euclid(long) + i64::from(from.rem_euclid(long) > 0))..k.1.div_euclid(long)
        })
    };
    for n in within() {
        let slot = slots.entry((n * long).rem_euclid(WEEK)).or_default();
        slot.0 += 1;
        slot.1 += usize::from(there.contains(&n));
    }
    let usual = |n: i64| {
        slots
            .get(&(n * long).rem_euclid(WEEK))
            .is_some_and(|&(weeks, with)| weeks >= WEEKS && with as f64 >= USUAL * weeks as f64)
    };
    let mut out: Vec<Gap> = Vec::new();
    // The end of the last gap may go on over a break or weekend.
    let mut open = false;
    let mut count = 0;
    // A single quiet minute is nothing.
    let least = if tf == Timeframe::M1 { 5 } else { 1 };
    for n in within() {
        if there.contains(&n) {
            open = false;
        } else if usual(n) {
            let (from, to) = (n * long, (n + 1) * long);
            // Not over a time that nobody knows.
            let joins = open && out.last().is_some_and(|g| known.iter().any(|k| k.0 <= g.from && to <= k.1));
            if joins {
                let last = out.last_mut().expect("open");
                last.to = to;
                count += 1;
            } else {
                if count < least {
                    out.pop();
                }
                out.push(Gap { from, to, kind: GapKind::Unusual });
                (open, count) = (true, 1);
            }
        }
    }
    if count < least {
        out.pop();
    }
    for g in &mut out {
        if g.to - g.from >= 20 * 60 * MINUTE {
            g.kind = GapKind::Holiday;
        }
    }
    out
}

/// The times without a recording between ticks.
pub fn unrecorded(all: &[Tick]) -> Vec<Gap> {
    all.windows(2).filter_map(|w| Some(Gap::between(w[0].time, w[1].time, w[1].gap?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candle(time: i64) -> Candle {
        Candle { time, open: 1.0, high: 1.0, low: 1.0, close: 1.0, tick_volume: 1, closed: true }
    }

    /// Monday to Friday without the hour before midnight, from a Monday on.
    fn weeks(n: i64, tf: Timeframe) -> (i64, Vec<Candle>) {
        const MONDAY: i64 = 1_798_416_000_000 - 7 * WEEK; // 2026-12-28
        let open = |t: i64| (t - MONDAY).rem_euclid(WEEK) < 5 * DAY && t.rem_euclid(DAY) < DAY - 60 * MINUTE;
        let all = (0..n * WEEK / length(tf)).map(|i| MONDAY + i * length(tf)).filter(|t| open(*t));
        (MONDAY, all.map(candle).collect())
    }

    #[test]
    fn breaks_that_repeat_are_no_gaps() {
        for tf in [Timeframe::M1, Timeframe::M15, Timeframe::H1, Timeframe::D1] {
            let (from, all) = weeks(5, tf);
            assert_eq!(unusual(&all, tf, &[(from, from + 5 * WEEK)]), [], "{tf:?}");
        }
    }

    #[test]
    fn finds_outages_and_holidays() {
        let hour = 60 * MINUTE;
        let (start, mut all) = weeks(5, Timeframe::M15);
        let known = [(start, start + 5 * WEEK)];
        let outage = (start + 2 * WEEK + 10 * hour, start + 2 * WEEK + 12 * hour);
        // Friday off.
        let off = (start + 3 * WEEK + 4 * DAY, start + 3 * WEEK + 5 * DAY);
        all.retain(|k| ![outage, off].iter().any(|s| (s.0..s.1).contains(&k.time)));
        let gap = |(from, to), kind| Gap { from, to, kind };
        let expected = [gap(outage, GapKind::Unusual), gap((off.0, off.1 - hour), GapKind::Holiday)];
        assert_eq!(unusual(&all, Timeframe::M15, &known), expected);
        // What was never asked for is not the broker's fault.
        let known = [(start, outage.0), (outage.1, off.0), (off.1, start + 5 * WEEK)];
        assert_eq!(unusual(&all, Timeframe::M15, &known), []);
        // Too little to compare with.
        assert_eq!(unusual(&all, Timeframe::M15, &[(start + 2 * WEEK, start + 4 * WEEK)]), []);
        assert_eq!(unusual(&[], Timeframe::M15, &known), []);
    }

    #[test]
    fn quiet_minutes_are_no_gaps() {
        let (start, mut all) = weeks(4, Timeframe::M1);
        let at = |m: i64| start + 2 * WEEK + 600 * MINUTE + m * MINUTE;
        all.retain(|k| ![at(0), at(2), at(3)].contains(&k.time) && !(at(100)..at(105)).contains(&k.time));
        let found = unusual(&all, Timeframe::M1, &[(start, start + 4 * WEEK)]);
        assert_eq!(found, [Gap { from: at(100), to: at(105), kind: GapKind::Unusual }]);
    }
}
