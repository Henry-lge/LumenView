//! What became of the setups in the chart: each one a trade that ends at a
//! profit, at a loss or when its time is over.

use std::collections::BTreeMap;

use lumenview_api::{Candle, Side, Timeframe};

use super::activity::returns;
use super::ticks::Tick;
use super::{Basis, Caveat};
use crate::build::Units;
use crate::label::{Barrier, BarrierRule, Exact, Labels, triple_barrier_by};
use crate::levels::length;
use crate::reading::Reading;
use crate::series::{ATR, atr, closed};
use crate::structure::find;
use crate::types::{BreakKind, Direction, round, types};
use crate::zones::gap;

const MOST: usize = 500;
/// Candles from a sweep to the change of character it belongs to.
const SOON: usize = 12;
/// Candles that a gap waits for the price to come back.
const WAIT: usize = 50;

types! {
    /// What a trade began with. All of it is known when its candle closes.
    #[derive(Copy, Eq, Hash, PartialOrd, Ord)]
    enum Trigger {
        /// A change of character within twelve candles after a sweep.
        SweepChoch,
        /// The first return into a fair value gap along the trend that did not close beyond it.
        GapRetest,
        /// A break of structure along the trend.
        Bos,
    }

    /// One R is the distance to the stop. Without spread and costs.
    struct BarrierSum {
        /// Only those whose time is over.
        pub count: usize,
        /// In percent of `count`.
        pub profit: f64,
        /// With `unclear` ones.
        pub stop: f64,
        pub time: f64,
        /// Candles that reached both, which counts as a stop.
        pub unclear: usize,
        /// The average result.
        pub mean: f64,
        /// The true average lies in here with 95 percent. `None` below 30.
        pub likely: Option<[f64; 2]>,
    }

    struct TriggerSum {
        pub trigger: Trigger,
        /// `None`: there was none.
        pub sum: Option<BarrierSum>,
    }

    struct SetupTrade {
        pub triggers: Vec<Trigger>,
        pub side: Side,
        /// The candle at whose open the trade begins.
        pub time: i64,
        pub entry: f64,
        pub target: f64,
        pub stop: f64,
        /// When its time is over, as far as candles without a break would tell.
        pub until: i64,
        /// `None`: it still runs.
        pub barrier: Option<Barrier>,
        /// Begin of the candle that decided.
        pub decided: Option<i64>,
        /// In R.
        pub result: Option<f64>,
    }

    struct TripleBarrier {
        pub basis: Basis,
        pub rule: BarrierRule,
        /// All together. A candle with two triggers is one trade.
        pub sum: Option<BarrierSum>,
        pub triggers: Vec<TriggerSum>,
        /// The newest first, also those whose time is not over yet.
        pub trades: Vec<SetupTrade>,
    }
}

type Events = BTreeMap<(usize, bool), Vec<Trigger>>;

/// By the index of the candle and whether it is a purchase.
fn events(c: &[Candle], ranges: &[f64], tf: Timeframe, reading: &Reading) -> Events {
    let mut out = Events::new();
    let mut add = |i: usize, up: bool, t: Trigger| {
        let own = out.entry((i, up)).or_default();
        if !own.contains(&t) {
            own.push(t);
        }
    };
    let found = find(c, reading);
    let mut sweeps: Vec<(i64, Direction)> =
        returns(c, tf, reading).into_iter().map(|(_, back, high)| (c[back].time, Direction::of(!high))).collect();
    sweeps.sort_by_key(|s| s.0);
    for b in &found.breaks {
        let up = b.info.direction == Direction::Up;
        if b.info.kind == BreakKind::Bos {
            add(b.at, up, Trigger::Bos);
            continue;
        }
        let from = c[b.at.saturating_sub(SOON)].time;
        let first = sweeps.partition_point(|s| s.0 < from);
        if sweeps[first..].iter().take_while(|s| s.0 <= c[b.at].time).any(|s| s.1 == b.info.direction) {
            add(b.at, up, Trigger::SweepChoch);
        }
    }
    for i in 1..c.len().saturating_sub(1) {
        // The trend as it was when the gap was complete.
        let Some(last) = found.breaks.partition_point(|b| b.at <= i + 1).checked_sub(1) else { continue };
        let up = found.breaks[last].info.direction == Direction::Up;
        let Some((bottom, top)) = gap(c, ranges, &found, i, up) else { continue };
        let back = (i + 2..c.len().min(i + 2 + WAIT)).find(|&k| if up { c[k].low <= top } else { c[k].high >= bottom });
        if let Some(k) = back.filter(|&k| if up { c[k].close >= bottom } else { c[k].close <= top }) {
            add(k, up, Trigger::GapRetest);
        }
    }
    out
}

fn sum(l: &Labels, rule: &BarrierRule) -> BarrierSum {
    let n = l.labels.len();
    let part = |k: usize| round(100.0 * k as f64 / n as f64, 1);
    let r = |v: f64| round(v / rule.stop, 2);
    BarrierSum {
        count: n,
        profit: part(l.profit),
        stop: part(l.stop + l.unclear),
        time: part(l.time),
        unclear: l.unclear,
        mean: r(l.mean),
        likely: l.likely.map(|x| x.map(r)),
    }
}

/// Which of two prices the recorded ticks of a candle reached first, if none of them is missing.
fn first_of(t: &[Tick], from: i64, to: i64, above: f64, below: f64) -> Option<bool> {
    let a = t.partition_point(|t| t.time < from);
    let b = t.partition_point(|t| t.time < to);
    // One before and one after it: the recording ran all the time.
    if a == 0 || b == t.len() || t[a..=b].iter().any(|t| t.gap) {
        return None;
    }
    t[a..b].iter().find_map(|t| if t.bid >= above { Some(true) } else { (t.bid <= below).then_some(false) })
}

