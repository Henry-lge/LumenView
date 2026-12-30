//! Several symbols at once.

use std::collections::HashMap;

use lumenview_api::{Candle, Timeframe};

use super::math::{correlation, mean, returns};
use super::{Basis, Caveat};
use crate::reading::Reading;
use crate::series::closed;
use crate::structure::find;
use crate::types::{Direction, round, types};

const POINTS: usize = 100;
/// Candles around a swing in which the other symbol may turn as well.
const NEAR: i64 = 3;
/// The dollar has none of its own. `true`: the dollar comes first in the pair.
pub(crate) const DOLLAR_PAIRS: [(&str, &str, bool); 7] = [
    ("EUR", "EURUSD", false),
    ("GBP", "GBPUSD", false),
    ("AUD", "AUDUSD", false),
    ("NZD", "NZDUSD", false),
    ("JPY", "USDJPY", true),
    ("CHF", "USDCHF", true),
    ("CAD", "USDCAD", true),
];

types! {
    struct Correlations {
        pub basis: Basis,
        /// Those with enough candles, in the order of the question.
        pub symbols: Vec<String>,
        /// Asked for, but without enough candles at the same times.
        pub missing: Vec<String>,
        /// Returns that each value is made of.
        pub window: usize,
        /// Rows and columns like `symbols`, from -1 to 1.
        pub now: Vec<Vec<Option<f64>>>,
        /// The same for the window before.
        pub before: Vec<Vec<Option<f64>>>,
        /// How the first symbol went along with each of the others, oldest first.
        pub rolling: Vec<Rolling>,
    }

    struct Rolling {
        pub symbol: String,
        pub points: Vec<Point>,
    }

    #[derive(Copy)]
    struct Point {
        pub time: i64,
        pub value: Option<f64>,
    }

    struct Strength {
        pub currency: String,
        /// Against the average of all, in percent.
        pub change: f64,
        /// How that came about, oldest first, the times are in `times`.
        pub path: Vec<f64>,
    }

    struct Strengths {
        pub basis: Basis,
        /// The strongest first.
        pub currencies: Vec<Strength>,
        pub times: Vec<i64>,
        /// Currencies whose pair with the dollar the broker does not have.
        pub missing: Vec<String>,
    }

    struct Lag {
        /// In candles. Above 0: `a` moved first.
        pub lag: i32,
        pub correlation: f64,
    }

    #[derive(Copy, Eq, Hash)]
    enum Leader { A, B, None }

    struct LeadLag {
        pub basis: Basis,
        pub a: String,
        pub b: String,
        pub lags: Vec<Lag>,
        /// What pure chance rarely exceeds.
        pub noise: f64,
        /// `None`: they move together or not at all, no one goes ahead.
        pub leader: Leader,
        /// By how many candles.
        pub by: u32,
    }

    /// One symbol goes beyond its last swing and the other does not.
    struct SmtDivergence {
        /// Up: at lows, speaks for rising prices of `a`.
        pub direction: Direction,
        /// The two swings of `a`.
        pub from: i64,
        pub to: i64,
        pub a: [f64; 2],
        pub b: [f64; 2],
        /// Whether `a` made the new extreme, otherwise `b`.
        pub a_beyond: bool,
    }

    struct Smt {
        pub basis: Basis,
        pub a: String,
        pub b: String,
        pub correlation: Option<f64>,
        /// The two run against each other, so highs of `a` were compared with lows of `b`.
        pub inverse: bool,
        /// Too loosely connected for a divergence to mean something.
        pub weak: bool,
        /// The newest first.
        pub divergences: Vec<SmtDivergence>,
    }
}

/// The closed candles that begin at times all of them have.
pub(crate) fn align(all: &[&[Candle]]) -> Vec<Vec<Candle>> {
    let mut seen: HashMap<i64, usize> = HashMap::new();
    for c in all {
        closed(c).iter().for_each(|k| *seen.entry(k.time).or_default() += 1);
    }
    let common = |k: &&Candle| seen[&k.time] == all.len();
    all.iter().map(|c| closed(c).iter().filter(common).cloned().collect()).collect()
}

