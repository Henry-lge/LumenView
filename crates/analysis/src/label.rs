//! What became of a trade begun after each candle: triple barrier labels, for
//! training models. A label looks into the future, that is its purpose. So it
//! must never be used as an input, and a model may only learn from labels whose
//! `known` lies before the first candle it is tested on.

use lumenview_api::{Candle, Side, Timeframe};

use crate::levels::length;
use crate::series::{ATR, atr, closed};
use crate::types::{round, types};

types! {
    /// Distances are in average true ranges, as of the candle before the trade.
    #[derive(Copy)]
    struct BarrierRule {
        pub profit: f64,
        pub stop: f64,
        /// After so many candles the trade ends anyway.
        pub candles: usize,
    }

    #[derive(Copy, Eq, Hash)]
    enum Barrier {
        Profit,
        Stop,
        Time,
        /// Both within one candle, which does not tell the order. Counts as a stop.
        Unclear,
    }

    #[derive(Copy)]
    struct Label {
        /// The closed candle after which the trade begins.
        pub time: i64,
        pub side: Side,
        /// The open of the next candle.
        pub entry: f64,
        pub barrier: Barrier,
        /// Profit in average true ranges, without spread and costs.
        pub result: f64,
        /// When the label could be known at the earliest: end of the candle that decided.
        pub known: i64,
        /// Overlapping trades tell the same story. 1: no overlap, near 0: many.
        pub weight: f64,
    }

    struct Labels {
        /// Ascending. The newest candles have none, as their time is not over.
        pub labels: Vec<Label>,
        pub profit: usize,
        pub stop: usize,
        pub time: usize,
        pub unclear: usize,
        /// In average true ranges.
        pub mean: f64,
        /// The true mean lies in here with 95 percent, by `independent`. `None` below 30 labels.
        pub likely: Option<[f64; 2]>,
        /// How many trades without any overlap would tell as much.
        pub independent: f64,
    }
}

impl BarrierRule {
    pub fn valid(&self) -> bool {
        let good = |v: f64| v.is_finite() && v > 0.0 && v <= 100.0;
        good(self.profit) && good(self.stop) && (1..=1000).contains(&self.candles)
    }
}

const FEWEST: usize = 30;

/// A trade after every one of `n` candles.
pub fn every(n: usize, side: Side) -> Vec<(usize, Side)> {
    (0..n).map(|i| (i, side)).collect()
}

/// Whether a candle reached the price above before the one below, if anyone knows.
pub type Exact<'a> = dyn Fn(usize, f64, f64) -> Option<bool> + 'a;

/// Barrier, profit as a price difference, and the candle that decided. `None`:
/// the candles end before that.
pub fn outcome(
    c: &[Candle],
    first: usize,
    side: Side,
    range: f64,
    rule: &BarrierRule,
    exact: &Exact,
) -> Option<(Barrier, f64, usize)> {
    let sign = if side == Side::Buy { 1.0 } else { -1.0 };
    let entry = c[first].open;
    let (win, loss) = (rule.profit * range, -rule.stop * range);
    let end = first + rule.candles - 1;
    for (i, k) in c.iter().enumerate().take(end + 1).skip(first) {
        let gain = |price: f64| (price - entry) * sign;
        let (best, worst) = if sign > 0.0 { (gain(k.high), gain(k.low)) } else { (gain(k.low), gain(k.high)) };
        // Beyond a barrier at once: there was no better price.
        let open = gain(k.open);
        if open >= win {
            return Some((Barrier::Profit, open, i));
        }
        if open <= loss {
            return Some((Barrier::Stop, open, i));
        }
        match (best >= win, worst <= loss) {
            (true, true) => {
                let (x, y) = (entry + win * sign, entry + loss * sign);
                return Some(match exact(i, x.max(y), x.min(y)) {
                    None => (Barrier::Unclear, loss, i),
                    Some(above) if above == (sign > 0.0) => (Barrier::Profit, win, i),
                    Some(_) => (Barrier::Stop, loss, i),
                });
            }
            (true, false) => return Some((Barrier::Profit, win, i)),
            (false, true) => return Some((Barrier::Stop, loss, i)),
            _ => {}
        }
    }
    c.get(end).map(|k| (Barrier::Time, (k.close - entry) * sign, end))
}

