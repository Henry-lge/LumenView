//! Tick volume: what is usual at this time of day, where it was traded, and
//! the average price weighted by it.

use std::collections::HashMap;

use lumenview_api::Candle;

use crate::clock::DAY;
use crate::reading::Reading;
use crate::types::{Grade, PriceArea, Profile, Spike, round};

const DAYS: usize = 20;
const FEWEST_DAYS: usize = 5;

/// Each candle compared with the average of those that began at the same time
/// on the 20 days before.
pub fn ratios(c: &[Candle]) -> Vec<Option<f64>> {
    let mut before: HashMap<i64, Vec<f64>> = HashMap::new();
    let mut out = Vec::with_capacity(c.len());
    for k in c {
        let seen = before.entry(k.time.rem_euclid(DAY)).or_default();
        let last = &seen[seen.len().saturating_sub(DAYS)..];
        let usual = last.iter().sum::<f64>() / last.len().max(1) as f64;
        out.push((last.len() >= FEWEST_DAYS && usual > 0.0).then_some(k.tick_volume as f64 / usual));
        seen.push(k.tick_volume as f64);
    }
    out
}

pub fn grade(ratio: f64) -> Grade {
    match ratio {
        r if r >= 1.3 => Grade::High,
        r if r <= 0.7 => Grade::Low,
        _ => Grade::Normal,
    }
}

/// The last spike within the last five days of trading.
pub fn spike(c: &[Candle], ratios: &[Option<f64>], least: f64) -> Option<Spike> {
    let from = c.last()?.time - 7 * DAY;
    let found = (0..c.len()).rev().take_while(|&i| c[i].time >= from).find(|&i| ratios[i] >= Some(least))?;
    Some(Spike { price: c[found].close, time: c[found].time, ratio: ratios[found]? })
}

/// Begins anew with each day of the server.
pub fn vwap(c: &[Candle]) -> Vec<f64> {
    let (mut day, mut sum, mut weight) = (i64::MIN, 0.0, 0.0);
    // The first day may lack its begin, then it has no average.
    let cut = c.first().filter(|k| k.time.rem_euclid(DAY) != 0).map(|k| k.time.div_euclid(DAY));
    c.iter()
        .map(|k| {
            let own = k.time.div_euclid(DAY);
            if own != day {
                (day, sum, weight) = (own, 0.0, 0.0);
            }
            let volume = k.tick_volume as f64;
            sum += (k.high + k.low + k.close) / 3.0 * volume;
            weight += volume;
            if weight > 0.0 && Some(own) != cut { sum / weight } else { f64::NAN }
        })
        .collect()
}

/// First and last row of each valley between two peaks.
fn valleys(rows: &[f64], part: f64) -> Vec<(usize, usize)> {
    // Single rows say little, so each counts with its neighbours.
    let near = |i: usize| rows[i.saturating_sub(1)] + 2.0 * rows[i] + rows[(i + 1).min(rows.len() - 1)];
    let smooth: Vec<f64> = (0..rows.len()).map(near).collect();
    let peak = |part: &[f64]| part.iter().copied().fold(0.0, f64::max);
    let mut out: Vec<(usize, usize)> = Vec::new();
    for i in 0..smooth.len() {
        if smooth[i] >= part * peak(&smooth[..i]).min(peak(&smooth[i + 1..])) {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.1 + 1 == i => last.1 = i,
            _ => out.push((i, i)),
        }
    }
    out
}

/// The busiest row, and the first and last of those around it that hold `area` percent of all.
pub(crate) fn value_area(rows: &[f64], area: f64) -> Option<(usize, usize, usize)> {
    let total: f64 = rows.iter().sum();
    if total <= 0.0 {
        return None;
    }
    let poc = (0..rows.len()).fold(0, |best, i| if rows[i] > rows[best] { i } else { best });
    let (mut low, mut top, mut inside) = (poc, poc, rows[poc]);
    while inside < area / 100.0 * total && (low > 0 || top + 1 < rows.len()) {
        let under = if low > 0 { rows[low - 1] } else { -1.0 };
        let over = rows.get(top + 1).copied().unwrap_or(-1.0);
        if over >= under {
            top += 1;
            inside += over;
        } else {
            low -= 1;
            inside += under;
        }
    }
    Some((poc, low, top))
}

