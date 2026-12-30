//! Paging through old candles and keeping the newest one current.

use serde::Serialize;

use crate::mt5::{Candle, Timeframe};

const DAY: i64 = 86_400;

/// The server's clock can run this far ahead of UTC. A request for the newest
/// candles must end after it, or it cuts them off.
pub(crate) const CLOCK_HEADROOM: i64 = DAY;

/// Weekends, holidays and halts leave gaps. History counts as finished only
/// after this much time without a single candle.
const MAX_GAP: i64 = 60 * DAY;

const MAX_WINDOW_BARS: i64 = 30_000;
const MAX_HISTORY_BARS: i64 = 5000;

/// One candle. The time is its first second on the server's clock. That clock
/// is not UTC: it shows the broker's wall time as if it were. The chart shows
/// the same times as the broker that way.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    /// In ticks.
    pub volume: i64,
}

impl From<Candle> for Bar {
    fn from(c: Candle) -> Self {
        Self { time: c.time, open: c.open, high: c.high, low: c.low, close: c.close, volume: c.tick_volume }
    }
}

pub(crate) trait Source {
    type Error;
    /// The bars that begin between two seconds, both included, ascending.
    fn fetch(&self, from: i64, to: i64) -> impl Future<Output = Result<Vec<Bar>, Self::Error>> + Send;
}

/// The newest `count` bars that began before the second `before` of the
/// server's clock, ascending. 0 means the newest ones. An empty answer means
/// that there is nothing older.
pub(crate) async fn history<S: Source>(
    source: &S,
    tf: Timeframe,
    before: i64,
    count: i64,
    now: i64,
) -> Result<Vec<Bar>, S::Error> {
    let count = count.clamp(1, MAX_HISTORY_BARS);
    let mut span = count * tf.seconds();
    let (mut from, to) = if before > 0 { (before - 1 - span, before - 1) } else { (now - span, now + CLOCK_HEADROOM) };
    let mut to = to.min(i64::from(i32::MAX));
    let gap = MAX_GAP.max(3 * tf.seconds());
    let mut pages: Vec<Vec<Bar>> = Vec::new();
    let (mut total, mut empty) = (0, 0);
    while to >= 0 {
        from = from.max(0);
        let got = source.fetch(from, to).await?;
        let none = got.is_empty();
        empty = if none { empty + to - from } else { 0 };
        total += got.len();
        // Stocks trade a few hours a day, so their candles reach much further
        // back. What came tells how far, with a quarter on top.
        let wide = (count - total as i64).max(0) * (to - from) / (got.len() as i64).max(1) * 5 / 4;
        pages.push(got);
        if total >= count as usize || from == 0 || empty >= gap || (none && total > 0) {
            break;
        }
        let wide = if none { 0 } else { wide.min(span * 8) };
        span = (span * 2).max(wide).min(MAX_WINDOW_BARS * tf.seconds());
        to = from - 1;
        from = to - span;
    }
    let skip = total.saturating_sub(count as usize);
    Ok(pages.into_iter().rev().flatten().skip(skip).collect())
}

/// One bid price at a second of the server's clock.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tick {
    pub time: i64,
    pub bid: f64,
}

/// What a tick did.
#[derive(Debug, PartialEq)]
pub(crate) struct Effect {
    pub changed: Option<Bar>,
    /// The server should be asked for its version now.
    pub sync: bool,
}

const NOTHING: Effect = Effect { changed: None, sync: false };
const ASK: Effect = Effect { changed: None, sync: true };

/// Keeps the newest candle current between two answers of the server. The
/// server's candles always win, ticks only bridge the gap.
#[derive(Debug)]
pub(crate) struct Forming {
    tf: Timeframe,
    pub last: Option<Bar>,
    /// Ticks that arrived while an answer was under way.
    pending: Option<Vec<Tick>>,
}

