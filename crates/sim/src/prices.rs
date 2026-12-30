//! Invented prices. The same second always gives the same price.

use lv_mt5::model::Timeframe;
use lv_mt5::wire::{BarRecord, write_bars};
use time::OffsetDateTime;

use crate::Symbol;

const DAY: i64 = 86_400;

/// A repeatable value between -1 and 1.
pub fn noise(n: i64) -> f64 {
    let mut x = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(0x0123_4567);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x % 20_001) as f64 / 10_000.0 - 1.0
}

fn smooth(seed: i64, t: i64, width: i64) -> f64 {
    let k = t / width;
    let f = (t % width) as f64 / width as f64;
    let f = f * f * (3.0 - 2.0 * f);
    noise(seed + k) * (1.0 - f) + noise(seed + k + 1) * f
}

/// The bid of symbol `i` at one second of the server's clock.
fn price_at(symbol: &Symbol, i: usize, t: i64) -> f64 {
    const WAVES: [(i64, f64); 10] = [
        (200 * DAY, 0.08),
        (40 * DAY, 0.035),
        (9 * DAY, 0.015),
        (2 * DAY, 0.007),
        (9 * 3600, 0.0032),
        (2 * 3600, 0.0014),
        (1500, 0.0006),
        (300, 0.00025),
        (47, 0.0001),
        (5, 0.00004),
    ];
    let seed = (i as i64 + 1) * 1_000_003;
    let v: f64 = WAVES.iter().map(|&(width, size)| size * smooth(seed + width * 7919, t, width)).sum();
    symbol.price * (1.0 + v)
}

fn scale(symbol: &Symbol) -> f64 {
    10f64.powi(symbol.digits as i32)
}

/// Bid and ask as whole numbers.
pub fn quote(symbol: &Symbol, i: usize, now: i64) -> (f64, f64) {
    let scale = scale(symbol);
    let bid = (price_at(symbol, i, now) * scale).round();
    let spread = symbol.spread * scale * (1.0 + 0.5 * noise(i as i64 * 31 + now / 3));
    (bid, bid + spread.round())
}

fn period_start(tf: Timeframe, t: i64) -> i64 {
    match tf {
        Timeframe::MN1 => {
            let day = OffsetDateTime::from_unix_timestamp(t).map_or(1, |d| i64::from(d.day()));
            t - t % DAY - (day - 1) * DAY
        }
        // Weeks begin on Sunday. The first day of the epoch was a Thursday.
        Timeframe::W1 => t - t % DAY - (t / DAY + 4) % 7 * DAY,
        _ => t - t % tf.seconds(),
    }
}

/// There are no candles on weekends, except for the current day, so that the
/// simulator works at any time.
fn open(start: i64, tf: Timeframe) -> bool {
    let today = OffsetDateTime::now_utc().unix_timestamp() / DAY;
    matches!(tf, Timeframe::W1 | Timeframe::MN1) || today - start / DAY <= 1 || !matches!((start / DAY + 4) % 7, 0 | 6)
}

fn candle(symbol: &Symbol, i: usize, start: i64, end: i64) -> BarRecord {
    let scale = scale(symbol);
    let at = |t| (price_at(symbol, i, t) * scale).round() / scale;
    let (o, c) = (at(start), at(end));
    let (mut h, mut l) = (o.max(c), o.min(c));
    let step = if end - start > 300 { ((end - start) / 60).max(1) } else { 1 };
    for t in (start..=end).step_by(step as usize) {
        let p = at(t);
        h = h.max(p);
        l = l.min(p);
    }
    let volume = (end - start + 1) as f64 * (0.6 + 0.4 * noise(start / 60 + i as i64 * 977));
    BarRecord { time: start as i32, open: o, high: h, low: l, close: c, volume: volume.max(1.0) as i64 }
}

/// The candles that begin between `from` and `to`, as they travel.
pub fn candles(symbol: &Symbol, i: usize, tf: Timeframe, from: i64, to: i64, now: i64) -> Vec<u8> {
    let mut out = Vec::new();
    let mut start = period_start(tf, from);
    while start <= to.min(now) {
        let next = tf.next(start);
        if start >= from && open(start, tf) {
            out.push(candle(symbol, i, start, now.min(next - 1)));
        }
        start = next;
    }
    write_bars(&out)
}
