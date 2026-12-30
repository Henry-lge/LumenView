//! Where a day of the rules begins, on the clock that the user chose.

use serde::{Deserialize, Serialize};

pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 60 * MINUTE;
pub const DAY: i64 = 24 * HOUR;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Zone {
    /// The clock of the broker's server, as in the charts.
    Broker,
    Utc,
    London,
    Berlin,
    NewYork,
}

/// The moment at which a new day of the rules begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reset {
    /// After midnight.
    pub minutes: u32,
    pub zone: Zone,
}

/// Most servers change their clocks with New York, so that their day ends when
/// it is 17 o'clock there.
const AHEAD_OF_NEW_YORK: i64 = 7 * HOUR;

/// What is known about the broker's clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    /// Unix milliseconds, UTC.
    pub now: i64,
    /// How far the server is ahead of UTC now.
    pub offset: i64,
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

/// Milliseconds since the begin of the first Sunday on or after the day `from`
/// of this month, negative before.
fn since_sunday(t: i64, from: i64) -> i64 {
    let (_, _, day) = civil(t);
    let weekday = (t.div_euclid(DAY) + 4 + from - day).rem_euclid(7);
    let sunday = from + (7 - weekday) % 7;
    (day - sunday) * DAY + t.rem_euclid(DAY)
}

fn europe_summer(t: i64) -> bool {
    match civil(t).1 {
        3 => since_sunday(t, 25) >= HOUR,
        10 => since_sunday(t, 25) < HOUR,
        m => (4..=9).contains(&m),
    }
}

fn new_york(t: i64) -> i64 {
    let summer = match civil(t).1 {
        3 => since_sunday(t, 8) >= 7 * HOUR,
        11 => since_sunday(t, 1) < 6 * HOUR,
        m => (4..=10).contains(&m),
    };
    if summer { -4 * HOUR } else { -5 * HOUR }
}

impl Clock {
    /// From an offset that was seen at another time, perhaps before the clocks
    /// were changed.
    pub fn remembered(offset: i64, seen: i64, now: i64) -> Self {
        let then = Self { now: seen, offset };
        Self { now, offset: then.broker(now) }
    }

    /// How far the server was ahead of UTC at a time in UTC. Only the present
    /// distance is certain.
    fn broker(self, utc: i64) -> i64 {
        if self.offset - new_york(self.now) == AHEAD_OF_NEW_YORK {
            new_york(utc) + AHEAD_OF_NEW_YORK
        } else {
            self.offset
        }
    }

    /// UTC for a time on the server's clock.
    pub fn utc(self, server: i64) -> i64 {
        server - self.broker(server - self.offset)
    }

    /// The server's clock for a time in UTC.
    pub fn server(self, utc: i64) -> i64 {
        utc + self.broker(utc)
    }

    /// Whether currencies rest, or will within `before` milliseconds: from
    /// Friday to Sunday, 17 o'clock in New York.
    pub fn weekend(self, before: i64) -> bool {
        let local = self.now + new_york(self.now) + AHEAD_OF_NEW_YORK;
        // Then their days are Saturday and Sunday. 0 is Sunday.
        let weekday = |t: i64| (t.div_euclid(DAY) + 4).rem_euclid(7);
        [local, local + before].into_iter().any(|t| matches!(weekday(t), 0 | 6))
    }

    fn ahead(self, zone: Zone, utc: i64) -> i64 {
        let summer = || if europe_summer(utc) { HOUR } else { 0 };
        match zone {
            Zone::Broker => self.broker(utc),
            Zone::Utc => 0,
            Zone::London => summer(),
            Zone::Berlin => HOUR + summer(),
            Zone::NewYork => new_york(utc),
        }
    }

    /// The number of the rules' day at a time in UTC.
    pub fn day(self, reset: Reset, utc: i64) -> i64 {
        (utc + self.ahead(reset.zone, utc) - i64::from(reset.minutes) * MINUTE).div_euclid(DAY)
    }

