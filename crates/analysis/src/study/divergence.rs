//! Highs and lows that the volume, the ticks up and down or the RSI did not follow.

use std::collections::HashMap;

use lumenview_api::{Candle, Timeframe};

use super::{Basis, Caveat, CumulativeDelta, DeltaBar};
use crate::clock::DAY;
use crate::levels::length;
use crate::reading::Reading;
use crate::series::{closed, rsi};
use crate::structure::find;
use crate::types::{Direction, round, types};

const MOST: usize = 300;

types! {
    #[derive(Copy, Eq, Hash)]
    enum DivergenceOf { Delta, Volume, Rsi }

    /// Two highs or two lows in a row, of which only the price went further.
    #[derive(Copy)]
    struct Divergence {
        pub of: DivergenceOf,
        /// Down: a higher high that the other value did not follow. Up: a lower low.
        pub direction: Direction,
        /// The candles with the two highs or lows.
        pub times: [i64; 2],
        pub prices: [f64; 2],
        /// The other value there: the cumulative delta, the ticks of the candle and its neighbours, or the RSI.
        pub values: [f64; 2],
        /// The second one is certain only a few candles later: the end of that candle. Nobody could see it before.
        pub known: i64,
        /// The delta was estimated from candles and not counted from ticks.
        pub estimated: bool,
    }

    struct Divergences {
        pub basis: Basis,
        /// The newest first.
        pub divergences: Vec<Divergence>,
    }
}

