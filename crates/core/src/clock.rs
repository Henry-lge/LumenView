//! How far the server's clock is ahead of UTC, measured from the ticks.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const STEP: i64 = 15 * 60;
/// No clock on earth differs more from UTC.
pub const MAX_OFFSET: i64 = 14 * 3600;
/// Ticks that must agree on a smaller offset.
const TICKS: u32 = 20;
/// The most that the time between two ticks counts, in milliseconds. So
/// neither a pause nor many old ticks at once are proof.
const GAP: i64 = 5000;

/// One login's view of the server's clock.
///
/// A tick can arrive late but never early, hence the maximum. The offset gets
/// smaller only when the server or this computer changes its clock: then no
/// tick reaches the old one any more.
#[derive(Default)]
pub struct Clock {
    symbols: HashMap<Arc<str>, Seen>,
    smaller: Option<Smaller>,
}

struct Seen {
    server_time: i64,
    /// The last offset that a tick of this symbol reached. Some symbols are
    /// always late, such as shares by 15 minutes, and must not count.
    reached: Option<i64>,
}

/// What speaks for a smaller offset, since the old one was last reached.
struct Smaller {
    offset: i64,
    ticks: u32,
    /// Milliseconds, without the pauses.
    lasted: i64,
    received: i64,
}

impl Clock {
    /// Takes a tick and returns the offset in seconds if it is another one.
    /// `server_time` is in seconds, `received` in milliseconds of UTC, and
    /// `settle` is how long the ticks must agree on a smaller offset.
    pub fn tick(
        &mut self,
        symbol: &Arc<str>,
        server_time: i64,
        received: i64,
        old: Option<i64>,
        settle: Duration,
    ) -> Option<i64> {
        // The first update after subscribing can be hours old, so only a
        // symbol that moves on counts.
        let Some(seen) = self.symbols.get_mut(symbol) else {
            self.symbols.insert(symbol.clone(), Seen { server_time, reached: None });
            return None;
        };
        let last = std::mem::replace(&mut seen.server_time, server_time);
        let ahead = server_time - received / 1000;
        let offset = (ahead as f64 / STEP as f64).round() as i64 * STEP;
        if server_time <= last || offset.abs() > MAX_OFFSET {
            return None;
        }
        if old.is_none_or(|old| offset >= old) {
            seen.reached = Some(offset);
            self.smaller = None;
            return (old != Some(offset)).then_some(offset);
        }
        if seen.reached != old {
            return None;
        }
        let s = self.smaller.get_or_insert(Smaller { offset, ticks: 0, lasted: 0, received });
        s.offset = s.offset.max(offset);
        s.ticks += 1;
        s.lasted += (received - s.received).clamp(0, GAP);
        s.received = received;
        if s.ticks < TICKS || s.lasted < settle.as_millis() as i64 {
            return None;
        }
        let offset = s.offset;
        self.smaller = None;
        Some(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3600;
    const START: i64 = 1_800_000_000;

    /// `now` and the times of ticks are seconds since the start, in UTC.
    struct Test {
        clock: Clock,
        offset: Option<i64>,
        now: i64,
    }

    impl Test {
        /// Logged in with a server two hours ahead, reached by EURUSD.
        fn new() -> Self {
            let mut t = Self { clock: Clock::default(), offset: None, now: 0 };
            t.live("EURUSD", 2 * HOUR, 3);
            assert_eq!(t.offset, Some(2 * HOUR));
            t
        }

        fn tick(&mut self, symbol: &str, server_time: i64) {
            let received = (START + self.now) * 1000 + 300;
            let settle = Duration::from_secs(60);
            let new = self.clock.tick(&symbol.into(), START + server_time, received, self.offset, settle);
            self.offset = new.or(self.offset);
        }

        /// A tick every second, `ahead` of UTC.
        fn live(&mut self, symbol: &str, ahead: i64, seconds: i64) {
            for _ in 0..seconds {
                self.now += 1;
                self.tick(symbol, self.now + ahead);
            }
        }
    }

    #[test]
    fn an_hour_back_needs_a_minute_of_ticks() {
        let mut t = Test::new();
        t.live("EURUSD", HOUR, 60);
        assert_eq!(t.offset, Some(2 * HOUR));
        t.live("EURUSD", HOUR, 3);
        assert_eq!(t.offset, Some(HOUR));
        // Back and forth again, as every year.
        t.live("EURUSD", 2 * HOUR, 1);
        assert_eq!(t.offset, Some(2 * HOUR), "forward at once");
        t.live("EURUSD", HOUR, 63);
        assert_eq!(t.offset, Some(HOUR));
    }

    #[test]
    fn a_quiet_market_takes_longer() {
        let mut t = Test::new();
        // The first one only shows where the symbol moves on from.
        for i in 0..=TICKS {
            assert_eq!(t.offset, Some(2 * HOUR), "after {i} ticks");
            t.now += 30;
            t.tick("EURUSD", t.now + HOUR);
        }
        assert_eq!(t.offset, Some(HOUR));
    }

    #[test]
    fn one_tick_on_the_old_clock_starts_again() {
        let mut t = Test::new();
        t.live("EURUSD", HOUR, 50);
        t.live("EURUSD", 2 * HOUR, 1);
        t.live("EURUSD", HOUR, 50);
        assert_eq!(t.offset, Some(2 * HOUR));
    }

    #[test]
    fn old_ticks_after_a_break_prove_nothing() {
        let mut t = Test::new();
        let names: Vec<String> = (0..40).map(|i| format!("S{i}")).collect();
        for name in &names {
            t.live(name, 2 * HOUR, 2);
        }
        // The market closed an hour ago. Each return brings the last ticks.
        for back in 0..3 {
            t.now += 5 * HOUR;
            for name in &names {
                t.tick(name, t.now + HOUR + back);
            }
        }
        t.now += 600;
        t.tick("S1", t.now + HOUR);
        assert_eq!(t.offset, Some(2 * HOUR));
    }

    #[test]
    fn delayed_symbols_do_not_count() {
        let mut t = Test::new();
        t.live("SHARE", 2 * HOUR - STEP, 600);
        assert_eq!(t.offset, Some(2 * HOUR));
        // They do when they are all there is, until a better one comes.
        let mut t = Test { clock: Clock::default(), offset: None, now: 0 };
        t.live("SHARE", 2 * HOUR - STEP, 10);
        t.live("EURUSD", 2 * HOUR, 2);
        t.live("SHARE", 2 * HOUR - STEP, 600);
        assert_eq!(t.offset, Some(2 * HOUR));
    }

    #[test]
    fn impossible_times_change_nothing() {
        let mut t = Test::new();
        t.live("EURUSD", -30 * HOUR, 100);
        t.live("EURUSD", 30 * HOUR, 100);
        assert_eq!(t.offset, Some(2 * HOUR));
    }
}
