//! Prices where stops of others are likely to rest.

use lumenview_api::{Candle, Timeframe};

use crate::clock::{DAY, session, week};
use crate::hours::Hours;
use crate::reading::Reading;
use crate::structure::Pivot;
use crate::types::{Level, LevelKind, LevelState, SessionKind, SessionRange};

pub fn length(tf: Timeframe) -> i64 {
    use Timeframe::*;
    let minutes = match tf {
        M1 => 1,
        M5 => 5,
        M15 => 15,
        M30 => 30,
        H1 => 60,
        H4 => 240,
        D1 => 1440,
        W1 => 7 * 1440,
        MN1 => 30 * 1440,
    };
    minutes * 60_000
}

/// Only closed candles decide between swept and broken.
fn level(kind: LevelKind, high: bool, price: f64, time: i64, c: &[Candle], from: usize, back: usize) -> Level {
    let beyond = |v: f64| if high { v > price } else { v < price };
    let first = (from..c.len()).find(|&i| beyond(if high { c[i].high } else { c[i].low }));
    // A swept level is lost as well once the price stays beyond it.
    let stays = |k: &[Candle]| k.iter().all(|k| k.closed && beyond(k.close));
    let broken = first.and_then(|i| c[i..].windows(back).find(|k| stays(k))).map(|k| k[0].time);
    let state = first.map_or(LevelState::Open, |i| {
        let next = &c[i..c.len().min(i + back)];
        if broken.is_some() {
            LevelState::Broken
        } else if next.iter().any(|k| k.closed && !beyond(k.close)) {
            LevelState::Swept
        } else {
            LevelState::Testing
        }
    });
    Level { kind, high, price, time, state, reached: first.map(|i| c[i].time), broken, distance: None }
}

pub(crate) fn pair(kind: LevelKind, high: f64, low: f64, time: i64, c: &[Candle], back: usize) -> [Level; 2] {
    let from = c.partition_point(|k| k.time < time);
    [level(kind, true, high, time, c, from, back), level(kind, false, low, time, c, from, back)]
}

/// The previous day and the previous week, by the broker's own daily candles.
/// `m15` tells what happened to them since.
pub fn previous(days: &[Candle], m15: &[Candle], back: usize) -> Vec<Level> {
    let mut out = Vec::new();
    if let [.., day, today] = days {
        out.extend(pair(LevelKind::PreviousDay, day.high, day.low, today.time, m15, back));
        let this = week(today.time);
        let first = days.partition_point(|d| week(d.time) < this);
        if let Some(last) = days[..first].last() {
            let from = days.partition_point(|d| week(d.time) < week(last.time));
            // A week cut off at the front would give wrong extremes.
            if from > 0 {
                let (high, low) = bounds(&days[from..first]);
                out.extend(pair(LevelKind::PreviousWeek, high, low, days[first].time, m15, back));
            }
        }
    }
    out
}

pub(crate) fn bounds(c: &[Candle]) -> (f64, f64) {
    c.iter().fold((f64::MIN, f64::MAX), |(h, l), k| (h.max(k.high), l.min(k.low)))
}

/// Highs and lows of the sessions of the last days. `offset`: how far the
/// server's clock is ahead of UTC.
pub fn sessions(m15: &[Candle], offset: i64, days: i64, hours: &Hours) -> Vec<SessionRange> {
    let Some(last) = m15.last() else { return vec![] };
    let end = last.time + length(Timeframe::M15);
    let today = (last.time - offset).div_euclid(DAY) * DAY;
    let mut out = Vec::new();
    // One of tomorrow can already run, if it begins before midnight UTC.
    for day in (-1..days).rev().map(|d| today - d * DAY) {
        for kind in [SessionKind::Asia, SessionKind::London, SessionKind::NewYork] {
            let (from, to) = session(kind, day, hours);
            let (from, to) = (from + offset, to + offset);
            let first = m15.partition_point(|c| c.time < from);
            let inside = &m15[first..m15.partition_point(|c| c.time < to)];
            // The oldest one may lack its begin.
            if inside.is_empty() || first == 0 {
                continue;
            }
            let (high, low) = bounds(inside);
            let complete = end > to || (end == to && last.closed);
            out.push(SessionRange { kind, from, to, high, low, complete });
        }
    }
    out.sort_by_key(|s| s.from);
    out
}

