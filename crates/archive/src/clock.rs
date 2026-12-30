//! The clock of a broker against UTC and Central European Time.
//!
//! Ticks and candles carry the broker's wall time as if it were UTC. How far
//! that was ahead is only certain for times when this program was connected.

use serde::{Deserialize, Serialize};

use crate::block::Span;

pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 60 * MINUTE;
pub const DAY: i64 = 24 * HOUR;
/// Without a change in between, a measured offset also holds in a pause as long as this.
const PAUSE: i64 = 4 * DAY;

/// A UTC time while the broker's clock was so far ahead, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    from: i64,
    to: i64,
    ahead: i64,
}

/// When clocks change to summer time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Rule {
    Never,
    Europe,
    America,
}

/// A time on all clocks. `certain`: the offset was measured then. Otherwise it
/// follows from the summer time that fits all measurements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Moment {
    pub broker: i64,
    pub utc: i64,
    /// Central European (Summer) Time as if it were UTC.
    pub cet: i64,
    pub certain: bool,
}

/// What is known about the clock of one broker.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    seen: Vec<Seen>,
}

impl Clock {
    /// Tells whether something new was learnt that is worth storing.
    pub(crate) fn measured(&mut self, utc: i64, ahead: i64) -> bool {
        if let Some(last) = self.seen.last_mut() {
            // The program is told now and then. A computer whose clock was set back tells nothing.
            if utc < last.to {
                return false;
            }
            if last.ahead == ahead && utc - last.to < PAUSE {
                last.to = utc;
                return false;
            }
        }
        self.seen.push(Seen { from: utc, to: utc, ahead });
        true
    }

    /// The change of clocks that explains all measurements, and the offset in
    /// winter. Of several the usual one of brokers: they keep the distance to
    /// New York, so that their day ends with its session.
    fn rule(&self) -> Option<(Rule, i64)> {
        [Rule::America, Rule::Europe, Rule::Never].into_iter().find_map(|rule| {
            let winter = |s: &Seen, at| s.ahead - summer(rule, at);
            let first = self.seen.last().map(|s| winter(s, s.to))?;
            self.seen.iter().all(|s| winter(s, s.from) == first && winter(s, s.to) == first).then_some((rule, first))
        })
    }

    /// `None` as long as nothing was ever measured.
    pub fn at_utc(&self, utc: i64) -> Option<Moment> {
        let seen = self.seen.iter().find(|s| (s.from..=s.to).contains(&utc));
        let ahead = match seen {
            Some(s) => s.ahead,
            None => match self.rule() {
                Some((rule, winter)) => winter + summer(rule, utc),
                // Nothing fits, for example after a broker moved its server.
                None => self.seen.iter().min_by_key(|s| (s.from - utc).max(utc - s.to))?.ahead,
            },
        };
        let cet = utc + HOUR + summer(Rule::Europe, utc);
        Some(Moment { broker: utc + ahead, utc, cet, certain: seen.is_some() })
    }

    /// How far it was ahead at the latest measurement, if that is not older than `since`.
    pub fn latest(&self, since: i64) -> Option<i64> {
        self.seen.last().filter(|s| s.to >= since).map(|s| s.ahead)
    }

    pub fn at_broker(&self, broker: i64) -> Option<Moment> {
        // The offset belongs to a UTC time, so guess it and look again.
        let mut utc = broker - self.at_utc(broker)?.broker + broker;
        for _ in 0..2 {
            let m = self.at_utc(utc)?;
            if m.broker == broker {
                return Some(m);
            }
            utc += broker - m.broker;
        }
        // An hour that the clock skipped, or one that it had twice.
        let m = self.at_utc(utc)?;
        Some(Moment { broker, certain: false, ..m })
    }

    /// Whether any offset was ever measured, and which summer time fits.
    pub fn summer(&self) -> Option<Rule> {
        self.rule().map(|r| r.0)
    }
}

/// How far summer time is ahead at a UTC time.
fn summer(rule: Rule, utc: i64) -> i64 {
    let (_, month, day) = date(utc);
    let now = utc.rem_euclid(DAY) + day * DAY;
    // The first Sunday from this day of the month on.
    let sunday = |from: i64| from + (7 - weekday(utc + (from - day) * DAY)) % 7;
    let on = match (rule, month) {
        (Rule::Never, _) => false,
        (Rule::Europe, 3) => now >= sunday(25) * DAY + HOUR,
        (Rule::Europe, 10) => now < sunday(25) * DAY + HOUR,
        (Rule::Europe, m) => (4..=9).contains(&m),
        (Rule::America, 3) => now >= sunday(8) * DAY + 7 * HOUR,
        (Rule::America, 11) => now < sunday(1) * DAY + 6 * HOUR,
        (Rule::America, m) => (4..=10).contains(&m),
    };
    if on { HOUR } else { 0 }
}

/// 0 is Sunday.
pub(crate) fn weekday(t: i64) -> i64 {
    (t.div_euclid(DAY) + 4).rem_euclid(7)
}