impl Forming {
    pub fn new(tf: Timeframe) -> Self {
        Self { tf, last: None, pending: None }
    }

    pub fn add(&mut self, t: Tick) -> Effect {
        if t.bid <= 0.0 || t.time <= 0 {
            return NOTHING;
        }
        if let Some(pending) = &mut self.pending {
            pending.push(t);
        }
        self.apply(t, 1)
    }

    fn apply(&mut self, t: Tick, volume: i64) -> Effect {
        let Some(last) = &mut self.last else { return ASK };
        let start = match self.tf {
            // The server decides where a new week or month begins.
            Timeframe::W1 | Timeframe::MN1 if t.time >= self.tf.next(last.time) => return ASK,
            Timeframe::W1 | Timeframe::MN1 => last.time,
            tf => t.time - t.time % tf.seconds(),
        };
        if start < last.time {
            return NOTHING;
        }
        if start > last.time {
            *last = Bar { time: start, open: t.bid, high: t.bid, low: t.bid, close: t.bid, volume: 1 };
            return Effect { changed: Some(*last), sync: true };
        }
        let before = *last;
        last.high = last.high.max(t.bid);
        last.low = last.low.min(t.bid);
        last.close = t.bid;
        last.volume += volume;
        Effect { changed: (*last != before).then_some(*last), sync: false }
    }

    pub fn begin_sync(&mut self) {
        self.pending = Some(Vec::new());
    }