/// The levels that finished sessions leave behind.
pub fn of_sessions(sessions: &[SessionRange], m15: &[Candle], back: usize) -> Vec<Level> {
    let levels = sessions.iter().filter(|s| s.complete).flat_map(|s| {
        let kind = match s.kind {
            SessionKind::Asia => LevelKind::Asia,
            SessionKind::London => LevelKind::London,
            SessionKind::NewYork | SessionKind::Overlap => LevelKind::NewYork,
        };
        pair(kind, s.high, s.low, s.to, m15, back)
    });
    levels.collect()
}

/// Only the newest of each kind and side.
pub fn newest(levels: &[Level]) -> Vec<Level> {
    let later = |l: &Level, i: usize| levels[i + 1..].iter().any(|o| o.kind == l.kind && o.high == l.high);
    levels.iter().enumerate().filter(|(i, l)| !later(l, *i)).map(|(_, l)| l.clone()).collect()
}

/// Equal highs and lows, and the last swings nothing has gone beyond.
pub fn of_swings(c: &[Candle], pivots: &[Pivot], atr: f64, r: &Reading) -> Vec<Level> {
    let mut out = Vec::new();
    for high in [true, false] {
        // Newest first, those the price has not left behind long ago.
        let side: Vec<&Pivot> = pivots.iter().rev().filter(|p| p.swing.high == high).take(40).collect();
        let mut used = vec![false; side.len()];
        let mut singles = 0;
        for i in 0..side.len() {
            if used[i] {
                continue;
            }
            let base = side[i].swing.price;
            let mut group = vec![i];
            for k in i + 1..side.len() {
                if !used[k] && (side[k].swing.price - base).abs() <= r.equal * atr {
                    group.push(k);
                }
            }
            let outer = |a: f64, b: f64| if high { a.max(b) } else { a.min(b) };
            let price = group.iter().fold(base, |v, &k| outer(v, side[k].swing.price));
            let oldest = side[group[group.len() - 1]].at;
            // Between equal highs nothing may have gone through them.
            let limit = if high { price + r.equal * atr } else { price - r.equal * atr };
            let clean = c[oldest..=side[i].at].iter().all(|k| if high { k.high <= limit } else { k.low >= limit });
            let kind = if group.len() > 1 && clean { LevelKind::Equal } else { LevelKind::Swing };
            let price = if kind == LevelKind::Equal { price } else { base };
            let found = level(kind, high, price, side[i].swing.time, c, side[i].at + 1, r.back);
            let recent = found.reached.is_some_and(|r| c.len() - c.partition_point(|k| k.time < r) <= 20);
            match kind {
                LevelKind::Equal => {
                    group.iter().for_each(|&k| used[k] = true);
                    if found.state == LevelState::Open || recent {
                        out.push(found);
                    }
                }
                _ if found.state == LevelState::Open && singles < r.swings => {
                    singles += 1;
                    out.push(found);
                }
                _ => {}
            }
        }
    }
    out
}

/// The level that was swept last, and the candle that went beyond it. With
/// `days` the high and low of the day before count, as far as `c` has all of it.
pub fn swept(c: &[Candle], pivots: &[Pivot], atr: f64, days: bool, r: &Reading) -> Option<(Level, usize)> {
    let mut all = Vec::new();
    if days && let Some(newest) = c.last() {
        let start = |k: &Candle| k.time.div_euclid(DAY) * DAY;
        let today = c.partition_point(|k| k.time < start(newest));
        let from = c[..today].last().map_or(0, |k| c.partition_point(|o| o.time < start(k)));
        // Without a candle before it, the day may be cut off.
        if from > 0 {
            let high = c[from..today].iter().fold(f64::MIN, |v, k| v.max(k.high));
            let low = c[from..today].iter().fold(f64::MAX, |v, k| v.min(k.low));
            all.extend(pair(LevelKind::PreviousDay, high, low, start(newest), c, r.back));
        }
    }
    all.extend(of_swings(c, pivots, atr, r).into_iter().filter(|l| l.kind == LevelKind::Equal));
    for p in pivots.iter().rev().take(40) {
        all.push(level(LevelKind::Swing, p.swing.high, p.swing.price, p.swing.time, c, p.at + 1, r.back));
    }
    let found = all.into_iter().filter(|l| l.state == LevelState::Swept).filter_map(|l| {
        let reached = l.reached?;
        Some((l, c.partition_point(|k| k.time < reached)))
    });
    // Of several by one candle, the first kind says the most.
    found.reduce(|best, next| if next.1 > best.1 { next } else { best })
}
