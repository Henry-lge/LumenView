//! How much the price moves: measured, usual, and to be expected.

use lumenview_api::{Candle, Timeframe};

use super::math::{deviation, quantile, returns, sorted};
use super::{Basis, Caveat};
use crate::build::Units;
use crate::clock::{DAY, HOUR, MINUTE, weekday};
use crate::hours::Hours;
use crate::levels::length;
use crate::series::closed;
use crate::types::{round, types};

const HORIZONS: [usize; 6] = [5, 10, 20, 40, 60, 120];
const RANGE_DAYS: usize = 20;
const FEWEST_DAYS: usize = 10;

types! {
    /// Of the prices within the window, as one standard deviation over all of it.
    struct Realized {
        pub minutes: u32,
        /// Candles that were there. Fewer than `minutes` if the market was closed.
        pub candles: usize,
        /// In percent of the price. From highs and lows.
        pub parkinson: f64,
        /// From all four prices of each candle.
        pub garman_klass: f64,
        /// Only from closes, the least precise.
        pub close_to_close: f64,
        /// `garman_klass` in pips, or in points if `unit` of the analysis says so.
        pub pips: f64,
        /// `garman_klass` against the median of windows of the same length, as far as candles go back.
        pub ratio: Option<f64>,
    }

    struct RealizedVolatility {
        pub basis: Basis,
        pub windows: Vec<Realized>,
    }

    /// How volatile periods of this length were. Per year, in percent. `low` and
    /// `high` leave out the calmest and the wildest tenth.
    struct Cone {
        pub days: usize,
        pub min: f64,
        pub low: f64,
        pub median: f64,
        pub high: f64,
        pub max: f64,
        pub now: f64,
        /// The part of the past that was calmer than now, in percent.
        pub rank: f64,
    }

    /// Per year, in percent, like the cones. From the highs and lows of whole
    /// days, which leaves out the jumps between two days.
    struct FromRanges {
        pub days: usize,
        pub parkinson: f64,
        pub garman_klass: f64,
    }

    struct Cones {
        pub basis: Basis,
        pub cones: Vec<Cone>,
        pub ranges: Option<FromRanges>,
    }

    /// How far prices went from this time of day until `until` on the days before.
    struct ExpectedMove {
        pub basis: Basis,
        /// End of the session, or of the day if none is open, on the broker's clock.
        pub until: i64,
        pub days: usize,
        pub price: f64,
        /// Distance between now and the end that half, 68 and 90 percent of the days stayed within, in pips.
        pub half: f64,
        pub usual: f64,
        pub wide: f64,
        /// The highest and lowest price on the way that 68 percent of the days stayed within.
        pub high: f64,
        pub low: f64,
    }
}

fn garman_klass(k: &Candle) -> f64 {
    let (range, body) = ((k.high / k.low).ln(), (k.close / k.open).ln());
    // Can only fall below zero by rounding.
    (0.5 * range * range - (2.0 * 2f64.ln() - 1.0) * body * body).max(0.0)
}

fn sane(k: &&Candle) -> bool {
    k.low > 0.0 && k.open > 0.0 && k.close > 0.0
}

/// `all`: M1 candles.
pub fn realized(all: &[Candle], units: Units) -> Option<RealizedVolatility> {
    let c = closed(all);
    let last = c.last()?;
    let end = last.time + MINUTE;
    let sum = |from: i64, to: i64| {
        let part = &c[c.partition_point(|k| k.time < from)..c.partition_point(|k| k.time < to)];
        (part, part.iter().filter(sane).map(garman_klass).sum::<f64>().sqrt())
    };
    let windows = [60, 240, 1440].into_iter().filter_map(|minutes| {
        let long = i64::from(minutes) * MINUTE;
        // Otherwise the window would pretend to be longer than it is.
        if c[0].time > end - long {
            return None;
        }
        let (part, gk) = sum(end - long, end);
        let range = part.iter().filter(sane).map(|k| (k.high / k.low).ln().powi(2)).sum::<f64>();
        let steps = returns(part).iter().map(|r| r * r).sum::<f64>();
        let mut before = Vec::new();
        let mut to = end - long;
        while to - long >= c[0].time {
            let (part, v) = sum(to - long, to);
            // Not the weekend.
            if part.len() as i64 * MINUTE > long / 2 {
                before.push(v);
            }
            to -= long;
        }
        let usual = quantile(&sorted(before.clone()), 0.5).filter(|u| *u > 0.0 && before.len() >= 3);
        let percent = |v: f64| round(100.0 * v, 4);
        Some(Realized {
            minutes,
            candles: part.len(),
            parkinson: percent((range / (4.0 * 2f64.ln())).sqrt()),
            garman_klass: percent(gk),
            close_to_close: percent(steps.sqrt()),
            pips: units.pips(gk * last.close),
            ratio: usual.map(|u| round(gk / u, 2)),
        })
    });
    let windows: Vec<_> = windows.collect();
    (!windows.is_empty())
        .then(|| RealizedVolatility { basis: Basis::candles(Timeframe::M1, c, &[Caveat::Estimate]), windows })
}

