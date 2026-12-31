//! What usually happens at which time.

use lumenview_api::{Candle, Timeframe};

use super::math::{deviation, mean, quantile, sorted};
use super::{Basis, Caveat};
use crate::build::Units;
use crate::clock::{DAY, HOUR, weekday};
use crate::hours::Hours;
use crate::levels::sessions;
use crate::series::closed;
use crate::types::{LevelKind, SessionKind, round, types};

const FEWEST: usize = 20;
const BINS: usize = 12;

types! {
    #[derive(Copy)]
    struct Spread5 {
        pub low: f64,
        pub quarter: f64,
        pub median: f64,
        pub three_quarters: f64,
        pub high: f64,
    }

    struct Bin {
        pub from: f64,
        pub to: f64,
        pub days: usize,
    }

    struct WeekdayRange {
        /// 0 is Sunday.
        pub weekday: u8,
        pub days: usize,
        pub median: f64,
    }

    /// From the high to the low of a day, in pips. The quantiles are 10, 25, 50, 75 and 90 percent.
    struct DayRanges {
        pub basis: Basis,
        pub range: Spread5,
        /// The last bin also holds everything larger.
        pub histogram: Vec<Bin>,
        pub weekdays: Vec<WeekdayRange>,
    }

    struct Slot {
        /// The hour on the broker's clock, or the weekday with 0 for Sunday.
        pub at: u8,
        pub reached: usize,
        pub swept: usize,
    }

    /// How often a high or low was passed within a day after it was complete.
    struct SweepOdds {
        pub kind: LevelKind,
        pub high: bool,
        /// How many of these levels there were.
        pub cases: usize,
        pub reached: usize,
        /// Closed back within three M15 candles. The rest of `reached` went on.
        pub swept: usize,
        /// `reached` of `cases` and `swept` of `reached`, in percent.
        pub reach_odds: Option<f64>,
        pub sweep_odds: Option<f64>,
        /// When the price first went beyond.
        pub hours: Vec<Slot>,
        pub weekdays: Vec<Slot>,
    }

    /// Of the days with this weekday, on how many the high or the low of the
    /// Asian session was swept, by the hour in which the price went beyond.
    struct AsiaSweeps {
        /// 1 is Monday.
        pub weekday: u8,
        pub days: usize,
        /// For the hours 0 to 23 on the broker's clock, in percent of `days`.
        /// High and low count apart, so a day can be in two hours.
        pub hours: Vec<f64>,
    }

    struct SessionStatistics {
        pub days: Option<DayRanges>,
        pub sweeps: Vec<SweepOdds>,
        /// Monday to Friday. Empty while the broker's clock is unknown.
        pub asia_sweeps: Vec<AsiaSweeps>,
        pub basis: Basis,
    }

    #[derive(Copy, Eq, Hash)]
    enum Season { Hour, Weekday, Month }

    struct SeasonSlot {
        /// Hour on the broker's clock, weekday with 0 for Sunday, or month from 1.
        pub at: u8,
        pub count: usize,
        /// Of the change from open to close, in percent of the price.
        pub mean: f64,
        /// How many of them rose, in percent.
        pub up: f64,
        /// The mean from high to low, in pips.
        pub range: f64,
        pub ticks: f64,
        /// The mean in standard errors. Below 2 it may well be chance, and with
        /// many slots one of them often passes 2 by chance alone.
        pub t: Option<f64>,
    }

    struct Seasonality {
        pub basis: Basis,
        pub season: Season,
        pub slots: Vec<SeasonSlot>,
    }
}