fn tail<T>(v: &[T], n: usize) -> &[T] {
    &v[v.len().saturating_sub(n)..]
}

pub fn correlations(all: &[(String, Vec<Candle>)], tf: Timeframe, window: usize) -> Option<Correlations> {
    let window = window.clamp(10, 1000);
    // One without history must not empty the others.
    let (good, bad): (Vec<_>, Vec<_>) = all.iter().partition(|(_, c)| closed(c).len() > window);
    let aligned = align(&good.iter().map(|(_, c)| c.as_slice()).collect::<Vec<_>>());
    let r: Vec<Vec<f64>> = aligned.iter().map(|c| returns(c)).collect();
    let n = r.first()?.len();
    if r.len() < 2 || n < window {
        return None;
    }
    let matrix = |from: usize, to: usize| -> Vec<Vec<Option<f64>>> {
        let one = |a: &Vec<f64>, b: &Vec<f64>| correlation(&a[from..to], &b[from..to]).map(|v| round(v, 2));
        r.iter().map(|a| r.iter().map(|b| one(a, b)).collect()).collect()
    };
    let before = if n >= 2 * window { matrix(n - 2 * window, n - window) } else { vec![vec![None; r.len()]; r.len()] };
    let ends: Vec<usize> = (window..=n).collect();
    let every = ends.len().div_ceil(POINTS);
    // Counted from the end, so that the newest is always there.
    let mut ends: Vec<usize> = ends.into_iter().rev().step_by(every).collect();
    ends.reverse();
    let rolling = (1..r.len()).map(|i| Rolling {
        symbol: good[i].0.clone(),
        points: ends
            .iter()
            .map(|&e| Point {
                time: aligned[0][e].time,
                value: correlation(&r[0][e - window..e], &r[i][e - window..e]).map(|v| round(v, 2)),
            })
            .collect(),
    });
    Some(Correlations {
        basis: Basis::candles(tf, tail(&aligned[0], window + 1), &[]).few(window < 30),
        symbols: good.iter().map(|(s, _)| s.clone()).collect(),
        missing: bad.into_iter().map(|(s, _)| s.clone()).collect(),
        window,
        now: matrix(n - window, n),
        before,
        rolling: rolling.collect(),
    })
}

/// `pairs`: the currency, whether the dollar comes first, and the candles.
/// Seven pairs are enough: what two currencies did against the dollar tells
/// what they did against each other.
pub fn strengths(pairs: &[(&str, bool, Vec<Candle>)], tf: Timeframe, candles: usize) -> Option<Strengths> {
    let candles = candles.clamp(1, 1000);
    let (good, bad): (Vec<_>, Vec<_>) = pairs.iter().partition(|p| closed(&p.2).len() > candles);
    let aligned = align(&good.iter().map(|p| p.2.as_slice()).collect::<Vec<_>>());
    let all: Vec<&[Candle]> = aligned.iter().map(|c| tail(c, candles + 1)).collect();
    let n = all.first()?.len();
    if good.len() < 3 || n < candles + 1 {
        return None;
    }
    let every = n.div_ceil(POINTS);
    let mut at: Vec<usize> = (0..n).rev().step_by(every).collect();
    at.reverse();
    let mut paths: Vec<Vec<f64>> = vec![Vec::new(); good.len() + 1];
    for &i in &at {
        let mut moved: Vec<f64> =
            good.iter().zip(&all).map(|(p, c)| (c[i].close / c[0].open).ln() * if p.1 { -1.0 } else { 1.0 }).collect();
        moved.push(0.0);
        let middle = mean(&moved);
        paths.iter_mut().zip(moved).for_each(|(p, m)| p.push(round(100.0 * (m - middle), 3)));
    }
    let names = good.iter().map(|p| p.0).chain(["USD"]);
    let mut currencies: Vec<Strength> = names
        .zip(paths)
        .map(|(currency, path)| Strength { currency: currency.into(), change: path[path.len() - 1], path })
        .collect();
    currencies.sort_by(|a, b| b.change.total_cmp(&a.change));
    Some(Strengths {
        basis: Basis::candles(tf, all[0], &[]),
        currencies,
        times: at.iter().map(|&i| all[0][i].time).collect(),
        missing: bad.iter().map(|p| p.0.to_owned()).collect(),
    })
}