/// `all`: D1 candles.
pub fn cones(all: &[Candle]) -> Option<Cones> {
    let c = closed(all);
    let r = returns(c);
    let year = 252f64.sqrt() * 100.0;
    let cones: Vec<_> = HORIZONS
        .into_iter()
        .filter(|&days| r.len() >= days * 3)
        .map(|days| {
            let each: Vec<f64> = r.windows(days).map(|w| deviation(w) * year).collect();
            let now = each[each.len() - 1];
            let calmer = each.iter().filter(|v| **v < now).count();
            let rank = round(100.0 * calmer as f64 / each.len() as f64, 0);
            let all = sorted(each);
            let at = |q| round(quantile(&all, q).unwrap_or_default(), 2);
            let (min, low, median, high, max) = (at(0.0), at(0.1), at(0.5), at(0.9), at(1.0));
            Cone { days, min, low, median, high, max, now: round(now, 2), rank }
        })
        .collect();
    // Some brokers have a short candle for Sunday, which is no day of trading.
    let days: Vec<&Candle> = c.iter().filter(sane).filter(|k| !matches!(weekday(k.time), 0 | 6)).collect();
    let ranges = days.len().checked_sub(RANGE_DAYS).map(|from| {
        let usual = |of: &dyn Fn(&Candle) -> f64| {
            round((days[from..].iter().map(|k| of(k)).sum::<f64>() / RANGE_DAYS as f64).sqrt() * year, 2)
        };
        FromRanges {
            days: RANGE_DAYS,
            parkinson: usual(&|k| (k.high / k.low).ln().powi(2) / (4.0 * 2f64.ln())),
            garman_klass: usual(&garman_klass),
        }
    });
    let basis = Basis::candles(Timeframe::D1, c, &[Caveat::Estimate]);
    (!cones.is_empty()).then_some(Cones { basis, cones, ranges })
}

/// `all`: M15 candles. `now` and `until` are on the broker's clock.
pub fn expected(all: &[Candle], price: f64, now: i64, until: i64, units: Units) -> Option<ExpectedMove> {
    let c = closed(all);
    let step = length(Timeframe::M15);
    let start = now.div_euclid(step) * step;
    if until <= now || until - start > DAY || price <= 0.0 {
        return None;
    }
    let (mut moves, mut ups, mut downs) = (vec![], vec![], vec![]);
    let mut back = DAY;
    while c.first().is_some_and(|k| k.time <= start - back) {
        let part = &c[c.partition_point(|k| k.time < start - back)..c.partition_point(|k| k.time < until - back)];
        back += DAY;
        // Weekends, holidays and days that end early.
        if (part.len() as i64) < (until - start) / step * 3 / 4 || part.is_empty() || part[0].open <= 0.0 {
            continue;
        }
        let from = part[0].open;
        // In parts of the price, as that was another one then.
        moves.push((part[part.len() - 1].close / from - 1.0).abs());
        ups.push((part.iter().fold(f64::MIN, |v, k| v.max(k.high)) / from - 1.0).max(0.0));
        downs.push((1.0 - part.iter().fold(f64::MAX, |v, k| v.min(k.low)) / from).max(0.0));
    }
    let days = moves.len();
    if days < 5 {
        return None;
    }
    let (moves, ups, downs) = (sorted(moves), sorted(ups), sorted(downs));
    let pips = |q| units.pips(quantile(&moves, q).unwrap_or_default() * price);
    let caveats = [Caveat::Estimate, Caveat::ClockShift];
    Some(ExpectedMove {
        basis: Basis::candles(Timeframe::M15, c, &caveats).few(days < FEWEST_DAYS),
        until,
        days,
        price,
        half: pips(0.5),
        usual: pips(0.68),
        wide: pips(0.9),
        high: round(price * (1.0 + quantile(&ups, 0.68)?), units.digits),
        low: round(price * (1.0 - quantile(&downs, 0.68)?), units.digits),
    })
}

/// The end of the session that is open now, otherwise of the broker's day.
pub fn session_end(utc: i64, offset: Option<i64>, hours: &Hours) -> i64 {
    let day_end = |t: i64| (t.div_euclid(DAY) + 1) * DAY;
    let Some(offset) = offset else { return day_end(utc) };
    let server = utc + offset;
    crate::clock::sessions_of_day(utc, offset, hours)
        .into_iter()
        .filter(|s| s.from <= server && server < s.to)
        .map(|s| s.to)
        .min()
        .filter(|to| to - server >= HOUR / 2)
        .unwrap_or_else(|| day_end(server))
}
