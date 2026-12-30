//! What happened in a market over some weeks, for looking back and for files.

use lumenview_api::{Candle, Timeframe};
use serde::Serialize;

use crate::build::{of_breaks, of_level};
use crate::clock::{DAY, offset_at, session, week};
use crate::hours::Hours;
use crate::levels::{bounds, length, pair};
use crate::reading::Reading;
use crate::series::closed;
use crate::structure::find;
use crate::types::{Level, LevelKind, Note, SessionKind};

/// In days. The M15 candles that are kept reach about this far.
pub const LONGEST_PERIOD: u32 = 30;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Events {
    /// Since when it is complete, on the server's clock like all times here.
    /// Later than asked for if there are not enough candles. `None` without any.
    pub from: Option<i64>,
    /// Without the broker's clock there are no levels of sessions.
    pub clock: bool,
    /// Newest first.
    pub events: Vec<Note>,
}

pub(crate) struct Past<'a> {
    /// M15, H1, H4 and D1. The last candle of each may be running.
    pub lists: [(Timeframe, &'a [Candle]); 4],
    pub offset: Option<i64>,
    /// UTC.
    pub now: i64,
    /// Only since the program looks at the symbol.
    pub notes: Vec<Note>,
    pub days: u32,
    pub reading: Reading,
}

/// Each level counts until the next one of its kind takes its place, as it
/// would have been in the log on that day.
pub(crate) fn collect(p: &Past) -> Events {
    let [(_, m15), .., (_, d1)] = p.lists;
    let clock = p.offset.is_some();
    let (Some(first), Some(last)) = (m15.first(), m15.last()) else {
        return Events { from: None, clock, events: vec![] };
    };
    let from = first.time.max(last.time - i64::from(p.days.min(LONGEST_PERIOD)) * DAY);
    let mut events: Vec<Note> = p.notes.iter().filter(|n| n.time >= from).cloned().collect();
    let mut add = |levels: [Level; 2], until: i64| {
        // What went beyond a level before the first candle is not known.
        let known = levels.iter().filter(|l| l.time >= first.time);
        events.extend(known.flat_map(of_level).filter(|n| (from..until).contains(&n.time)));
    };

    for days in d1.windows(2) {
        let until = d1.iter().find(|d| d.time > days[1].time).map_or(i64::MAX, |d| d.time);
        add(pair(LevelKind::PreviousDay, days[0].high, days[0].low, days[1].time, m15, p.reading.back), until);
    }
    let weeks: Vec<&[Candle]> = d1.chunk_by(|a, b| week(a.time) == week(b.time)).collect();
    // The first one may lack its begin.
    for k in 1..weeks.len().saturating_sub(1) {
        let (high, low) = bounds(weeks[k]);
        let until = weeks.get(k + 2).map_or(i64::MAX, |w| w[0].time);
        add(pair(LevelKind::PreviousWeek, high, low, weeks[k + 1][0].time, m15, p.reading.back), until);
    }
    if let Some(offset) = p.offset {
        let kinds = [
            (SessionKind::Asia, LevelKind::Asia),
            (SessionKind::London, LevelKind::London),
            (SessionKind::NewYork, LevelKind::NewYork),
        ];
        for (kind, level) in kinds {
            let all = finished(m15, kind, offset, p.now, &p.reading.hours);
            for (k, (time, high, low)) in all.iter().enumerate() {
                add(pair(level, *high, *low, *time, m15, p.reading.back), all.get(k + 1).map_or(i64::MAX, |n| n.0));
            }
        }
    }
    for (tf, list) in p.lists {
        events.extend(of_breaks(tf, &find(closed(list), &p.reading), from));
    }
    events.sort_by_key(|n| std::cmp::Reverse(n.time));
    Events { from: Some(from), clock, events }
}

/// End, high and low of all finished sessions of a kind.
fn finished(m15: &[Candle], kind: SessionKind, offset: i64, now: i64, hours: &Hours) -> Vec<(i64, f64, f64)> {
    let (Some(first), Some(last)) = (m15.first(), m15.last()) else { return vec![] };
    let mut out = Vec::new();
    // One of the day before or after can be within as well, if it goes over midnight.
    let mut day = ((first.time - offset).div_euclid(DAY) - 1) * DAY;
    while day <= last.time - offset + DAY {
        let (from, to) = session(kind, day, hours);
        let ahead = offset_at(from, offset, now);
        let (from, to) = (from + ahead, to + ahead);
        let end = last.time + length(Timeframe::M15);
        let inside = &m15[m15.partition_point(|c| c.time < from)..m15.partition_point(|c| c.time < to)];
        if from >= first.time && !inside.is_empty() && (end > to || (end == to && last.closed)) {
            let (high, low) = bounds(inside);
            out.push((to, high, low));
        }
        day += DAY;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{HOUR, MINUTE};
    use crate::types::NoteKind;

    /// Monday, 12 January 2026.
    const MONDAY: i64 = 1_768_176_000_000;

    fn candle(time: i64, high: f64, low: f64, close: f64) -> Candle {
        Candle { time, open: close, high, low, close, tick_volume: 1, closed: true }
    }

    /// Five quiet days between 99 and 101. On `day` at `hour` one candle goes up to `high` and comes back.
    fn market(peaks: &[(i64, i64, f64)]) -> (Vec<Candle>, Vec<Candle>) {
        let mut m15: Vec<Candle> = (0..5 * 96).map(|i| candle(MONDAY + i * 15 * MINUTE, 100.5, 99.5, 100.0)).collect();
        for (day, hour, high) in peaks {
            m15[(day * 96 + hour * 4) as usize].high = *high;
        }
        let d1 = m15.chunks(96).map(|d| {
            let (high, low) = bounds(d);
            candle(d[0].time, high, low, 100.0)
        });
        let d1 = d1.collect();
        (m15, d1)
    }

    fn of(m15: &[Candle], d1: &[Candle], offset: Option<i64>, days: u32) -> Events {
        let lists = [(Timeframe::M15, m15), (Timeframe::H1, &[]), (Timeframe::H4, &[]), (Timeframe::D1, d1)];
        collect(&Past { lists, offset, now: MONDAY + 5 * DAY, notes: vec![], days, reading: Reading::USUAL })
    }

    fn swept(e: &Events, kind: LevelKind) -> Vec<(i64, f64)> {
        let all = e.events.iter().filter(|n| n.kind == NoteKind::Swept && n.level == Some(kind));
        all.map(|n| ((n.time - MONDAY) / HOUR, n.price.unwrap())).collect()
    }

    #[test]
    fn past_days_have_their_own_levels() {
        // The high of Monday is swept on Tuesday, that of Tuesday not before Thursday, when it no longer counts.
        let (m15, d1) = market(&[(0, 23, 101.0), (1, 23, 102.0), (3, 23, 103.0)]);
        let e = of(&m15, &d1, None, 30);
        assert_eq!(swept(&e, LevelKind::PreviousDay), [(3 * 24 + 23, 100.5), (24 + 23, 101.0)]);
        assert_eq!((e.from, e.clock), (Some(MONDAY), false));
        assert!(swept(&e, LevelKind::Asia).is_empty(), "no sessions without a clock");
    }

    #[test]
    fn sessions_of_all_days_count_until_the_next_one() {
        // Asia ends at 8 o'clock in January, London sweeps it on Monday and Wednesday.
        let (m15, d1) = market(&[(0, 9, 101.0), (2, 10, 101.0)]);
        let e = of(&m15, &d1, Some(0), 30);
        assert_eq!(swept(&e, LevelKind::Asia), [(2 * 24 + 10, 100.5), (9, 100.5)]);
    }

    #[test]
    fn only_the_period_that_was_asked_for() {
        let (m15, d1) = market(&[(0, 9, 101.0), (4, 10, 101.0)]);
        let e = of(&m15, &d1, Some(0), 1);
        assert_eq!(swept(&e, LevelKind::Asia), [(4 * 24 + 10, 100.5)]);
        assert_eq!(e.from, Some(m15.last().unwrap().time - DAY));
        assert_eq!(of(&[], &[], Some(0), 1), Events { from: None, clock: true, events: vec![] });
    }
}