/// `None` with a senseless rule or too few candles.
pub fn setups(
    all: &[Candle],
    t: &[Tick],
    tf: Timeframe,
    rule: BarrierRule,
    units: Units,
    reading: &Reading,
) -> Option<TripleBarrier> {
    let c = closed(all);
    if !rule.valid() || c.len() <= ATR + 1 {
        return None;
    }
    let ranges = atr(c, ATR);
    let events = events(c, &ranges, tf, reading);
    let exact: &Exact = &|i, above, below| first_of(t, c[i].time, c[i].time + length(tf), above, below);
    let side = |up: bool| if up { Side::Buy } else { Side::Sell };
    let count = |of: Option<Trigger>| {
        let own = events.iter().filter(|(_, t)| of.is_none_or(|o| t.contains(&o)));
        let own: Vec<(usize, Side)> = own.map(|((i, up), _)| (*i, side(*up))).collect();
        triple_barrier_by(c, tf, &rule, &own, exact).map(|l| sum(&l, &rule))
    };
    let trade = |(&(i, up), triggers): (&(usize, bool), &Vec<Trigger>)| {
        let entry = c.get(i + 1)?.open;
        let range = Some(ranges[i]).filter(|r| r.is_finite() && *r > 0.0)?;
        let sign = if up { 1.0 } else { -1.0 };
        let done = crate::label::outcome(c, i + 1, side(up), range, &rule, exact);
        Some(SetupTrade {
            triggers: triggers.clone(),
            side: side(up),
            time: c[i + 1].time,
            entry,
            target: round(entry + sign * rule.profit * range, units.digits + 1),
            stop: round(entry - sign * rule.stop * range, units.digits + 1),
            until: c
                .get(i + rule.candles)
                .map_or(c[i + 1].time + rule.candles as i64 * length(tf), |k| k.time + length(tf)),
            barrier: done.map(|d| d.0),
            decided: done.map(|d| c[d.2].time),
            result: done.map(|d| round(d.1 / range / rule.stop, 2)),
        })
    };
    let total = count(None);
    let few = total.as_ref().is_none_or(|s| s.likely.is_none());
    Some(TripleBarrier {
        basis: Basis::candles(tf, c, &[Caveat::Estimate, Caveat::BidOnly]).few(few),
        rule,
        sum: total,
        triggers: [Trigger::SweepChoch, Trigger::GapRetest, Trigger::Bos]
            .map(|trigger| TriggerSum { trigger, sum: count(Some(trigger)) })
            .into(),
        trades: events.iter().rev().filter_map(trade).take(MOST).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::MINUTE;

    fn walk(n: usize) -> Vec<Candle> {
        let mut seed = 7u64;
        let mut price = 1.1;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5
        };
        let one = |i: usize| {
            let open = price;
            let close = open + next() * 0.002;
            price = close;
            Candle {
                time: i as i64 * 15 * MINUTE,
                open,
                high: open.max(close) + next().abs() * 0.0008,
                low: open.min(close) - next().abs() * 0.0008,
                close,
                tick_volume: 100,
                closed: true,
            }
        };
        (0..n).map(one).collect()
    }

    const RULE: BarrierRule = BarrierRule { profit: 2.0, stop: 1.0, candles: 12 };

    fn run(c: &[Candle]) -> TripleBarrier {
        setups(c, &[], Timeframe::M15, RULE, Units::of("EURUSD", 5), &Reading::USUAL).unwrap()
    }

    #[test]
    fn counts_only_what_is_over() {
        let c = walk(1500);
        let all = run(&c);
        let total = all.sum.unwrap();
        assert!(total.count > 100);
        assert!((total.profit + total.stop + total.time - 100.0).abs() < 0.2);
        assert!(all.triggers.iter().all(|t| t.sum.as_ref().is_some_and(|s| s.count > 0 && s.count <= total.count)));
        let end = c[c.len() - 1].time;
        for t in &all.trades {
            assert!(t.barrier.is_some() || t.until > end + 15 * MINUTE);
            assert_eq!(t.barrier.is_some(), t.decided.is_some());
        }
        assert!(all.trades.windows(2).all(|w| w[0].time >= w[1].time));
    }

    #[test]
    fn the_future_does_not_change_a_trigger() {
        let c = walk(700);
        let begun = |t: &SetupTrade| (t.time, t.side, t.triggers.clone(), t.entry, t.target);
        let whole: Vec<_> = run(&c).trades.iter().map(begun).collect();
        for n in (100..700).step_by(23) {
            let then: Vec<_> = run(&c[..n]).trades.iter().map(begun).collect();
            let known: Vec<_> = whole.iter().filter(|t| t.0 <= c[n - 1].time).cloned().collect();
            assert_eq!(then, known, "{n}");
        }
    }

    #[test]
    fn ticks_tell_what_came_first() {
        let tick = |time: i64, bid: f64, gap: bool| Tick { time, at: 0, bid, ask: bid, gap };
        let t = [
            tick(0, 1.0, false),
            tick(1000, 1.5, false),
            tick(2000, 3.0, false),
            tick(3000, 0.0, false),
            tick(9000, 1.0, false),
        ];
        assert_eq!(first_of(&t, 1000, 5000, 2.5, 0.5), Some(true));
        assert_eq!(first_of(&t, 2500, 5000, 2.5, 0.5), Some(false));
        assert_eq!(first_of(&t, 0, 5000, 2.5, 0.5), None);
        assert_eq!(first_of(&t, 1000, 9500, 2.5, 0.5), None);
        let mut gap = t;
        gap[2].gap = true;
        assert_eq!(first_of(&gap, 1000, 5000, 2.5, 0.5), None);
    }
}