/// How high each row is, and how many there are.
fn grid(bottom: f64, high: f64, tick: f64, rows: usize) -> (f64, usize) {
    let step = ((high - bottom) / rows as f64).max(tick);
    (step, (((high - bottom) / step).ceil() as usize).clamp(1, rows))
}

/// Spreads the volume of each candle evenly over its range.
pub fn profile(c: &[Candle], tick: f64, r: &Reading) -> Option<Profile> {
    let (first, last) = (c.first()?, c.last()?);
    let high = c.iter().fold(f64::MIN, |v, k| v.max(k.high));
    let bottom = c.iter().fold(f64::MAX, |v, k| v.min(k.low));
    if high <= bottom {
        return None;
    }
    let (step, count) = grid(bottom, high, tick, r.rows);
    let mut rows = vec![0.0; count];
    for k in c {
        let row = |p: f64| (((p - bottom) / step) as usize).min(rows.len() - 1);
        let (from, to) = (row(k.low), row(k.high));
        let range = k.high - k.low;
        for (r, sum) in rows.iter_mut().enumerate().take(to + 1).skip(from) {
            let floor = bottom + r as f64 * step;
            let part = if range > 0.0 { ((k.high.min(floor + step) - k.low.max(floor)) / range).max(0.0) } else { 1.0 };
            *sum += k.tick_volume as f64 * part;
        }
    }
    finish(rows, r, bottom, high, step, first.time, last.time)
}

/// Each tick counts at its own price. `ticks`: time and price, ascending.
pub(crate) fn tick_profile(ticks: &[(i64, f64)], tick: f64, r: &Reading) -> Option<Profile> {
    let (first, last) = (ticks.first()?, ticks.last()?);
    let high = ticks.iter().fold(f64::MIN, |v, t| v.max(t.1));
    let bottom = ticks.iter().fold(f64::MAX, |v, t| v.min(t.1));
    if high <= bottom {
        return None;
    }
    let (step, _) = grid(bottom, high, tick, r.rows);
    // A little more, as prices on a border are not exact. The highest price has a row of its own.
    let row = |p: f64| ((p - bottom) / step + 1e-6) as usize;
    let mut rows = vec![0.0; row(high) + 1];
    ticks.iter().for_each(|t| rows[row(t.1)] += 1.0);
    finish(rows, r, bottom, high, step, first.0, last.0)
}

fn finish(rows: Vec<f64>, r: &Reading, bottom: f64, high: f64, step: f64, from: i64, to: i64) -> Option<Profile> {
    let (poc, low, top) = value_area(&rows, r.area)?;
    let most = rows[poc];
    let at = |r: f64| bottom + r * step;
    Some(Profile {
        from,
        to,
        poc: at(poc as f64 + 0.5),
        vah: at(top as f64 + 1.0).min(high),
        val: at(low as f64),
        bottom,
        step,
        low: valleys(&rows, r.valley / 100.0)
            .into_iter()
            .map(|(a, b)| PriceArea { top: at(b as f64 + 1.0), bottom: at(a as f64) })
            .collect(),
        rows: rows.into_iter().map(|r| round(r / most, 3)).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::valleys;

    #[test]
    fn valleys_are_as_deep_as_the_user_says() {
        let rows = [10.0, 10.0, 10.0, 5.0, 5.0, 5.0, 10.0, 10.0, 10.0];
        assert!(valleys(&rows, 0.4).is_empty());
        assert_eq!(valleys(&rows, 0.6), [(4, 4)]);
    }
}
