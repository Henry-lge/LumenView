//! The average price since a moment of the user's choice.

use lumenview_api::{Candle, Timeframe};

use super::{Basis, Caveat};
use crate::clock::{DAY, week};
use crate::levels::sessions;
use crate::reading::Reading;
use crate::series::closed;
use crate::structure::find;
use crate::types::{SessionKind, round, types};

types! {
    /// Where the average begins.
    #[derive(Copy)]
    #[serde(tag = "at", rename_all_fields = "camelCase")]
    enum Anchor {
        /// The candle that holds this time, on the broker's clock. For a click into the chart or an event.
        Time { time: i64 },
        /// The newest swing of the chart.
        SwingHigh,
        SwingLow,
        /// The newest begin of a session.
        Session { session: SessionKind },
        Day,
        Week,
    }

    /// The bands are `vwap` plus and minus any number of `deviation`.
    struct AnchoredVwap {
        pub basis: Basis,
        /// Begin of the first candle that counts.
        pub from: i64,
        /// One of each candle since then.
        pub times: Vec<i64>,
        pub vwap: Vec<f64>,
        pub deviation: Vec<f64>,
    }
}

/// The begin of the first candle that counts. `m15` is only needed for sessions.
pub fn resolve(anchor: Anchor, c: &[Candle], m15: &[Candle], offset: Option<i64>, reading: &Reading) -> Option<i64> {
    let last = c.last()?.time;
    let swing =
        |high| find(closed(c), reading).pivots.iter().rev().find(|p| p.swing.high == high).map(|p| p.swing.time);
    match anchor {
        Anchor::Time { time } => {
            // The candle around it, or the next one if the market was closed.
            let i = c.partition_point(|k| k.time <= time);
            let around = i.checked_sub(1).filter(|&i| i + 1 == c.len() || time - c[i].time < c[i + 1].time - c[i].time);
            around.or(Some(i)).filter(|&i| i < c.len() && time >= c[0].time).map(|i| c[i].time)
        }
        Anchor::SwingHigh => swing(true),
        Anchor::SwingLow => swing(false),
        Anchor::Session { session } => {
            sessions(m15, offset?, 7, &reading.hours).into_iter().rev().find(|s| s.kind == session).map(|s| s.from)
        }
        Anchor::Day => Some(last.div_euclid(DAY) * DAY),
        Anchor::Week => c.iter().rev().take_while(|k| week(k.time) == week(last)).last().map(|k| k.time),
    }
}

/// Every price counts by the ticks of its candle. `None` if the candles do not
/// go back to the anchor.
pub fn anchored(c: &[Candle], tf: Timeframe, from: i64, digits: u32) -> Option<AnchoredVwap> {
    let at = c.partition_point(|k| k.time < from);
    if c.first()?.time > from || at == c.len() {
        return None;
    }
    let part = &c[at..];
    // From the first price on, or squares of large numbers would swallow small differences.
    let base = part[0].close;
    let (mut volume, mut sum, mut squares) = (0.0, 0.0, 0.0);
    let (mut vwap, mut deviation) = (vec![], vec![]);
    for k in part {
        let (p, v) = ((k.high + k.low + k.close) / 3.0 - base, k.tick_volume.max(1) as f64);
        volume += v;
        sum += p * v;
        squares += p * p * v;
        let mean = sum / volume;
        vwap.push(round(base + mean, digits + 1));
        deviation.push(round((squares / volume - mean * mean).max(0.0).sqrt(), digits + 1));
    }
    Some(AnchoredVwap {
        basis: Basis::candles(tf, part, &[Caveat::TickVolume]),
        from: part[0].time,
        times: part.iter().map(|k| k.time).collect(),
        vwap,
        deviation,
    })
}