/// `all`: D1 candles.
pub fn day_ranges(all: &[Candle], units: Units) -> Option<DayRanges> {
    // Some brokers have a short candle for Sunday, which is no day of trading.
    let c: Vec<Candle> = closed(all).iter().filter(|k| !matches!(weekday(k.time), 0 | 6)).cloned().collect();
    let range = |k: &Candle| units.pips(k.high - k.low);
    let v = sorted(c.iter().map(range).collect());
    if v.len() < 5 {
        return None;
    }
    let at = |q| round(quantile(&v, q).unwrap_or_default(), 1);
    // Single wild days must not squeeze all others into one bin.
    let top = quantile(&v, 0.98)?.max(units.pips(10f64.powi(-(units.digits as i32)))).max(1e-9);
    let width = top / BINS as f64;
    let mut days = [0; BINS];
    v.iter().for_each(|r| days[((r / width) as usize).min(BINS - 1)] += 1);
    let weekdays = (1..=5u8).filter_map(|d| {
        let own = sorted(c.iter().filter(|k| weekday(k.time) == i64::from(d)).map(range).collect());
        Some(WeekdayRange { weekday: d, days: own.len(), median: round(quantile(&own, 0.5)?, 1) })
    });
    Some(DayRanges {
        range: Spread5 { low: at(0.1), quarter: at(0.25), median: at(0.5), three_quarters: at(0.75), high: at(0.9) },
        histogram: days
            .into_iter()
            .enumerate()
            .map(|(i, days)| Bin { from: round(i as f64 * width, 1), to: round((i + 1) as f64 * width, 1), days })
            .collect(),
        weekdays: weekdays.collect(),
        basis: Basis::candles(Timeframe::D1, &c, &[]).few(c.len() < FEWEST),
    })
}

struct Named {
    kind: LevelKind,
    high: f64,
    low: f64,
    /// Since when the level is complete.
    since: i64,
}

/// The first candle beyond a level within a day, and whether it came back.
fn passed(c: &[Candle], l: &Named, high: bool, within: usize) -> Option<(i64, bool)> {
    let from = c.partition_point(|k| k.time < l.since);
    // A level of a Friday is still there on Monday.
    let end = if weekday(l.since) >= 5 || weekday(l.since) == 0 { 3 * DAY } else { DAY };
    let to = c.partition_point(|k| k.time < l.since + end);
    let beyond = |v: f64| if high { v > l.high } else { v < l.low };
    let i = (from..to).find(|&i| beyond(if high { c[i].high } else { c[i].low }))?;
    let back = c[i..c.len().min(i + within)].iter().any(|k| !beyond(k.close));
    Some((c[i].time, back))
}

fn asia_sweeps(c: &[Candle], levels: &[Named], within: usize) -> Vec<AsiaSweeps> {
    let row = |day: u8| {
        let own = levels.iter().filter(|l| l.kind == LevelKind::Asia && weekday(l.since) == i64::from(day));
        let mut hours = [0; 24];
        for l in own.clone() {
            let hit = |high| {
                let (at, back) = passed(c, l, high, within)?;
                // The next day has an Asian session of its own.
                let same = at.div_euclid(DAY) == l.since.div_euclid(DAY);
                (back && same).then_some((at.rem_euclid(DAY) / HOUR) as usize)
            };
            let (a, b) = (hit(true), hit(false));
            a.into_iter().chain(b.filter(|_| a != b)).for_each(|h| hours[h] += 1);
        }
        let days = own.count();
        let part = |n: usize| round(100.0 * n as f64 / days as f64, 0);
        (days > 0).then(|| AsiaSweeps { weekday: day, days, hours: hours.map(part).to_vec() })
    };
    (1..=5).filter_map(row).collect()
}