/// `events`: closed candles after which a trade begins, by their index and
/// ascending. What makes an event must be known when its candle closes.
/// `None` with a senseless rule or too few candles.
pub fn triple_barrier(all: &[Candle], tf: Timeframe, rule: &BarrierRule, events: &[(usize, Side)]) -> Option<Labels> {
    triple_barrier_by(all, tf, rule, events, &|_, _, _| None)
}

/// The same with someone who knows the order within a candle.
pub fn triple_barrier_by(
    all: &[Candle],
    tf: Timeframe,
    rule: &BarrierRule,
    events: &[(usize, Side)],
    exact: &Exact,
) -> Option<Labels> {
    let c = closed(all);
    if !rule.valid() {
        return None;
    }
    let ranges = atr(c, ATR);
    // First and last candle of each trade.
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut labels: Vec<Label> = Vec::new();
    // Where the time is not over, only quick ones would have a label, which would distort the whole.
    for &(t, side) in events.iter().filter(|e| e.0 + rule.candles < c.len()) {
        if !(ranges[t].is_finite() && ranges[t] > 0.0) {
            continue;
        }
        let Some((barrier, gain, end)) = outcome(c, t + 1, side, ranges[t], rule, exact) else { continue };
        spans.push((t + 1, end));
        labels.push(Label {
            time: c[t].time,
            side,
            entry: c[t + 1].open,
            barrier,
            result: round(gain / ranges[t], 3),
            known: c[end].time + length(tf),
            weight: 0.0,
        });
    }
    if labels.is_empty() {
        return None;
    }
    // How many trades run in each candle, and the sum of the shares up to it.
    let mut open = vec![0i64; c.len() + 1];
    for &(a, b) in &spans {
        open[a] += 1;
        open[b + 1] -= 1;
    }
    let mut shares = vec![0.0; c.len() + 1];
    let mut running = 0;
    for i in 0..c.len() {
        running += open[i];
        shares[i + 1] = shares[i] + if running > 0 { 1.0 / running as f64 } else { 0.0 };
    }
    let mut independent = 0.0;
    for (l, &(a, b)) in labels.iter_mut().zip(&spans) {
        let weight = (shares[b + 1] - shares[a]) / (b + 1 - a) as f64;
        independent += weight;
        l.weight = round(weight, 4);
    }
    let results: Vec<f64> = labels.iter().map(|l| l.result).collect();
    let mean = results.iter().sum::<f64>() / results.len() as f64;
    let spread = results.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (results.len() - 1).max(1) as f64;
    // Overlapping trades are no evidence of their own, so there is less of it than labels.
    let error = 1.96 * (spread / independent.max(1.0)).sqrt();
    let count = |b: Barrier| labels.iter().filter(|l| l.barrier == b).count();
    Some(Labels {
        profit: count(Barrier::Profit),
        stop: count(Barrier::Stop),
        time: count(Barrier::Time),
        unclear: count(Barrier::Unclear),
        mean: round(mean, 3),
        likely: (labels.len() >= FEWEST).then(|| [round(mean - error, 3), round(mean + error, 3)]),
        independent: round(independent, 1),
        labels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::MINUTE;

    /// Average true range 2 throughout, so 1 of it is 2 in price.
    fn flat(n: usize) -> Vec<Candle> {
        let one = |i: usize| Candle {
            time: i as i64 * MINUTE,
            open: 100.0,
            high: 101.0,
            low: 99.0,
            close: 100.0,
            tick_volume: 1,
            closed: true,
        };
        (0..n).map(one).collect()
    }

    const RULE: BarrierRule = BarrierRule { profit: 1.0, stop: 1.0, candles: 3 };

    fn all(c: &[Candle], side: Side) -> Option<Labels> {
        triple_barrier(c, Timeframe::M1, &RULE, &every(c.len(), side))
    }

    /// The label of the last candle before the time is over.
    fn after(change: impl Fn(&mut [Candle]), side: Side) -> Label {
        let mut c = flat(18);
        change(&mut c[15..]);
        let all = all(&c, side).unwrap();
        *all.labels.last().unwrap()
    }

    #[test]
    fn each_barrier() {
        let l = after(|_| {}, Side::Buy);
        assert_eq!((l.time, l.barrier, l.result, l.known), (14 * MINUTE, Barrier::Time, 0.0, 18 * MINUTE));
        let up = |c: &mut [Candle]| c[1].high = 102.0;
        let l = after(up, Side::Buy);
        assert_eq!((l.barrier, l.result, l.known), (Barrier::Profit, 1.0, 17 * MINUTE));
        assert_eq!(after(up, Side::Sell).barrier, Barrier::Stop);
        let both = |c: &mut [Candle]| (c[0].high, c[0].low) = (103.0, 97.0);
        let l = after(both, Side::Buy);
        assert_eq!((l.barrier, l.result), (Barrier::Unclear, -1.0));
        // Over a weekend the price can jump beyond the stop, then it costs more.
        let jump = |c: &mut [Candle]| (c[1].open, c[1].low) = (94.0, 94.0);
        let l = after(jump, Side::Buy);
        assert_eq!((l.barrier, l.result), (Barrier::Stop, -3.0));
    }

    #[test]
    fn overlap_lowers_the_weight() {
        let found = all(&flat(60), Side::Buy).unwrap();
        assert_eq!((found.labels.len(), found.time), (43, 43));
        assert_eq!(found.labels[20].weight, 0.3333);
        assert!((found.independent - 15.0).abs() < 0.1, "{}", found.independent);
        assert_eq!((found.mean, found.likely), (0.0, Some([0.0, 0.0])));
        // Alone each one counts in full, and too few say nothing sure.
        let apart = triple_barrier(&flat(60), Timeframe::M1, &RULE, &[(20, Side::Buy), (30, Side::Sell)]).unwrap();
        assert_eq!((apart.labels[1].weight, apart.independent, apart.likely), (1.0, 2.0, None));
        assert!(all(&flat(17), Side::Buy).is_none());
        let senseless = BarrierRule { stop: 0.0, ..RULE };
        assert!(triple_barrier(&flat(60), Timeframe::M1, &senseless, &every(60, Side::Buy)).is_none());
    }

    /// Nothing after `known` may change a label, and nothing but the rule makes one appear.
    #[test]
    fn later_candles_change_nothing() {
        let mut c = flat(120);
        for (i, k) in c.iter_mut().enumerate() {
            let shift = (i as f64 * 0.7).sin() * 3.0 + (i as f64 * 0.13).cos() * 5.0;
            (k.open, k.high, k.low, k.close) = (k.open + shift, k.high + shift, k.low + shift, k.close + shift);
        }
        let same = |a: &Label, b: &Label| Label { weight: 0.0, ..*a } == Label { weight: 0.0, ..*b };
        for side in [Side::Buy, Side::Sell] {
            let whole = all(&c, side).unwrap().labels;
            assert!(
                whole.iter().any(|l| l.barrier == Barrier::Profit) && whole.iter().any(|l| l.barrier == Barrier::Stop)
            );
            for n in 18..c.len() {
                let part = all(&c[..n], side).unwrap().labels;
                assert!(part.iter().zip(&whole).all(|(a, b)| same(a, b)), "at {n}");
                assert!(part.iter().all(|l| l.known <= n as i64 * MINUTE));
            }
        }
    }
}
