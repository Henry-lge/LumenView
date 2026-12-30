//! Order blocks and fair value gaps.

use lumenview_api::Candle;

use crate::structure::{Broken, Found};
use crate::types::{BreakKind, Direction, Zone, ZoneKind};

fn points(value: f64, full: f64, most: f64) -> f64 {
    if value.is_finite() { (value / full).clamp(0.0, 1.0) * most } else { 0.0 }
}

/// How often the price entered from outside after `from`.
fn touches(c: &[Candle], from: usize, top: f64, bottom: f64) -> u32 {
    let mut inside = false;
    let mut count = 0;
    for b in c.iter().skip(from) {
        let now = b.low <= top && b.high >= bottom;
        count += u32::from(now && !inside);
        inside = now;
    }
    count
}

fn untouched(touches: u32) -> f64 {
    [3.0, 1.5, 0.5].get(touches as usize).copied().unwrap_or(0.0)
}

/// The last candle against the move that broke the structure, bottom and top.
pub fn block(c: &[Candle], b: &Broken) -> (usize, f64, f64) {
    let up = b.info.direction == Direction::Up;
    let against = |i: &usize| if up { c[*i].close < c[*i].open } else { c[*i].close > c[*i].open };
    let end = (b.origin + 1).min(b.at);
    let block = (b.origin.saturating_sub(3)..=end).rev().find(against).unwrap_or(b.origin);
    let (base, start) = (&c[block], &c[b.origin]);
    if up { (block, base.low.min(start.low), base.high) } else { (block, base.low, base.high.max(start.high)) }
}

/// The last candle against each move that broke the structure. `c` and `atr`
/// belong to the closed candles of `found`.
pub fn order_blocks(c: &[Candle], atr: &[f64], found: &Found) -> Vec<Zone> {
    let mut out: Vec<Zone> = Vec::new();
    for b in found.breaks.iter().rev() {
        if out.len() >= found.reading.zones {
            break;
        }
        let up = b.info.direction == Direction::Up;
        let (base, bottom, top) = block(c, b);
        let base = &c[base];
        // A close beyond ends it.
        if c[b.at + 1..].iter().any(|k| if up { k.close < bottom } else { k.close > top }) {
            continue;
        }
        if out.iter().any(|z| z.time == base.time) {
            continue;
        }
        let touches = touches(c, b.at + 1, top, bottom);
        out.push(rated(c, atr, found, b, touches));
    }
    out
}

fn rated(c: &[Candle], atr: &[f64], found: &Found, b: &Broken, touches: u32) -> Zone {
    let up = b.info.direction == Direction::Up;
    let (base, bottom, top) = block(c, b);
    let away = if up { c[b.at].close - top } else { bottom - c[b.at].close };
    let gap = (b.origin.max(1)..=b.at).any(|i| i + 1 < c.len() && self::gap(c, atr, found, i, up).is_some());
    let strength = points(away / atr[b.at], 3.0, 3.5)
        + untouched(touches)
        + if gap { 2.0 } else { 0.0 }
        + if b.info.kind == BreakKind::Choch { 1.5 } else { 0.75 };
    zone(ZoneKind::OrderBlock, up, top, bottom, c[base].time, strength, touches)
}

/// Every block as it was at the break that made it, with that candle. What came later does not count.
pub fn blocks_formed(c: &[Candle], atr: &[f64], found: &Found) -> Vec<(usize, Zone)> {
    let mut out: Vec<(usize, Zone)> = Vec::new();
    for b in &found.breaks {
        let z = rated(&c[..=b.at], atr, found, b, 0);
        // A second break from the same candle makes no new one.
        if !out.iter().any(|(_, o)| o.time == z.time && o.direction == z.direction) {
            out.push((b.at, z));
        }
    }
    out
}

fn zone(kind: ZoneKind, up: bool, top: f64, bottom: f64, time: i64, strength: f64, touches: u32) -> Zone {
    let strength = strength.round().clamp(1.0, 10.0) as u8;
    Zone { kind, direction: Direction::of(up), top, bottom, time, strength, touches, distance: None }
}

/// The gap that candle `i` left between its neighbours, bottom and top.
pub fn gap(c: &[Candle], atr: &[f64], found: &Found, i: usize, up: bool) -> Option<(f64, f64)> {
    let (bottom, top) = if up { (c[i - 1].high, c[i + 1].low) } else { (c[i + 1].high, c[i - 1].low) };
    // NaN while the average is unknown, which is not enough either.
    (top - bottom >= found.reading.gap * atr[i]).then_some((bottom, top)).filter(|_| top > bottom)
}

/// The gaps that are still open. Of one partly filled the rest remains.
pub fn fair_value_gaps(c: &[Candle], atr: &[f64], found: &Found) -> Vec<Zone> {
    let mut out = Vec::new();
    let trend = found.breaks.last().map(|b| b.info.direction);
    for i in (1..c.len().saturating_sub(1)).rev() {
        if out.len() >= found.reading.zones {
            break;
        }
        for up in [true, false] {
            let Some((mut bottom, mut top)) = gap(c, atr, found, i, up) else { continue };
            let whole = top - bottom;
            let later = &c[i + 2..];
            if up {
                top = later.iter().fold(top, |t, k| t.min(k.low));
            } else {
                bottom = later.iter().fold(bottom, |b, k| b.max(k.high));
            }
            if top <= bottom {
                continue;
            }
            out.push(weighed(c, atr, i, (bottom, top, whole), trend, up));
        }
    }
    out.truncate(found.reading.zones);
    out
}

/// `edges`: bottom and top of what is left, and how high the gap was.
fn weighed(c: &[Candle], atr: &[f64], i: usize, edges: (f64, f64, f64), trend: Option<Direction>, up: bool) -> Zone {
    let (bottom, top, whole) = edges;
    let left = (top - bottom) / whole;
    let body = (c[i].close - c[i].open).abs() / atr[i];
    let strength = points(whole / atr[i], 1.0, 3.5)
        + points(body, 2.0, 2.0)
        + 3.0 * left
        + if trend == Some(Direction::of(up)) { 1.5 } else { 0.0 };
    zone(ZoneKind::FairValueGap, up, top, bottom, c[i].time, strength, u32::from(left < 1.0))
}

/// Every gap as it was when the candle after it closed, with that candle. What came later does not count.
pub fn gaps_formed(c: &[Candle], atr: &[f64], found: &Found) -> Vec<(usize, Zone)> {
    let mut out = Vec::new();
    for i in 1..c.len().saturating_sub(1) {
        let trend = found.breaks[..found.breaks.partition_point(|b| b.at <= i + 1)].last().map(|b| b.info.direction);
        for up in [true, false] {
            if let Some((bottom, top)) = gap(c, atr, found, i, up) {
                out.push((i + 1, weighed(c, atr, i, (bottom, top, top - bottom), trend, up)));
            }
        }
    }
    out
}
