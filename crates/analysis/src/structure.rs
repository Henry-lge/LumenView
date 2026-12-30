//! Swings, breaks of structure and the current range, from closed candles.

use lumenview_api::Candle;

use crate::reading::Reading;
use crate::types::{Break, BreakKind, Direction, StructureState, Swing, SwingLabel};

#[derive(Debug, Clone, Copy)]
pub struct Pivot {
    pub at: usize,
    pub swing: Swing,
}

#[derive(Debug, Clone, Copy)]
pub struct Broken {
    pub at: usize,
    /// The extreme the move began from.
    pub origin: usize,
    pub info: Break,
}

#[derive(Debug, Default)]
pub struct Found {
    /// What it was made with. What is built upon it has to use the same.
    pub reading: Reading,
    pub pivots: Vec<Pivot>,
    pub breaks: Vec<Broken>,
    pub state: Option<StructureState>,
    /// The candle with the low and the one with the high.
    pub range: Option<(usize, usize)>,
}

fn pivot(c: &[Candle], j: usize, wing: usize, high: bool) -> bool {
    let v = |i: usize| if high { c[i].high } else { -c[i].low };
    // Of equal neighbours the last one counts.
    (j - wing..j).all(|i| v(i) <= v(j)) && (j + 1..=j + wing).all(|i| v(i) < v(j))
}

/// The candle with the highest high or the lowest low.
fn extreme(c: &[Candle], from: usize, to: usize, high: bool) -> usize {
    let v = |i: usize| if high { c[i].high } else { -c[i].low };
    (from..=to).fold(from, |best, i| if v(i) > v(best) { i } else { best })
}

/// `c` holds closed candles only, so nothing found ever disappears again.
pub fn find(c: &[Candle], reading: &Reading) -> Found {
    let mut out = Found { reading: *reading, ..Found::default() };
    let wing = reading.wing;
    let mut up: Option<bool> = None;
    // The candles whose high or low has to break next.
    let (mut above, mut below): (Option<usize>, Option<usize>) = (None, None);
    for i in 0..c.len() {
        let broke = if above.is_some_and(|a| c[i].close > c[a].high) {
            above.map(|a| (true, a))
        } else if below.is_some_and(|b| c[i].close < c[b].low) {
            below.map(|b| (false, b))
        } else {
            None
        };
        if let Some((rises, level)) = broke {
            let kind = if up == Some(!rises) { BreakKind::Choch } else { BreakKind::Bos };
            let origin = extreme(c, level, i, !rises);
            let price = if rises { c[level].high } else { c[level].low };
            let direction = Direction::of(rises);
            let info = Break { kind, direction, price, time: c[i].time, from: c[level].time };
            out.breaks.push(Broken { at: i, origin, info });
            up = Some(rises);
            (above, below) = if rises { (None, Some(origin)) } else { (Some(origin), None) };
        }
        if i < 2 * wing {
            continue;
        }
        let j = i - wing;
        for high in [true, false] {
            if !pivot(c, j, wing, high) {
                continue;
            }
            let price = if high { c[j].high } else { c[j].low };
            let label =
                out.pivots.iter().rev().find(|p| p.swing.high == high).map(|p| match (price > p.swing.price, high) {
                    (true, true) => SwingLabel::Hh,
                    (true, false) => SwingLabel::Hl,
                    (false, true) => SwingLabel::Lh,
                    (false, false) => SwingLabel::Ll,
                });
            out.pivots.push(Pivot { at: j, swing: Swing { time: c[j].time, price, high, label } });
            let side = if high { &mut above } else { &mut below };
            match up {
                None => *side = Some(j),
                // Behind the trend the origin of its last move stays the level.
                Some(up) if up != high => {}
                Some(_) if out.breaks.last().is_some_and(|b| j < b.at) => {}
                Some(_) => {
                    let beats = side.is_none_or(|s| if high { c[j].high >= c[s].high } else { c[j].low <= c[s].low });
                    if beats {
                        *side = Some(j);
                    }
                }
            }
        }
    }
    if let (Some(up), Some(last)) = (up, out.breaks.last()) {
        let end = c.len() - 1;
        let far = extreme(c, last.origin, end, up);
        out.range = Some(if up { (last.origin, far) } else { (far, last.origin) });
        out.state = Some(if end - last.at > reading.quiet && !progresses(&out.pivots, up) {
            StructureState::Ranging
        } else if up {
            StructureState::Bullish
        } else {
            StructureState::Bearish
        });
    }
    out
}

/// Direction, low and high of the move as they were known when each candle
/// closed. `None` without a trend. The last one is what [`find`] tells.
pub fn ranges_at(c: &[Candle], found: &Found) -> Vec<Option<(bool, f64, f64)>> {
    let mut out = vec![None; c.len()];
    for (k, b) in found.breaks.iter().enumerate() {
        let up = b.info.direction == Direction::Up;
        let outer = |i: usize| if up { c[i].high } else { c[i].low };
        let origin = if up { c[b.origin].low } else { c[b.origin].high };
        let mut far = (b.origin..b.at).map(outer).fold(outer(b.at), |a, v| if up { a.max(v) } else { a.min(v) });
        let end = found.breaks.get(k + 1).map_or(c.len(), |next| next.at);
        for (i, slot) in out.iter_mut().enumerate().take(end).skip(b.at) {
            far = if up { far.max(outer(i)) } else { far.min(outer(i)) };
            let known = found.pivots.partition_point(|p| p.at + found.reading.wing <= i);
            let ranging = i - b.at > found.reading.quiet && !progresses(&found.pivots[..known], up);
            *slot = (!ranging).then_some(if up { (up, origin, far) } else { (up, far, origin) });
        }
    }
    out
}

/// Whether the last two highs and lows both move in the direction.
fn progresses(pivots: &[Pivot], up: bool) -> bool {
    [true, false].into_iter().all(|high| {
        let mut last = pivots.iter().rev().filter(|p| p.swing.high == high).map(|p| p.swing.price);
        matches!((last.next(), last.next()), (Some(b), Some(a)) if if up { b > a } else { b < a })
    })
}

/// The last two swings on one side, older first.
pub fn last_two(pivots: &[Pivot], high: bool) -> Option<(Pivot, Pivot)> {
    let mut last = pivots.iter().rev().filter(|p| p.swing.high == high);
    let b = *last.next()?;
    Some((*last.next()?, b))
}

/// Up: the price made a lower low but `value` did not. Down: the reverse. The
/// newer of the two swings must be among the last `fresh` candles.
pub fn divergence(
    pivots: &[Pivot],
    len: usize,
    fresh: usize,
    differs: impl Fn(usize, usize, bool) -> bool,
) -> Option<Direction> {
    let found = [true, false].into_iter().filter_map(|high| {
        let (a, b) = last_two(pivots, high)?;
        let beyond = if high { b.swing.price > a.swing.price } else { b.swing.price < a.swing.price };
        (beyond && len - b.at <= fresh && differs(a.at, b.at, high)).then_some((b.at, high))
    });
    found.max_by_key(|f| f.0).map(|(_, high)| Direction::of(!high))
}
