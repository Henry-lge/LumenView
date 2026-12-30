//! How well the connection to the broker works.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::time::{MissedTickBehavior, interval};

use crate::app::{App, now_ms};
use crate::mt5::Client;

/// The heartbeats come every three seconds, one of three is enough for an hour.
const EVERY: Duration = Duration::from_secs(10);
const KEPT_MS: i64 = 3_600_000;
/// Ticks per second are those of the last minute.
const COUNTED_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Answered {
    /// Unix milliseconds in UTC.
    pub at: i64,
    /// How long the server took, in milliseconds. `None`: nobody knows.
    pub ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pulse {
    /// How long the server takes to answer now, in milliseconds. `None`: nobody knows.
    pub answer_ms: Option<u32>,
    /// The same over the last hour, ascending.
    pub answers: Vec<Answered>,
    /// Of the symbol asked for, over the last minute. `None`: there were none, or
    /// nobody followed it that long.
    pub ticks_per_second: Option<f64>,
}

/// What one login remembers of it.
#[derive(Default)]
pub(crate) struct Beat {
    answers: VecDeque<Answered>,
    ticks: HashMap<Arc<str>, Ticks>,
}

struct Ticks {
    since: i64,
    at: VecDeque<i64>,
}

fn in_ms(time: Duration) -> u32 {
    // Rounded up, as 0 ms would look like a mistake.
    time.as_micros().div_ceil(1000).try_into().unwrap_or(u32::MAX)
}

impl Beat {
    pub fn ticked(&mut self, symbol: &Arc<str>, now: i64) {
        let t = self.ticks.entry(symbol.clone()).or_insert_with(|| Ticks { since: now, at: VecDeque::new() });
        while t.at.front().is_some_and(|at| *at <= now - COUNTED_MS) {
            t.at.pop_front();
        }
        // After a pause it may have been unwanted for a while.
        if t.at.is_empty() {
            t.since = now;
        }
        t.at.push_back(now);
    }

    fn answered(&mut self, a: Answered) {
        self.answers.push_back(a);
        while self.answers.front().is_some_and(|old| old.at <= a.at - KEPT_MS) {
            self.answers.pop_front();
        }
    }

    fn rate(&self, symbol: &str, now: i64) -> Option<f64> {
        let t = self.ticks.get(symbol).filter(|t| now - t.since >= COUNTED_MS)?;
        let count = t.at.iter().filter(|at| **at > now - COUNTED_MS).count();
        (count > 0).then_some(count as f64 / (COUNTED_MS / 1000) as f64)
    }
}

impl App {
    /// `None` without a login.
    pub fn pulse(&self, symbol: &str) -> Option<Pulse> {
        let shared = self.shared();
        let s = shared.session.as_ref()?;
        Some(Pulse {
            answer_ms: s.client.answer_time().map(in_ms),
            answers: s.beat.answers.iter().copied().collect(),
            ticks_per_second: s.beat.rate(symbol, now_ms()),
        })
    }

    pub(crate) async fn follow_answers(self, id: u64, client: Client) {
        let mut tick = interval(EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        // The first heartbeat has just been sent.
        tick.tick().await;
        loop {
            tick.tick().await;
            let answered = Answered { at: now_ms(), ms: client.answer_time().map(in_ms) };
            let mut shared = self.shared();
            let Some(s) = shared.session.as_mut().filter(|s| s.id == id) else { return };
            s.beat.answered(answered);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_last_minute_and_keeps_an_hour() {
        let (mut b, eurusd) = (Beat::default(), Arc::from("EURUSD"));
        for i in 0..120 {
            b.ticked(&eurusd, i * 500);
        }
        assert_eq!(b.rate("EURUSD", 59_500), None);
        assert_eq!(b.rate("EURUSD", 60_000), Some(119.0 / 60.0));
        assert_eq!((b.rate("EURUSD", 200_000), b.rate("GBPUSD", 200_000)), (None, None));
        b.ticked(&eurusd, 300_000);
        assert_eq!(b.rate("EURUSD", 301_000), None);
        for i in 0..400 {
            b.answered(Answered { at: i * 10_000, ms: Some(38) });
        }
        assert_eq!((b.answers.len(), b.answers[0].at), (360, 400_000));
        assert_eq!((in_ms(Duration::from_micros(300)), in_ms(Duration::from_millis(38))), (1, 38));
    }
}
