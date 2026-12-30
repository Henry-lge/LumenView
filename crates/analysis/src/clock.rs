//! Trading sessions on the broker's clock.
//!
//! Candles carry the broker's wall time as if it were UTC, and only today's
//! distance to UTC is known. Sessions are therefore an hour off beyond the
//! last change of the clocks, which nothing here looks back to for long.

use crate::hours::{Hours, Span};
use crate::types::{SessionKind, SessionTime};

pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 60 * MINUTE;
pub const DAY: i64 = 24 * HOUR;

/// 0 is Sunday.
pub fn weekday(t: i64) -> i64 {
    (t.div_euclid(DAY) + 4).rem_euclid(7)
}

/// Weeks begin on Sunday: candles of a Sunday evening belong to the new one.
pub fn week(t: i64) -> i64 {
    (t.div_euclid(DAY) + 4).div_euclid(7)
}

/// Year, month from 1, day from 1.
fn civil(t: i64) -> (i64, i64, i64) {
    // Days since 0000-03-01, see Howard Hinnant's `civil_from_days`.
    let z = t.div_euclid(DAY) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

/// From 1.
pub fn month(t: i64) -> i64 {
    civil(t).1
}

/// The day of the month of a Sunday near `t`: the first one on or after `from`.
fn sunday_from(t: i64, day: i64, from: i64) -> i64 {
    from + (7 - weekday(t + (from - day) * DAY)) % 7
}

/// Whether Europe has summer time, at a UTC time.
fn europe_summer(t: i64) -> bool {
    let (_, month, day) = civil(t);
    let changed = || t.rem_euclid(DAY) + day * DAY >= sunday_from(t, day, 25) * DAY + HOUR;
    match month {
        3 => changed(),
        10 => !changed(),
        m => (4..=9).contains(&m),
    }
}

/// Whether New York has summer time, at a UTC time.
fn america_summer(t: i64) -> bool {
    let (_, month, day) = civil(t);
    let now = t.rem_euclid(DAY) + day * DAY;
    match month {
        3 => now >= sunday_from(t, day, 8) * DAY + 7 * HOUR,
        11 => now < sunday_from(t, day, 1) * DAY + 6 * HOUR,
        m => (4..=10).contains(&m),
    }
}

/// How far New York's clock is ahead of UTC, always below 0.
pub fn new_york(utc: i64) -> i64 {
    if america_summer(utc) { -4 * HOUR } else { -5 * HOUR }
}

/// Whether the server's day ends at 17 o'clock in New York, as most do. Then
/// its clock changes together with the one there, so that the distance to UTC
/// is also known for the past. `offset` is the distance at `now`.
pub fn follows_new_york(now: i64, offset: i64) -> bool {
    offset - new_york(now) == 7 * HOUR
}

/// A UTC time on the server's clock.
pub fn on_server(utc: i64, now: i64, offset: i64) -> i64 {
    utc + offset_at(utc, offset, now)
}

/// How far the server's clock was ahead of UTC at a UTC time, if it is ahead by
/// `offset` at `now`. Most servers change their clocks with New York, so that
/// the day ends there at 17 o'clock.
pub fn offset_at(utc: i64, offset: i64, now: i64) -> i64 {
    if follows_new_york(now, offset) { new_york(utc) + 7 * HOUR } else { offset }
}

/// The way back: a time on the server's clock in UTC.
pub fn to_utc(server: i64, now: i64, offset: i64) -> i64 {
    if !follows_new_york(now, offset) {
        return server - offset;
    }
    // Six hours lie between the two that New York can be behind, close enough to know which one it is.
    let near = server - 7 * HOUR + 4 * HOUR + HOUR / 2;
    server - 7 * HOUR - new_york(near)
}

/// Begin and end of a session in UTC, for the day `day` that begins at midnight
/// UTC and has the same date there. The end can be on the next day. The overlap
/// is empty if London and New York are never open together.
pub fn session(kind: SessionKind, day: i64, hours: &Hours) -> (i64, i64) {
    let noon = day + 12 * HOUR;
    let after = |from: i64, to: i64| if to > from { to } else { to + DAY };
    let span = |s: Span, ahead: i64| {
        let (from, to) = (s.from * MINUTE, s.to * MINUTE);
        (day + from - ahead, day + after(from, to) - ahead)
    };
    let london = || span(hours.london, if europe_summer(noon) { HOUR } else { 0 });
    match kind {
        SessionKind::Asia => {
            let from = day + hours.asia.from * MINUTE;
            let to = hours.asia.to.map_or_else(|| london().0, |to| day + to * MINUTE);
            // London may open before midnight UTC.
            (from, from + (to - from - 1).rem_euclid(DAY) + 1)
        }
        SessionKind::London => london(),
        SessionKind::NewYork => span(hours.new_york, new_york(noon)),
        SessionKind::Overlap => {
            let (from, to) = london();
            let shared = |d: i64| {
                let (a, b) = session(SessionKind::NewYork, day + d * DAY, hours);
                (a.max(from), b.min(to))
            };
            [0, -1, 1].map(shared).into_iter().find(|(a, b)| a < b).unwrap_or((from, from))
        }
    }
}

/// The days from which a session can still run or already run in the day `day`.
fn around(day: i64) -> impl Iterator<Item = i64> {
    (-2..=1).map(move |d| day + d * DAY)
}

/// Which of Asia, London and New York are open at a UTC time, none at weekends.
pub fn open_at(utc: i64, hours: &Hours) -> Vec<SessionKind> {
    if closed(utc) {
        return vec![];
    }
    let day = utc - utc.rem_euclid(DAY);
    let open = |kind: &SessionKind| {
        around(day).any(|d| {
            let (from, to) = session(*kind, d, hours);
            (from..to).contains(&utc)
        })
    };
    [SessionKind::Asia, SessionKind::London, SessionKind::NewYork].into_iter().filter(open).collect()
}

/// The one session that counts at a UTC time, if several are open the later ones before Asia.
pub fn session_at(utc: i64, hours: &Hours) -> Option<SessionKind> {
    let open = open_at(utc, hours);
    match (open.contains(&SessionKind::London), open.contains(&SessionKind::NewYork)) {
        (true, true) => Some(SessionKind::Overlap),
        _ => open.last().copied(),
    }
}

/// The sessions of the server's day at a UTC time, on its clock and cut at midnight.
pub fn sessions_of_day(utc: i64, offset: i64, hours: &Hours) -> Vec<SessionTime> {
    let from = (utc + offset).div_euclid(DAY) * DAY;
    let first = (from - offset).div_euclid(DAY) * DAY;
    let mut all = Vec::new();
    for day in around(first).chain([first + 2 * DAY]) {
        for kind in [SessionKind::Asia, SessionKind::London, SessionKind::NewYork] {
            let (a, b) = session(kind, day, hours);
            let (start, end) = ((a + offset).max(from), (b + offset).min(from + DAY));
            // One that begins before the market opens on Sunday still counts from there on.
            if start < end && !(closed(start - offset) && closed(end - offset - 1)) {
                all.push(SessionTime { kind, from: start, to: end });
            }
        }
    }
    all.sort_by_key(|s| s.from);
    all
}

/// Whether currencies rest: from Friday to Sunday, 17 o'clock in New York.
pub fn closed(utc: i64) -> bool {
    let end = if america_summer(utc) { 21 } else { 22 } * HOUR;
    let time = utc.rem_euclid(DAY);
    match weekday(utc) {
        5 => time >= end,
        6 => true,
        0 => time < end,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hours::Asia as AsiaHours;

    /// 2026-01-01, a Thursday.
    const Y2026: i64 = 1_767_225_600_000;

    fn at(day_of_year: i64, hour: i64) -> i64 {
        Y2026 + (day_of_year - 1) * DAY + hour * HOUR
    }

    #[test]
    fn calendar() {
        assert_eq!(civil(Y2026), (2026, 1, 1));
        assert_eq!(civil(at(60, 23)), (2026, 3, 1));
        assert_eq!(civil(at(365, 0)), (2026, 12, 31));
        assert_eq!(weekday(Y2026), 4);
        assert_eq!(week(at(4, 0)), week(at(10, 0)), "Sunday to Saturday");
        assert_ne!(week(at(3, 0)), week(at(4, 0)));
    }

    #[test]
    fn summer_time() {
        // Europe 2026: 29 March (day 88) to 25 October (day 298), 1:00 UTC.
        assert!(!europe_summer(at(88, 0)) && europe_summer(at(88, 1)));
        assert!(europe_summer(at(298, 0)) && !europe_summer(at(298, 1)));
        // New York 2026: 8 March (day 67) 7:00 UTC to 1 November (day 305) 6:00 UTC.
        assert!(!america_summer(at(67, 6)) && america_summer(at(67, 7)));
        assert!(america_summer(at(305, 5)) && !america_summer(at(305, 6)));
    }

    #[test]
    fn server_clock_of_the_past() {
        let (winter, summer) = (at(13, 12), at(200, 12));
        assert_eq!(on_server(winter, summer, 3 * HOUR), winter + 2 * HOUR, "New York plus 7");
        assert_eq!(on_server(winter, summer, HOUR), winter + HOUR, "nothing else is known");
        for (utc, offset) in [(winter, 3 * HOUR), (summer, 3 * HOUR), (winter, HOUR)] {
            assert_eq!(to_utc(on_server(utc, summer, offset), summer, offset), utc);
        }
    }

    #[test]
    fn servers_change_their_clocks_with_new_york() {
        let (winter, summer) = (at(13, 0), at(180, 0));
        assert_eq!(offset_at(winter, 3 * HOUR, summer), 2 * HOUR);
        assert_eq!(offset_at(summer, 2 * HOUR, winter), 3 * HOUR);
        assert_eq!(offset_at(winter, 0, summer), 0, "one on UTC never changes");
    }

    #[test]
    fn sessions() {
        use SessionKind::*;
        // Tuesday, 13 January.
        let all = [3, 8, 12, 13, 16, 17, 21, 22].map(|h| session_at(at(13, h), &Hours::USUAL));
        assert_eq!(
            all,
            [Some(Asia), Some(London), Some(London), Some(Overlap), Some(Overlap), Some(NewYork), Some(NewYork), None]
        );
        // Between the two changes in March New York is an hour closer.
        assert_eq!(session(NewYork, at(75, 0), &Hours::USUAL).0, at(75, 12));
        assert_eq!(session(London, at(75, 0), &Hours::USUAL).0, at(75, 8));
        assert_eq!(session_at(at(17, 12), &Hours::USUAL), None, "Saturday");
        // In summer Asia still begins at midnight UTC and ends with London's open.
        assert_eq!(session(Asia, at(200, 0), &Hours::USUAL), (at(200, 0), at(200, 7)));
        assert_eq!(session(Overlap, at(200, 0), &Hours::USUAL), (at(200, 12), at(200, 16)));
        // At UTC+2 New York ends exactly at midnight, further east it is cut.
        let day = |offset| -> Vec<_> {
            let all = sessions_of_day(at(13, 12), offset * HOUR, &Hours::USUAL);
            all.iter().map(|s| (s.kind, (s.from - at(13, 0)) / HOUR, (s.to - at(13, 0)) / HOUR)).collect()
        };
        assert_eq!(day(2), [(Asia, 2, 10), (London, 10, 19), (NewYork, 15, 24)]);
        assert_eq!(day(4), [(NewYork, 0, 2), (Asia, 4, 12), (London, 12, 21), (NewYork, 17, 24)]);
        assert_eq!(sessions_of_day(at(17, 12), 0, &Hours::USUAL), [], "Saturday");
        assert!(closed(at(16, 22)) && !closed(at(16, 21)) && !closed(at(18, 22)));
    }

    #[test]
    fn own_hours() {
        use SessionKind::*;
        let span = |from: i64, to: i64| Span { from: from * 60, to: to * 60 };
        // New York from 22 to 6 o'clock there, which is 3 to 11 UTC of the next day in January.
        let own = Hours { new_york: span(22, 6), ..Hours::USUAL };
        let at_hours = |h: &[i64], own: &Hours| h.iter().map(|h| session_at(at(14, *h), own)).collect::<Vec<_>>();
        assert_eq!(
            at_hours(&[2, 3, 7, 8, 10, 11, 16, 17], &own),
            [Some(Asia), Some(NewYork), Some(NewYork), Some(Overlap), Some(Overlap), Some(London), Some(London), None]
        );
        assert_eq!(session(Overlap, at(14, 0), &own), (at(14, 8), at(14, 11)), "with New York of the evening before");
        let day: Vec<_> = sessions_of_day(at(14, 12), 0, &own).iter().map(|s| (s.kind, s.from, s.to)).collect();
        assert_eq!(
            day,
            [(Asia, at(14, 0), at(14, 8)), (NewYork, at(14, 3), at(14, 11)), (London, at(14, 8), at(14, 17))]
        );
        // Never open together.
        let own = Hours { london: span(2, 5), ..Hours::USUAL };
        let (from, to) = session(Overlap, at(14, 0), &own);
        assert_eq!(from, to);
        // Asia from the evening before until London opens, or as long as wanted.
        let own = Hours { asia: AsiaHours { from: 23 * 60, to: None }, ..Hours::USUAL };
        assert_eq!(session(Asia, at(13, 0), &own), (at(13, 23), at(14, 8)));
        assert_eq!(at_hours(&[3, 7, 8, 22, 23], &own), [Some(Asia), Some(Asia), Some(London), None, Some(Asia)]);
        let own = Hours { asia: AsiaHours { from: 60, to: Some(5 * 60) }, ..Hours::USUAL };
        assert_eq!(at_hours(&[0, 1, 4, 5], &own), [None, Some(Asia), Some(Asia), None]);
        // In summer midnight in London is still the day before in UTC.
        let own = Hours { london: span(0, 9), ..Hours::USUAL };
        assert_eq!(session(London, at(200, 0), &own), (at(199, 23), at(200, 8)));
        assert_eq!(session_at(at(200, 23), &own), Some(London));
    }

    #[test]
    fn sessions_around_the_weekend() {
        use SessionKind::*;
        // Asia from 21 UTC, an hour before the market opens on Sunday, 18 January.
        let own = Hours { asia: AsiaHours { from: 21 * 60, to: None }, ..Hours::USUAL };
        let asia = |utc: i64| -> Vec<_> {
            let all = sessions_of_day(utc, 2 * HOUR, &own);
            all.iter().filter(|s| s.kind == Asia).map(|s| (s.from - at(19, 0), s.to - at(19, 0))).collect()
        };
        assert_eq!(session_at(at(19, 3), &own), Some(Asia));
        assert_eq!(asia(at(19, 3)), [(0, 10 * HOUR), (23 * HOUR, DAY)], "on the server's clock");
        assert_eq!(asia(at(18, 12)), [], "nothing is traded on Sunday before 22 UTC");
        // Several can be open together.
        let own = Hours { asia: AsiaHours { from: 0, to: Some(14 * 60) }, ..Hours::USUAL };
        assert_eq!(open_at(at(14, 9), &own), [Asia, London]);
        assert_eq!(open_at(at(14, 13), &own), [Asia, London, NewYork]);
        assert_eq!(session_at(at(14, 9), &own), Some(London));
        assert_eq!(open_at(at(17, 12), &own), []);
    }
}
