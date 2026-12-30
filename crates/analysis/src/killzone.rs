//! The hours of a day in which the ICT method looks for trades, by the clock
//! of New York. Teachers differ on them, these are the common ones for currencies.

use lumenview_api::{Candle, Timeframe};

use crate::clock::{DAY, HOUR, closed, new_york, on_server};
use crate::levels::length;
use crate::types::types;

/// Hours in New York.
const TIMES: [(Killzone, i64, i64); 4] = [
    (Killzone::LondonOpen, 2, 5),
    (Killzone::NewYorkOpen, 7, 10),
    (Killzone::LondonClose, 10, 12),
    (Killzone::Asia, 20, 24),
];
/// Enough to look beyond a weekend.
const AHEAD: i64 = 4;

types! {
    #[derive(Copy, Eq, Hash)]
    enum Killzone { Asia, LondonOpen, NewYorkOpen, LondonClose }

    /// On the server's clock.
    #[derive(Copy)]
    struct KillzoneTime {
        pub kind: Killzone,
        pub from: i64,
        pub to: i64,
    }

    #[derive(Copy)]
    struct KillzoneRange {
        pub kind: Killzone,
        pub from: i64,
        pub to: i64,
        /// `None` as long as it has no candle.
        pub high: Option<f64>,
        pub low: Option<f64>,
        pub complete: bool,
    }

    struct Killzones {
        /// Those that have begun, the oldest first. Empty above H1, where one candle is as long as they are.
        pub ranges: Vec<KillzoneRange>,
        pub now: Option<KillzoneTime>,
        pub next: Option<KillzoneTime>,
    }
}

/// `c`: candles of at most an hour. `now` in UTC, `offset`: how far the server's clock is ahead of it.
pub fn killzones(c: &[Candle], tf: Timeframe, now: i64, offset: i64, days: i64) -> Killzones {
    let mut out = Killzones { ranges: vec![], now: None, next: None };
    let today = (now + new_york(now)).div_euclid(DAY) * DAY;
    let end = c.last().map_or(i64::MIN, |k| if k.closed { k.time + length(tf) } else { k.time });
    for day in (-days..=AHEAD).map(|d| today + d * DAY) {
        for (kind, from, to) in TIMES {
            let from = day + from * HOUR;
            // The clocks change at night on a Sunday, when nothing is traded.
            let utc = from - new_york(from + 5 * HOUR);
            if closed(utc) {
                continue;
            }
            let start = on_server(utc, now, offset);
            let time = KillzoneTime { kind, from: start, to: start + day + to * HOUR - from };
            if utc > now {
                out.next.get_or_insert(time);
                continue;
            }
            let runs = now < utc + time.to - time.from;
            if runs {
                out.now = Some(time);
            }
            let first = c.partition_point(|k| k.time < time.from);
            let inside = &c[first..c.partition_point(|k| k.time < time.to)];
            // The oldest one may lack its begin, and holidays have no candles.
            let cut = first == 0 && c.first().is_none_or(|k| k.time > time.from);
            if !runs && (inside.is_empty() || cut) {
                continue;
            }
            out.ranges.push(KillzoneRange {
                kind,
                from: time.from,
                to: time.to,
                high: inside.iter().map(|k| k.high).reduce(f64::max),
                low: inside.iter().map(|k| k.low).reduce(f64::min),
                complete: end >= time.to,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tuesday, 13 January 2026, 0:00 UTC.
    const TUESDAY: i64 = 1_768_262_400_000;

    fn hourly(from: i64, n: i64) -> Vec<Candle> {
        let one = |i: i64| Candle {
            time: from + i * HOUR,
            open: 10.0,
            high: 20.0 + i as f64,
            low: 5.0 - i as f64,
            close: 10.0,
            tick_volume: 1,
            closed: true,
        };
        (0..n).map(one).collect()
    }

    #[test]
    fn hours_of_new_york() {
        // 13:30 UTC is 8:30 there and 15:30 at the server.
        let c = hourly(TUESDAY, 15);
        let k = killzones(&c, Timeframe::H1, TUESDAY + 13 * HOUR + HOUR / 2, 2 * HOUR, 1);
        let at = |t: KillzoneTime| (t.kind, (t.from - TUESDAY) / HOUR, (t.to - TUESDAY) / HOUR);
        assert_eq!(k.now.map(at), Some((Killzone::NewYorkOpen, 14, 17)));
        assert_eq!(k.next.map(at), Some((Killzone::LondonClose, 17, 19)));
        let r: Vec<_> = k.ranges.iter().map(|r| (r.kind, (r.from - TUESDAY) / HOUR, r.high, r.complete)).collect();
        // Asia of the evening before began at 3 o'clock at the server, London open at 9.
        assert_eq!(
            r,
            [
                (Killzone::Asia, 3, Some(26.0), true),
                (Killzone::LondonOpen, 9, Some(31.0), true),
                (Killzone::NewYorkOpen, 14, Some(34.0), false),
            ]
        );
    }

    #[test]
    fn weekend_and_summer() {
        // Saturday: the next one is Asia on Sunday evening, 1:00 UTC on Monday.
        let k = killzones(&[], Timeframe::M15, TUESDAY + 4 * DAY, 0, 3);
        assert_eq!((k.now, k.ranges.len()), (None, 0));
        assert_eq!(k.next.map(|n| (n.kind, n.from)), Some((Killzone::Asia, TUESDAY + 6 * DAY + HOUR)));
        // In July 7 o'clock there is 11 UTC, and still 14 at the server.
        let july = TUESDAY + 182 * DAY;
        let k = killzones(&[], Timeframe::M15, july + 12 * HOUR, 3 * HOUR, 0);
        assert_eq!(k.now.map(|n| (n.kind, n.from)), Some((Killzone::NewYorkOpen, july + 14 * HOUR)));
    }
}