pub fn lead_lag(a: (&str, &[Candle]), b: (&str, &[Candle]), tf: Timeframe, most: usize) -> Option<LeadLag> {
    let aligned = align(&[a.1, b.1]);
    let (x, y) = (returns(&aligned[0]), returns(&aligned[1]));
    let most = most.clamp(1, 50);
    if x.len() < 5 * most.max(10) {
        return None;
    }
    let n = x.len();
    let at = |lag: i32| {
        let k = lag.unsigned_abs() as usize;
        if lag >= 0 { correlation(&x[..n - k], &y[k..]) } else { correlation(&x[k..], &y[..n - k]) }
    };
    let most = most as i32;
    let lags: Vec<Lag> = (-most..=most).filter_map(|lag| Some(Lag { lag, correlation: round(at(lag)?, 3) })).collect();
    // So many lags are tried that one of them often passes the usual 1.96.
    let noise = 3.0 / (n as f64).sqrt();
    let best = lags.iter().filter(|l| l.lag != 0).max_by(|a, b| a.correlation.abs().total_cmp(&b.correlation.abs()))?;
    let ahead = best.correlation.abs() > noise;
    let leader = match best.lag {
        _ if !ahead => Leader::None,
        1.. => Leader::A,
        _ => Leader::B,
    };
    let by = if ahead { best.lag.unsigned_abs() } else { 0 };
    let basis = Basis::candles(tf, &aligned[0], &[Caveat::Estimate]).few(n < 200);
    Some(LeadLag { basis, a: a.0.into(), b: b.0.into(), lags, noise: round(noise, 3), leader, by })
}

pub fn smt(a: (&str, &[Candle]), b: (&str, &[Candle]), tf: Timeframe, reading: &Reading) -> Option<Smt> {
    let aligned = align(&[a.1, b.1]);
    let (x, y) = (&aligned[0], &aligned[1]);
    if x.len() < 50 {
        return None;
    }
    let together = correlation(&returns(x), &returns(y));
    let inverse = together.is_some_and(|r| r < 0.0);
    // The extreme of `b` around candle `i` on the side that goes with highs or lows of `a`.
    let other = |i: usize, high: bool| {
        let part = &y[i.saturating_sub(NEAR as usize)..(i + NEAR as usize + 1).min(y.len())];
        if high != inverse {
            part.iter().fold(f64::MIN, |v, k| v.max(k.high))
        } else {
            part.iter().fold(f64::MAX, |v, k| v.min(k.low))
        }
    };
    let pivots = find(x, reading).pivots;
    let mut divergences = Vec::new();
    for high in [true, false] {
        let side: Vec<_> = pivots.iter().filter(|p| p.swing.high == high).collect();
        for w in side.windows(2) {
            let prices = [w[0].swing.price, w[1].swing.price];
            let others = [other(w[0].at, high), other(w[1].at, high)];
            let beyond = |v: [f64; 2], up: bool| if up { v[1] > v[0] } else { v[1] < v[0] };
            let (first, second) = (beyond(prices, high), beyond(others, high != inverse));
            if first != second && prices[0] != prices[1] && others[0] != others[1] {
                divergences.push(SmtDivergence {
                    direction: Direction::of(!high),
                    from: w[0].swing.time,
                    to: w[1].swing.time,
                    a: prices,
                    b: others,
                    a_beyond: first,
                });
            }
        }
    }
    divergences.sort_by_key(|d| std::cmp::Reverse(d.to));
    divergences.truncate(20);
    Some(Smt {
        basis: Basis::candles(tf, x, &[Caveat::Estimate]),
        a: a.0.into(),
        b: b.0.into(),
        correlation: together.map(|r| round(r, 2)),
        inverse,
        weak: together.is_none_or(|r| r.abs() < 0.5),
        divergences,
    })
}