/// Year, month from 1, day from 1.
pub(crate) fn date(t: i64) -> (i64, i64, i64) {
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

/// Joins what touches, ascending.
pub(crate) fn union(mut all: Vec<Span>) -> Vec<Span> {
    all.retain(|s| s.0 < s.1);
    all.sort_unstable();
    let mut out: Vec<Span> = Vec::new();
    for s in all {
        match out.last_mut() {
            Some(last) if s.0 <= last.1 => last.1 = last.1.max(s.1),
            _ => out.push(s),
        }
    }
    out
}

/// What of `whole` is in none of `known`, which are a [`union`].
pub(crate) fn without(whole: Span, known: &[Span]) -> Vec<Span> {
    let mut out = Vec::new();
    let mut at = whole.0;
    for k in known.iter().filter(|k| k.1 > whole.0 && k.0 < whole.1) {
        if k.0 > at {
            out.push((at, k.0));
        }
        at = at.max(k.1);
    }
    if at < whole.1 {
        out.push((at, whole.1));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-01-01.
    const Y2026: i64 = 1_767_225_600_000;

    fn at(day_of_year: i64, hour: i64) -> i64 {
        Y2026 + (day_of_year - 1) * DAY + hour * HOUR
    }

    fn clock(seen: &[(i64, i64, i64)]) -> Clock {
        let mut c = Clock::default();
        for &(from, to, hours) in seen {
            assert!(c.measured(from, hours * HOUR));
            assert!(!c.measured(to, hours * HOUR));
        }
        c
    }

    #[test]
    fn measured_times_are_certain() {
        let c = clock(&[(at(10, 0), at(12, 0), 2)]);
        let m = c.at_utc(at(11, 5)).unwrap();
        assert_eq!(m, Moment { broker: at(11, 7), utc: at(11, 5), cet: at(11, 6), certain: true });
        assert_eq!(c.at_broker(at(11, 7)), Some(m));
        assert!(!c.at_utc(at(20, 0)).unwrap().certain);
        assert_eq!(Clock::default().at_utc(at(1, 0)), None);
    }

    #[test]
    fn other_times_follow_the_summer_time_that_fits() {
        // 20 March: New York has summer time already (8 March), Europe not yet (29 March).
        let ahead = |c: &Clock, t| (c.at_utc(t).unwrap().broker - t) / HOUR;
        let new_york = clock(&[(at(10, 0), at(12, 0), 2)]);
        assert_eq!(
            (new_york.summer(), ahead(&new_york, at(79, 12)), ahead(&new_york, at(180, 0))),
            (Some(Rule::America), 3, 3)
        );
        let europe = clock(&[(at(78, 0), at(80, 0), 2), (at(180, 0), at(181, 0), 3)]);
        assert_eq!((europe.summer(), ahead(&europe, at(90, 0)), ahead(&europe, at(1, 0))), (Some(Rule::Europe), 3, 2));
        let never = clock(&[(at(10, 0), at(11, 0), 3), (at(180, 0), at(181, 0), 3)]);
        assert_eq!((never.summer(), ahead(&never, at(100, 0))), (Some(Rule::Never), 3));
        // Moved from one zone to another: the nearest measurement counts.
        let moved = clock(&[(at(10, 0), at(11, 0), 0), (at(20, 0), at(21, 0), 5)]);
        assert_eq!((moved.summer(), ahead(&moved, at(12, 0)), ahead(&moved, at(19, 0))), (None, 0, 5));
    }

    #[test]
    fn around_the_change_both_ways_agree() {
        let c = clock(&[(at(10, 0), at(12, 0), 2)]);
        for h in 0..24 * 365 {
            let m = c.at_utc(at(1, h)).unwrap();
            let back = c.at_broker(m.broker).unwrap();
            // One hour in autumn exists twice.
            assert!((back.utc - m.utc).abs() <= HOUR, "{h}");
            assert!(back.utc == m.utc || h.abs_diff(24 * 304 + 6) <= 1, "{h}");
        }
        // 8 March, 9:30 on the broker's clock never was.
        let skipped = c.at_broker(at(67, 9) + 30 * MINUTE).unwrap();
        assert!(!skipped.certain && skipped.broker == at(67, 9) + 30 * MINUTE);
    }

    #[test]
    fn a_pause_is_not_certain() {
        let mut c = clock(&[(at(10, 0), at(12, 0), 2)]);
        assert!(!c.measured(at(14, 0), 2 * HOUR), "a weekend");
        assert!(c.at_utc(at(13, 0)).unwrap().certain);
        assert!(!c.measured(at(13, 0), 5 * HOUR), "set back");
        assert!(c.measured(at(40, 0), 2 * HOUR));
        assert!(!c.at_utc(at(30, 0)).unwrap().certain);
    }

    #[test]
    fn spans() {
        assert_eq!(union(vec![(5, 7), (1, 3), (3, 4), (6, 9), (2, 2)]), [(1, 4), (5, 9)]);
        assert_eq!(without((0, 10), &[(1, 4), (5, 9)]), [(0, 1), (4, 5), (9, 10)]);
        assert_eq!(without((2, 8), &[(1, 4), (5, 9)]), [(4, 5)]);
        assert_eq!(without((2, 3), &[(1, 4)]), []);
        assert_eq!(date(at(60, 23)), (2026, 3, 1));
    }
}