    /// Takes over the server's bars, ascending, and puts the ticks that
    /// arrived in the meantime on top. Returns the bars to publish.
    pub fn end_sync(&mut self, mut bars: Vec<Bar>) -> Vec<Bar> {
        let pending = self.pending.take().unwrap_or_default();
        let Some(&newest) = bars.last() else { return bars };
        let own = self.last.replace(newest);
        for t in pending {
            let Some(bar) = self.apply(t, 0).changed else { continue };
            if bars.last().is_some_and(|b| b.time == bar.time) {
                bars.pop();
            }
            bars.push(bar);
        }
        // The server may not know our newest candle yet. Ours has seen more
        // ticks than those above.
        let last = bars[bars.len() - 1];
        if let Some(own) = own.filter(|own| own.time > newest.time && own.time >= last.time) {
            if last.time == own.time {
                bars.pop();
            }
            bars.push(own);
            self.last = Some(own);
        }
        bars
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(time: i64, open: f64, high: f64, low: f64, close: f64, volume: i64) -> Bar {
        Bar { time, open, high, low, close, volume }
    }

    fn tick(time: i64, bid: f64) -> Tick {
        Tick { time, bid }
    }

    #[test]
    fn forming_candle() {
        let mut f = Forming::new(Timeframe::M1);
        assert_eq!(f.add(tick(600, 1.0)), ASK);
        f.begin_sync();
        f.end_sync(vec![bar(600, 10.0, 12.0, 9.0, 11.0, 5)]);
        let changed = |b, sync| Effect { changed: Some(b), sync };
        assert_eq!(f.add(tick(659, 13.0)), changed(bar(600, 10.0, 13.0, 9.0, 13.0, 6), false));
        assert_eq!(f.add(tick(660, 12.0)), changed(bar(660, 12.0, 12.0, 12.0, 12.0, 1), true));
        assert_eq!(f.add(tick(659, 99.0)), NOTHING, "late");
        assert_eq!(f.add(tick(661, 0.0)), NOTHING, "a missing bid is no price");

        // Ticks that arrive while the server answers go on top of its candle.
        f.begin_sync();
        f.add(tick(700, 14.0));
        f.add(tick(720, 8.0));
        let out = f.end_sync(vec![bar(600, 10.0, 13.0, 8.0, 12.0, 9), bar(660, 12.0, 13.0, 11.0, 13.0, 7)]);
        assert_eq!(out.len(), 3);
        assert_eq!(out[1], bar(660, 12.0, 14.0, 11.0, 14.0, 7));
        assert_eq!((out[2].time, out[2].open), (720, 8.0));
        // An answer that does not know the newest candle yet keeps it.
        f.begin_sync();
        f.end_sync(vec![bar(660, 1.0, 1.0, 1.0, 1.0, 1)]);
        assert_eq!(f.last.unwrap().time, 720);
        // A failed one changes nothing.
        f.begin_sync();
        assert!(f.end_sync(vec![]).is_empty());
        assert_eq!(f.last.unwrap().time, 720);
    }

    #[test]
    fn weeks_and_months_belong_to_the_server() {
        const FEB_1: i64 = 1_801_440_000; // 2027-02-01, a Monday
        for (tf, start, next) in [
            (Timeframe::W1, FEB_1 - DAY, FEB_1 + 6 * DAY),
            (Timeframe::MN1, FEB_1, FEB_1 + 28 * DAY),
            (Timeframe::MN1, FEB_1 - 62 * DAY, FEB_1 - 31 * DAY), // December
        ] {
            let mut f = Forming::new(tf);
            f.end_sync(vec![bar(start, 1.0, 1.0, 1.0, 1.0, 0)]);
            let inside = f.add(tick(next - 1, 2.0));
            assert_eq!((inside.changed.map(|b| b.time), inside.sync), (Some(start), false));
            assert_eq!(f.add(tick(next, 3.0)), ASK);
        }
    }

    impl Source for Vec<i64> {
        type Error = ();
        async fn fetch(&self, from: i64, to: i64) -> Result<Vec<Bar>, ()> {
            let inside = self.iter().filter(|t| (from..=to).contains(*t));
            Ok(inside.map(|&t| bar(t, 1.0, 1.0, 1.0, 1.0, 1)).collect())
        }
    }

    #[tokio::test]
    async fn pages_through_gaps_without_overlap() {
        // 200 minutes, a gap of 10 days, 200 minutes. The server's clock is
        // 3 hours ahead of UTC.
        let now = 1_800_000_000;
        let newest = (now + 3 * 3600) / 60 * 60;
        let times: Vec<i64> = (0..400).rev().map(|i| newest - i * 60 - if i >= 200 { 10 * DAY } else { 0 }).collect();
        let mut page = history(&times, Timeframe::M1, 0, 150, now).await.unwrap();
        assert_eq!((page.len(), page[149].time), (150, newest));
        let mut seen = Vec::new();
        while !page.is_empty() {
            let first = page[0].time;
            seen.splice(0..0, page.iter().map(|b| b.time));
            page = history(&times, Timeframe::M1, first, 150, now).await.unwrap();
            assert!(page.last().is_none_or(|b| b.time < first));
        }
        assert_eq!(seen, times);
    }

    /// Counts the requests.
    struct Counted(Vec<i64>, std::sync::atomic::AtomicUsize);

    impl Source for Counted {
        type Error = ();
        async fn fetch(&self, from: i64, to: i64) -> Result<Vec<Bar>, ()> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.0.fetch(from, to).await
        }
    }

    #[tokio::test]
    async fn a_stock_needs_two_requests() {
        const HOUR: i64 = 3600;
        let now = 1_800_000_000 / DAY * DAY;
        // Seven hours a day, from Monday to Friday. The first day of the epoch was a Thursday.
        let days = (0..200).rev().map(|d| now - d * DAY).filter(|t| (t / DAY + 3) % 7 < 5);
        let times: Vec<i64> = days.flat_map(|d| (9..16).map(move |h| d + h * HOUR)).filter(|t| *t < now).collect();
        let stock = Counted(times.clone(), Default::default());
        let got = history(&stock, Timeframe::H1, 0, 300, now).await.unwrap();
        assert_eq!(got.iter().map(|b| b.time).collect::<Vec<_>>(), times[times.len() - 300..]);
        assert_eq!(stock.1.into_inner(), 2);
    }
}