/// `all`: M15 candles. `within`: how many a sweep has to close back. Without `offset` there are no sessions, only days.
pub fn sweeps(
    all: &[Candle],
    offset: Option<i64>,
    within: usize,
    hours: &Hours,
) -> (Basis, Vec<SweepOdds>, Vec<AsiaSweeps>) {
    let c = closed(all);
    let mut levels = Vec::new();
    let mut rest = c;
    let mut first = true;
    while let Some(k) = rest.first() {
        let day = k.time.div_euclid(DAY);
        let n = rest.partition_point(|k| k.time.div_euclid(DAY) == day);
        let (own, next) = rest.split_at(n);
        rest = next;
        // The first day may be cut off, the last one still runs, and a few candles on a Sunday are no day.
        if !std::mem::take(&mut first) && !next.is_empty() && own.len() >= 24 {
            levels.push(Named {
                kind: LevelKind::PreviousDay,
                high: own.iter().fold(f64::MIN, |v, k| v.max(k.high)),
                low: own.iter().fold(f64::MAX, |v, k| v.min(k.low)),
                since: next[0].time,
            });
        }
    }
    if let (Some(offset), Some(a), Some(b)) = (offset, c.first(), c.last()) {
        for s in sessions(c, offset, (b.time - a.time) / DAY + 1, hours).into_iter().filter(|s| s.complete) {
            let kind = match s.kind {
                SessionKind::Asia => LevelKind::Asia,
                SessionKind::London => LevelKind::London,
                SessionKind::NewYork | SessionKind::Overlap => LevelKind::NewYork,
            };
            levels.push(Named { kind, high: s.high, low: s.low, since: s.to });
        }
    }
    // Those whose day is not over yet would count as not reached.
    let end = c.last().map_or(0, |k| k.time);
    levels.retain(|l| l.since + DAY <= end);
    let mut out = Vec::new();
    for kind in [LevelKind::PreviousDay, LevelKind::Asia, LevelKind::London, LevelKind::NewYork] {
        for high in [true, false] {
            let own: Vec<_> = levels.iter().filter(|l| l.kind == kind).collect();
            if own.is_empty() {
                continue;
            }
            let hits: Vec<_> = own.iter().filter_map(|l| passed(c, l, high, within)).collect();
            let swept = hits.iter().filter(|h| h.1).count();
            let slots = |n: u8, of: &dyn Fn(i64) -> i64| -> Vec<Slot> {
                let slot = |at: u8| {
                    let own = hits.iter().filter(|h| of(h.0) == i64::from(at));
                    Slot { at, reached: own.clone().count(), swept: own.filter(|h| h.1).count() }
                };
                (0..n).map(slot).filter(|s| s.reached > 0).collect()
            };
            let part = |a: usize, b: usize| (b > 0).then(|| round(100.0 * a as f64 / b as f64, 0));
            out.push(SweepOdds {
                kind,
                high,
                cases: own.len(),
                reached: hits.len(),
                swept,
                reach_odds: part(hits.len(), own.len()),
                sweep_odds: part(swept, hits.len()),
                hours: slots(24, &|t| t.rem_euclid(DAY) / HOUR),
                weekdays: slots(7, &weekday),
            });
        }
    }
    let few = out.iter().any(|o| o.cases < FEWEST);
    (Basis::candles(Timeframe::M15, c, &[Caveat::ClockShift]).few(few), out, asia_sweeps(c, &levels, within))
}

/// `all`: H1 candles for hours, D1 for weekdays, MN1 for months.
pub fn seasonality(all: &[Candle], season: Season, units: Units) -> Option<Seasonality> {
    let c = closed(all);
    let (tf, range) = match season {
        Season::Hour => (Timeframe::H1, 0..24),
        Season::Weekday => (Timeframe::D1, 0..7),
        Season::Month => (Timeframe::MN1, 1..13),
    };
    let slot = |t: i64| match season {
        Season::Hour => t.rem_euclid(DAY) / HOUR,
        Season::Weekday => weekday(t),
        // In the middle of the month, in case it begins a little early.
        Season::Month => crate::clock::month(t + 14 * DAY),
    };
    let slots: Vec<_> = range
        .filter_map(|at| {
            let own: Vec<&Candle> = c.iter().filter(|k| slot(k.time) == at && k.open > 0.0).collect();
            let moves: Vec<f64> = own.iter().map(|k| 100.0 * (k.close / k.open - 1.0)).collect();
            let n = moves.len();
            if n < 3 {
                return None;
            }
            let average = |f: &dyn Fn(&Candle) -> f64| own.iter().map(|k| f(k)).sum::<f64>() / n as f64;
            let error = deviation(&moves) / (n as f64).sqrt();
            let m = mean(&moves);
            Some(SeasonSlot {
                at: at as u8,
                count: n,
                mean: round(m, 4),
                up: round(100.0 * moves.iter().filter(|v| **v > 0.0).count() as f64 / n as f64, 0),
                range: units.pips(average(&|k| k.high - k.low)),
                ticks: round(average(&|k| k.tick_volume as f64), 0),
                t: (error > 0.0).then(|| round(m / error, 1)),
            })
        })
        .collect();
    let few = slots.iter().any(|s| s.count < FEWEST);
    let mut caveats = vec![Caveat::Estimate];
    if season == Season::Hour {
        caveats.push(Caveat::ClockShift);
    }
    (!slots.is_empty()).then(|| Seasonality { basis: Basis::candles(tf, c, &caveats).few(few), season, slots })
}