    /// When a day began, in UTC.
    pub fn begin(self, reset: Reset, day: i64) -> i64 {
        let local = day * DAY + i64::from(reset.minutes) * MINUTE;
        let roughly = local - self.ahead(reset.zone, local);
        local - self.ahead(reset.zone, roughly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-01-01, a Thursday.
    const Y2026: i64 = 1_767_225_600_000;

    fn at(day_of_year: i64, hour: i64) -> i64 {
        Y2026 + (day_of_year - 1) * DAY + hour * HOUR
    }

    #[test]
    fn summer_time() {
        // Europe 2026: 29 March (day 88) to 25 October (day 298), 1:00 UTC.
        assert!(!europe_summer(at(88, 0)) && europe_summer(at(88, 1)));
        assert!(europe_summer(at(298, 0)) && !europe_summer(at(298, 1)));
        // New York 2026: 8 March (day 67) 7:00 UTC to 1 November (day 305) 6:00 UTC.
        assert_eq!([(67, 6), (67, 7), (305, 5), (305, 6)].map(|(d, h)| new_york(at(d, h)) / HOUR), [-5, -4, -4, -5]);
    }

    #[test]
    fn days_begin_at_the_reset() {
        let clock = Clock { now: at(13, 12), offset: 2 * HOUR };
        for (zone, minutes, begin) in [
            (Zone::Broker, 0, at(12, 22)),
            (Zone::Utc, 0, at(13, 0)),
            (Zone::Berlin, 0, at(12, 23)),
            (Zone::London, 0, at(13, 0)),
            (Zone::NewYork, 17 * 60, at(12, 22)),
            (Zone::Berlin, 13 * 60 + 30, at(12, 12) + 30 * MINUTE),
        ] {
            let reset = Reset { minutes, zone };
            let day = clock.day(reset, clock.now);
            assert_eq!(clock.begin(reset, day), begin, "{zone:?} {minutes}");
            assert_eq!(clock.day(reset, begin), day);
            assert_eq!(clock.day(reset, begin - 1), day - 1);
        }
    }

    #[test]
    fn a_day_is_shorter_when_the_clocks_change() {
        let clock = Clock { now: at(200, 12), offset: 3 * HOUR };
        for (zone, change) in [(Zone::Berlin, 88), (Zone::Broker, 67)] {
            let reset = Reset { minutes: 0, zone };
            let day = clock.day(reset, at(change, 12));
            assert_eq!((clock.begin(reset, day + 1) - clock.begin(reset, day)) / HOUR, 23, "{zone:?}");
        }
    }

    #[test]
    fn weekends() {
        let weekend = |day, hour, before| Clock { now: at(day, hour), offset: 0 }.weekend(before * HOUR);
        // Friday, 16 January, to Sunday. New York closes at 22 UTC in winter.
        assert!(!weekend(16, 21, 0) && weekend(16, 22, 0) && weekend(17, 12, 0) && weekend(18, 21, 0));
        assert!(!weekend(18, 22, 0) && weekend(16, 20, 2) && !weekend(16, 19, 2));
        // In summer at 21 UTC.
        assert!(weekend(198, 21, 0) && !weekend(198, 20, 0), "Friday, 17 July");
    }

    #[test]
    fn older_times_of_the_server() {
        // In July three hours ahead, so with New York. In January it was two.
        let clock = Clock { now: at(200, 12), offset: 3 * HOUR };
        assert_eq!(clock.utc(at(13, 12)), at(13, 10));
        assert_eq!(clock.server(at(13, 10)), at(13, 12));
        assert_eq!(clock.utc(at(200, 12)), at(200, 9));
        assert_eq!(Clock::remembered(2 * HOUR, at(13, 12), at(200, 12)), clock);
        // Any other clock is taken as it is.
        let fixed = Clock { now: at(200, 12), offset: HOUR };
        assert_eq!(fixed.utc(at(13, 12)), at(13, 11));
    }
}