/// `delta`: of the same timeframe. Without it only volume and RSI are compared.
pub fn divergences(
    all: &[Candle],
    delta: Option<&CumulativeDelta>,
    tf: Timeframe,
    reading: &Reading,
) -> Option<Divergences> {
    let c = closed(all);
    if c.len() <= reading.rsi + 2 * reading.wing {
        return None;
    }
    let strength = rsi(c, reading.rsi);
    let bars: HashMap<i64, usize> =
        delta.iter().flat_map(|d| d.bars.iter().enumerate().map(|(i, b)| (b.time, i))).collect();
    let volume = |i: usize| c[i - 1..=i + 1].iter().map(|k| k.tick_volume as f64).sum::<f64>();
    // The sum begins anew each day, and counted ticks can not be compared with estimated ones.
    let sums = |a: usize, b: usize| -> Option<([f64; 2], bool)> {
        let part = &delta?.bars[*bars.get(&c[a].time)?..=*bars.get(&c[b].time)?];
        let all = |f: fn(&DeltaBar) -> bool| part.iter().all(f);
        let counted = all(|x| x.recorded >= 100.0);
        let same = c[a].time.div_euclid(DAY) == c[b].time.div_euclid(DAY);
        (same && (counted || all(|x| x.recorded <= 0.0)))
            .then(|| ([part[0].cumulative, part[part.len() - 1].cumulative], !counted))
    };
    let mut out = Vec::new();
    let pivots = find(c, reading).pivots;
    for high in [true, false] {
        let own: Vec<_> = pivots.iter().filter(|p| p.swing.high == high).collect();
        for w in own.windows(2) {
            let (a, b) = (w[0], w[1]);
            let sign = if high { 1.0 } else { -1.0 };
            if (b.swing.price - a.swing.price) * sign <= 0.0 {
                continue;
            }
            let mut add = |of: DivergenceOf, values: [f64; 2], estimated: bool, digits: u32| {
                out.push(Divergence {
                    of,
                    direction: Direction::of(!high),
                    times: [a.swing.time, b.swing.time],
                    prices: [a.swing.price, b.swing.price],
                    values: values.map(|v| round(v, digits)),
                    known: c[b.at + reading.wing].time + length(tf),
                    estimated,
                });
            };
            if let Some((v, estimated)) = sums(a.at, b.at)
                && (v[1] - v[0]) * sign < 0.0
            {
                add(DivergenceOf::Delta, v, estimated, 0);
            }
            let v = [volume(a.at), volume(b.at)];
            if v[0] > 0.0 && v[1] <= reading.fade / 100.0 * v[0] {
                add(DivergenceOf::Volume, v, false, 0);
            }
            let v = [strength[a.at], strength[b.at]];
            if (v[0] - v[1]) * sign >= reading.points {
                add(DivergenceOf::Rsi, v, false, 1);
            }
        }
    }
    out.sort_by_key(|d| std::cmp::Reverse(d.times[1]));
    out.truncate(MOST);
    let mut caveats = vec![Caveat::TickVolume];
    if let Some(d) = delta {
        caveats.extend(d.basis.caveats.iter().filter(|x| **x != Caveat::TickVolume));
    }
    Some(Divergences { basis: Basis::candles(tf, c, &caveats), divergences: out })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::MINUTE;

    /// A wave that rises a little with each turn, with less and less volume.
    fn wave(n: usize) -> Vec<Candle> {
        let at = |i: usize| 100.0 + (i as f64 / 4.0).sin() * 3.0 + i as f64 * 0.02;
        let one = |i: usize| Candle {
            time: i as i64 * 5 * MINUTE,
            open: at(i),
            high: at(i).max(at(i + 1)) + 0.1,
            low: at(i).min(at(i + 1)) - 0.1,
            close: at(i + 1),
            tick_volume: 4000 / (1 + i as u64),
            closed: true,
        };
        (0..n).map(one).collect()
    }

    fn deltas(c: &[Candle], recorded: impl Fn(usize) -> f64) -> CumulativeDelta {
        let one = |(i, k): (usize, &Candle)| DeltaBar {
            time: k.time,
            delta: -1.0,
            cumulative: -(i as f64),
            recorded: recorded(i),
        };
        let bars = c.iter().enumerate().map(one).collect();
        CumulativeDelta { basis: Basis::candles(Timeframe::M5, c, &[]), recorded_since: None, bars }
    }

    #[test]
    fn a_higher_high_with_less_behind_it() {
        let c = wave(200);
        let d = deltas(&c, |_| 0.0);
        let found = divergences(&c, Some(&d), Timeframe::M5, &Reading::USUAL).unwrap().divergences;
        let own = |of| found.iter().filter(|d| d.of == of).collect::<Vec<_>>();
        assert!(!own(DivergenceOf::Delta).is_empty() && !own(DivergenceOf::Volume).is_empty());
        for d in own(DivergenceOf::Delta) {
            assert_eq!(d.direction, Direction::Down);
            assert!(d.prices[1] > d.prices[0] && d.values[1] < d.values[0] && d.estimated);
            assert_eq!(d.known, d.times[1] + (Reading::USUAL.wing as i64 + 1) * 5 * MINUTE);
        }
        let count = |of, r: Reading| {
            let all = divergences(&c, Some(&d), Timeframe::M5, &r).unwrap().divergences;
            all.iter().filter(|d| d.of == of).count()
        };
        let volume = |fade: f64| count(DivergenceOf::Volume, Reading { fade, ..Reading::USUAL });
        assert!(volume(80.0) > volume(20.0));
        // Highs that rise less and less, after a strong rise.
        let slower: Vec<Candle> = (0..200)
            .map(|i| {
                let at = |i: usize| 100.0 + (i as f64).sqrt() * 2.0 + (i as f64 / 4.0).sin();
                let (open, close) = (at(i), at(i + 1));
                Candle { open, close, high: open.max(close) + 0.1, low: open.min(close) - 0.1, ..c[i] }
            })
            .collect();
        let rsi = |points: f64| {
            let r = Reading { points, ..Reading::USUAL };
            let all = divergences(&slower, None, Timeframe::M5, &r).unwrap().divergences;
            all.iter().filter(|d| d.of == DivergenceOf::Rsi).count()
        };
        assert!(rsi(0.0) > 0 && rsi(50.0) == 0);
        assert!(found.windows(2).all(|w| w[0].times[1] >= w[1].times[1]));
    }

    #[test]
    fn counted_and_estimated_ticks_are_never_compared() {
        let c = wave(200);
        let whole = divergences(&c, Some(&deltas(&c, |_| 100.0)), Timeframe::M5, &Reading::USUAL).unwrap().divergences;
        let mixed = deltas(&c, |i| if i < 100 { 0.0 } else { 100.0 });
        let mixed = divergences(&c, Some(&mixed), Timeframe::M5, &Reading::USUAL).unwrap().divergences;
        let delta =
            |all: &[Divergence]| all.iter().filter(|d| d.of == DivergenceOf::Delta).copied().collect::<Vec<_>>();
        let edge = c[100].time;
        let clean: Vec<_> = delta(&whole).into_iter().filter(|d| d.times[1] < edge || d.times[0] >= edge).collect();
        assert!(clean.len() < delta(&whole).len());
        assert_eq!(
            delta(&mixed).iter().map(|d| d.times).collect::<Vec<_>>(),
            clean.iter().map(|d| d.times).collect::<Vec<_>>()
        );
    }

    #[test]
    fn nothing_is_known_too_early() {
        let c = wave(200);
        let whole = divergences(&c, Some(&deltas(&c, |_| 0.0)), Timeframe::M5, &Reading::USUAL).unwrap().divergences;
        for n in 40..200 {
            let cut = &c[..n];
            let now = cut[n - 1].time + 5 * MINUTE;
            let then =
                divergences(cut, Some(&deltas(cut, |_| 0.0)), Timeframe::M5, &Reading::USUAL).unwrap().divergences;
            let known: Vec<_> = whole.iter().filter(|d| d.known <= now).copied().collect();
            assert_eq!(then, known, "{n}");
        }
    }
}
