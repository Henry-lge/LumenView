//! Market Profile: how long the price stayed where.

use lumenview_api::{Candle, Timeframe};

use super::Basis;
use crate::clock::{DAY, MINUTE};
use crate::series::closed;
use crate::types::{PriceArea, round, types};
use crate::volume::value_area;

const ROWS: f64 = 40.0;
const HALF_HOUR: i64 = 30 * MINUTE;

types! {
    struct TpoDay {
        /// Begin and end of what was looked at, on the broker's clock.
        pub from: i64,
        pub to: i64,
        /// Still running, so it changes.
        pub complete: bool,
        /// The lower edge of the first row, and the height of each.
        pub bottom: f64,
        pub step: f64,
        /// From the bottom up: the half hours in which the price was there, 0 for the first one of the day (A).
        pub rows: Vec<Vec<u8>>,
        pub poc: f64,
        /// 70 percent of all half hours lie between them.
        pub vah: f64,
        pub val: f64,
        /// High and low of the first hour.
        pub balance_high: f64,
        pub balance_low: f64,
        /// Passed within a single half hour, with more time spent above and below.
        pub single_prints: Vec<PriceArea>,
        /// The same at the very top and bottom: the price was turned away quickly.
        pub buying_tail: Option<PriceArea>,
        pub selling_tail: Option<PriceArea>,
    }

    struct MarketProfile {
        pub basis: Basis,
        /// The newest last.
        pub days: Vec<TpoDay>,
    }
}

/// A round step, so that rows of different days can be compared.
fn step(range: f64, tick: f64) -> f64 {
    let raw = (range / ROWS).max(tick);
    let power = 10f64.powf(raw.log10().floor());
    let nice = [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * power).find(|v| *v >= raw * 0.999);
    let nice = nice.unwrap_or(raw);
    (nice / tick).round().max(1.0) * tick
}

fn day(c: &[Candle], begin: i64, end: i64, tick: f64, complete: bool, digits: u32, area: f64) -> Option<TpoDay> {
    let high = c.iter().fold(f64::MIN, |v, k| v.max(k.high));
    let low = c.iter().fold(f64::MAX, |v, k| v.min(k.low));
    if c.is_empty() || high <= low {
        return None;
    }
    let step = step(high - low, tick);
    let first = (low / step + 1e-6).floor();
    let row = |p: f64| ((p / step + 1e-6).floor() - first).max(0.0) as usize;
    let mut rows: Vec<Vec<u8>> = vec![Vec::new(); row(high) + 1];
    for k in c {
        let bracket = ((k.time - begin) / HALF_HOUR) as u8;
        rows[row(k.low)..=row(k.high)].iter_mut().filter(|r| r.last() != Some(&bracket)).for_each(|r| r.push(bracket));
    }
    let counts: Vec<f64> = rows.iter().map(|r| r.len() as f64).collect();
    let (poc, bottom, top) = value_area(&counts, area)?;
    let at = |r: f64| round((first + r) * step, digits + 1);
    let part = |a: usize, b: usize| PriceArea { top: at(b as f64 + 1.0), bottom: at(a as f64) };
    // Runs of rows with a single half hour. One row alone says nothing.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for i in (0..rows.len()).filter(|&i| rows[i].len() == 1) {
        match runs.last_mut() {
            Some(last) if last.1 + 1 == i => last.1 = i,
            _ => runs.push((i, i)),
        }
    }
    runs.retain(|r| r.1 > r.0);
    let last = rows.len() - 1;
    let tail = |r: &&(usize, usize)| r.1 - r.0 < last;
    let opening: Vec<&Candle> = c.iter().filter(|k| k.time < begin + 2 * HALF_HOUR).collect();
    let opening = if opening.is_empty() { vec![&c[0]] } else { opening };
    Some(TpoDay {
        from: begin,
        to: end,
        complete,
        bottom: at(0.0),
        step,
        poc: at(poc as f64 + 0.5),
        vah: at(top as f64 + 1.0),
        val: at(bottom as f64),
        balance_high: opening.iter().fold(f64::MIN, |v, k| v.max(k.high)),
        balance_low: opening.iter().fold(f64::MAX, |v, k| v.min(k.low)),
        single_prints: runs.iter().filter(|r| r.0 > 0 && r.1 < last).map(|r| part(r.0, r.1)).collect(),
        buying_tail: runs.first().filter(|r| r.0 == 0).filter(tail).map(|r| part(r.0, r.1)),
        selling_tail: runs.last().filter(|r| r.1 == last).filter(tail).map(|r| part(r.0, r.1)),
        rows,
    })
}

/// `all`: M30 candles, the running one counts as well. Days are those of the
/// broker, or the part of them between two times of day in milliseconds.
/// `area`: how many percent of the half hours the value area holds.
pub fn market_profile(
    all: &[Candle],
    days: usize,
    within: Option<(i64, i64)>,
    now: i64,
    digits: u32,
    area: f64,
) -> Option<MarketProfile> {
    let tick = 10f64.powi(-(digits as i32));
    let (from, to) = within.unwrap_or((0, DAY));
    let mut out = Vec::new();
    let mut date = all.last()?.time.div_euclid(DAY);
    let oldest = all[0].time;
    while out.len() < days.clamp(1, 30) && date * DAY + from >= oldest {
        let (begin, end) = (date * DAY + from, date * DAY + to);
        let part = &all[all.partition_point(|k| k.time < begin)..all.partition_point(|k| k.time < end)];
        out.extend(day(part, begin, end, tick, now >= end, digits, area));
        date -= 1;
    }
    out.reverse();
    // The oldest candle is seldom the begin of a day, then that day was left out above.
    let first = out.first()?.from;
    let used = &all[all.partition_point(|k| k.time < first)..];
    let count = closed(used).len();
    Some(MarketProfile { basis: Basis { count, ..Basis::candles(Timeframe::M30, used, &[]) }, days: out })
}
