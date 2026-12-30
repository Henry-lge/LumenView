//! The part of a pullback that the ICT method calls optimal trade entry.

use lumenview_api::Candle;

use crate::reading::Reading;
use crate::structure::Found;
use crate::types::{Direction, StructureState, round, types};

types! {
    /// Moves along as long as the trend makes new extremes.
    struct Ote {
        /// Of the trend. Up: the price has to fall into the zone.
        pub direction: Direction,
        /// Begin and end of the move it is measured on.
        pub from: i64,
        pub to: i64,
        pub high: f64,
        pub low: f64,
        /// The zone.
        pub top: f64,
        pub bottom: f64,
        pub middle: f64,
        /// The first candle after the move that touched the zone.
        pub reached: Option<i64>,
        /// Whether the last closed candle closed within it.
        pub inside: bool,
        /// How much of the move the price took back at most so far, in percent.
        pub deepest: f64,
    }
}

/// `None` without a trend. `found` is what [`crate::structure::find`] makes of the same closed candles.
pub fn ote(c: &[Candle], found: &Found, digits: u32, r: &Reading) -> Option<Ote> {
    let [near, middle, far] = [r.ote_from, r.ote_middle, r.ote_to].map(|p| p / 100.0);
    let up = match found.state? {
        StructureState::Bullish => true,
        StructureState::Bearish => false,
        StructureState::Ranging => return None,
    };
    let (at_low, at_high) = found.range?;
    let (low, high) = (c[at_low].low, c[at_high].high);
    let size = high - low;
    if size <= 0.0 {
        return None;
    }
    let price = |part: f64| if up { high - part * size } else { low + part * size };
    let back = |k: &Candle| if up { (high - k.low) / size } else { (k.high - low) / size };
    let (begin, end) = (at_low.min(at_high), at_low.max(at_high));
    // Within the candle of the extreme nobody knows what came first.
    let after = &c[end + 1..];
    let last = c.last()?.close;
    let (top, bottom) = (price(near).max(price(far)), price(near).min(price(far)));
    Some(Ote {
        direction: Direction::of(up),
        from: c[begin].time,
        to: c[end].time,
        high,
        low,
        top: round(top, digits),
        bottom: round(bottom, digits),
        middle: round(price(middle), digits),
        reached: after.iter().find(|k| back(k) >= near).map(|k| k.time),
        inside: !after.is_empty() && (bottom..=top).contains(&last),
        deepest: round(100.0 * after.iter().map(back).fold(0.0, f64::max), 0),
    })
}
