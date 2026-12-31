//! The past of order books, as long as somebody looks at them. Only in memory.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lumenview_api as api;

use crate::app::{App, Shared, known, now_ms};
use crate::mt5::{self, DepthState};
use crate::stream::Stream;

/// In milliseconds.
const KEPT: i64 = 3_600_000;
/// More than one state and one gap for every second never fit into the hour.
const MOST_MOMENTS: usize = 2 * 3600;
/// On each side, the best ones.
const MOST_LEVELS: usize = 50;

struct Levels {
    bids: Box<[(f64, f64)]>,
    asks: Box<[(f64, f64)]>,
}

impl Levels {
    fn of(d: &mt5::Depth) -> Self {
        let best = |all: &[(f64, f64)]| all[..all.len().min(MOST_LEVELS)].into();
        Self { bids: best(&d.bids), asks: best(&d.asks) }
    }

    fn is(&self, other: &Self) -> bool {
        self.bids == other.bids && self.asks == other.asks
    }
}

/// `None`: nobody knows how it was from then on.
struct Moment {
    at: i64,
    time: i64,
    levels: Option<Levels>,
}

/// Every moment holds until the next one.
#[derive(Default)]
struct History {
    moments: VecDeque<Moment>,
    /// How far the server's clock was ahead of this computer's.
    ahead: i64,
}

impl History {
    fn add(&mut self, d: &mt5::Depth, now: i64) {
        let last = self.moments.back();
        let floor = last.map_or(i64::MIN, |m| m.at);
        if d.state != DepthState::Live {
            if last.is_some_and(|m| m.levels.is_some()) {
                let at = now.max(floor);
                self.moments.push_back(Moment { at, time: at + self.ahead, levels: None });
            }
        } else {
            let levels = Levels::of(d);
            if last.is_some_and(|m| m.levels.as_ref().is_some_and(|l| l.is(&levels))) {
                return;
            }
            self.ahead = d.time - d.received;
            let at = d.received.max(floor);
            // Of each second only the last state stays, but not what happened to a gap.
            let mut gap = None;
            while let Some(m) = self.moments.pop_back_if(|m| m.at.div_euclid(1000) == at.div_euclid(1000)) {
                if m.levels.is_none() {
                    gap = Some(m);
                }
            }
            if self.moments.back().is_some_and(|m| m.levels.is_some()) {
                self.moments.extend(gap);
            }
            self.moments.push_back(Moment { at, time: d.time, levels: Some(levels) });
        }
        let newest = self.moments.back().map_or(0, |m| m.at);
        // The first one still holds at the begin of the hour.
        while self.moments.len() > MOST_MOMENTS || self.moments.get(1).is_some_and(|m| m.at <= newest - KEPT) {
            self.moments.pop_front();
        }
    }

    /// With the one that held at `from`.
    fn since(&self, from: i64) -> Vec<api::DepthMoment> {
        let first = self.moments.partition_point(|m| m.at <= from).saturating_sub(1);
        let moment = |m: &Moment| api::DepthMoment {
            at: m.at,
            time: m.time,
            known: m.levels.is_some(),
            bids: m.levels.as_ref().map_or_else(Vec::new, |l| levels(&l.bids)),
            asks: m.levels.as_ref().map_or_else(Vec::new, |l| levels(&l.asks)),
        };
        self.moments.iter().skip(first).map(moment).collect()
    }
}

/// Order books that somebody looks at.
#[derive(Default)]
pub(crate) struct Depths {
    /// Symbols wanted by [`api::Core::watch_depth`], with the number of
    /// watchers. What the windows want is in their mailboxes.
    watched: HashMap<Arc<str>, usize>,
    /// The past of everything that is wanted.
    histories: BTreeMap<Arc<str>, History>,
    /// Since when nobody looks at a book that the server still tells.
    resting: HashMap<Arc<str>, Instant>,
    /// The list that the server has.
    asked: BTreeSet<Arc<str>>,
    /// Counts the timers, as only the last one counts.
    timer: u64,
}

impl Depths {
    pub fn symbols(&self) -> impl Iterator<Item = &Arc<str>> {
        self.histories.keys()
    }

    /// Also those that rest.
    pub fn asked(&self) -> impl Iterator<Item = &Arc<str>> {
        self.asked.iter()
    }

    /// Makes the list for the server. Books that nobody wants any more stay in
    /// it, so that a look back and forth does not disturb the others. Those that
    /// rested long enough leave together with the next change, or by themselves
    /// if there is no other book that this disturbs. Tells when to look again.
    fn choose(&mut self, wanted: &BTreeSet<Arc<str>>, rest: Duration, now: Instant) -> Option<Duration> {
        for name in self.histories.keys().filter(|n| !wanted.contains(*n)) {
            self.resting.entry(name.clone()).or_insert(now);
        }
        let changes = wanted.iter().any(|n| !self.asked.contains(n));
        let leave = changes || wanted.is_empty() || rest.is_zero();
        self.resting.retain(|name, since| !wanted.contains(name) && !(leave && now.duration_since(*since) >= rest));
        self.asked = wanted.iter().chain(self.resting.keys()).cloned().collect();
        let alone = wanted.is_empty();
        self.resting.values().filter(|_| alone).map(|since| rest.saturating_sub(now.duration_since(*since))).min()
    }

    pub fn release(&mut self, symbols: &BTreeSet<Arc<str>>) {
        for s in symbols {
            if let Some(watchers) = self.watched.get_mut(s) {
                *watchers -= 1;
                if *watchers == 0 {
                    self.watched.remove(s);
                }
            }
        }
    }
}

fn levels(all: &[(f64, f64)]) -> Vec<api::DepthLevel> {
    all.iter().map(|&(price, size)| api::DepthLevel { price, size }).collect()
}

pub(crate) fn told(d: &mt5::Depth) -> api::Depth {
    let live = d.state == DepthState::Live;
    api::Depth {
        symbol: d.symbol.to_string(),
        state: match d.state {
            DepthState::Waiting => api::DepthState::Waiting,
            DepthState::Live => api::DepthState::Live,
            DepthState::Unknown => api::DepthState::Unknown,
            DepthState::Refused => api::DepthState::Refused,
        },
        bids: levels(&d.bids),
        asks: levels(&d.asks),
        time: live.then_some(d.time),
        received_at: live.then_some(d.received),
        corrected: d.corrected,
    }
}

impl Shared {
    /// Reads the book as it is now, so that an event that comes late cannot
    /// bring back an old one.
    pub(crate) fn publish_depth(&mut self, symbol: &str) {
        let Some(s) = &mut self.session else { return };
        let Some(history) = s.depths.histories.get_mut(symbol) else { return };
        let Some(d) = s.client.depth(symbol) else { return };
        history.add(&d, now_ms());
        self.push_depth(&told(&d));
    }
}

impl Shared {
    /// Tells every window what the connection makes of its books.
    pub(crate) fn publish_depths(&mut self) {
        let all: Vec<_> = self.session.iter().flat_map(|s| s.depths.symbols().cloned()).collect();
        all.iter().for_each(|symbol| self.publish_depth(symbol));
    }
}

impl App {
    /// The order books that one window shows from now on, also after another
    /// login. Unknown symbols are kept, but nothing comes for them.
    pub(crate) fn show_depth(&self, stream: &Stream, symbols: BTreeSet<String>) {
        let mut shared = self.shared();
        if !stream.mailbox.set_depth(symbols) {
            return;
        }
        self.follow_depths(&mut shared);
        // It has to hear of those that others look at already.
        let Some(s) = &shared.session else { return };
        for d in s.depths.symbols().filter_map(|n| s.client.depth(n)) {
            stream.mailbox.push_depth(&told(&d));
        }
    }

    /// Adds order books until the returned set is released.
    pub(crate) fn hold_depth(&self, account: &str, names: &[String]) -> api::Result<(u64, BTreeSet<Arc<str>>)> {
        if names.len() > api::MAX_DEPTHS {
            return Err(crate::api::invalid(format!("at most {} symbols", api::MAX_DEPTHS)));
        }
        let mut shared = self.shared();
        let session = shared.account_mut(account)?;
        let symbols = names.iter().map(|n| known(&session.client, n)).collect::<api::Result<BTreeSet<_>>>()?;
        for s in &symbols {
            *session.depths.watched.entry(s.clone()).or_default() += 1;
        }
        let id = session.id;
        self.follow_depths(&mut shared);
        Ok((id, symbols))
    }

    /// To be called when somebody may want other order books. Nothing happens
    /// if all together still want the same ones.
    pub(crate) fn follow_depths(&self, shared: &mut Shared) {
        let shown: BTreeSet<String> = shared.shown_depths();
        let Some(s) = &mut shared.session else { return };
        let mut wanted: BTreeSet<Arc<str>> = s.depths.watched.keys().cloned().collect();
        wanted.extend(shown.iter().filter_map(|n| s.client.symbol(n)).map(|s| s.name));
        let before = s.depths.asked.clone();
        // Without a runtime nobody could look again later.
        let runtime = tokio::runtime::Handle::try_current().ok();
        let rest = runtime.as_ref().map_or(Duration::ZERO, |_| self.0.options.depth_rest);
        let again = s.depths.choose(&wanted, rest, Instant::now());
        s.depths.timer += 1;
        if let (Some(runtime), Some(after)) = (&runtime, again) {
            let (app, id, timer) = (Arc::downgrade(&self.0), s.id, s.depths.timer);
            runtime.spawn(s.cancel.clone().run_until_cancelled_owned(async move {
                tokio::time::sleep(after).await;
                let Some(app) = app.upgrade().map(App) else { return };
                let mut shared = app.shared();
                if shared.session.as_ref().is_some_and(|s| s.id == id && s.depths.timer == timer) {
                    app.follow_depths(&mut shared);
                }
            }));
        }
        let changed = before != s.depths.asked;
        if !changed && wanted.iter().eq(s.depths.symbols()) {
            return;
        }
        s.depths.histories.retain(|name, _| wanted.contains(name));
        for name in &wanted {
            s.depths.histories.entry(name.clone()).or_default();
        }
        if let (true, Some(runtime), Some(after)) = (changed, runtime, self.0.options.keep_depth) {
            // Nothing else tells that a whole book did not come in time.
            let (app, id) = (Arc::downgrade(&self.0), s.id);
            runtime.spawn(s.cancel.clone().run_until_cancelled_owned(async move {
                tokio::time::sleep(after + Duration::from_millis(50)).await;
                let Some(app) = app.upgrade().map(App) else { return };
                let mut shared = app.shared();
                if shared.session.as_ref().is_some_and(|s| s.id == id) {
                    shared.publish_depths();
                }
            }));
        }
        if changed {
            // Their prices first: without them nobody has measured order books.
            self.resubscribe(shared);
            shared.session.iter().for_each(|s| s.client.watch_depth(&s.depths.asked));
        }
        wanted.iter().for_each(|n| shared.publish_depth(n));
    }

    fn watched_depth<T>(
        &self,
        a: &str,
        symbol: &str,
        read: impl FnOnce(&mt5::Client, &History) -> Option<T>,
    ) -> api::Result<T> {
        let shared = self.shared();
        let s = shared.account_ref(a)?;
        known(&s.client, symbol)?;
        let found = s.depths.histories.get(symbol).and_then(|history| read(&s.client, history));
        found.ok_or_else(|| {
            api::ApiError::new(api::ErrorCode::NotFound, format!("nobody watches the depth of {symbol:?}"))
        })
    }

    pub(crate) fn read_depth(&self, a: &str, symbol: &str) -> api::Result<api::Depth> {
        self.watched_depth(a, symbol, |client, _| client.depth(symbol).map(|d| told(&d)))
    }

    pub(crate) fn read_depth_history(&self, a: &str, symbol: &str, from: i64) -> api::Result<api::DepthHistory> {
        self.watched_depth(a, symbol, |_, history| {
            Some(api::DepthHistory { symbol: symbol.into(), moments: history.since(from) })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A book with one bid of this size. 0 is an unknown one.
    fn book(at: i64, size: f64) -> mt5::Depth {
        let state = if size == 0.0 { DepthState::Unknown } else { DepthState::Live };
        let bids = if size == 0.0 { vec![] } else { vec![(1.0, size); 60] };
        mt5::Depth { symbol: "X".into(), state, bids, asks: vec![], time: at + 500, received: at, corrected: 0 }
    }

    fn history(all: &[(i64, f64)]) -> History {
        let mut h = History::default();
        all.iter().for_each(|&(at, size)| h.add(&book(at, size), at));
        h
    }

    fn seen(h: &History, from: i64) -> Vec<(i64, f64)> {
        h.since(from).iter().map(|m| (m.at, m.bids.first().map_or(0.0, |l| l.size))).collect()
    }

    #[test]
    fn one_state_for_a_second_and_every_gap() {
        // Nothing before the first state, and nothing for one that is the same.
        let h = history(&[(0, 0.0), (1000, 1.0), (1500, 2.0), (2100, 2.0), (3000, 3.0)]);
        assert_eq!(seen(&h, 0), [(1500, 2.0), (3000, 3.0)]);
        let h = history(&[(1000, 1.0), (2000, 2.0), (2100, 0.0), (2200, 0.0), (2300, 3.0), (2400, 0.0), (2500, 4.0)]);
        assert_eq!(seen(&h, 0), [(1000, 1.0), (2100, 0.0), (2500, 4.0)]);
        // Of a gap only the server's clock is not told, so it is computed.
        let gap = &h.since(0)[1];
        assert_eq!((gap.known, gap.time, gap.bids.len()), (false, 2600, 0));
        assert_eq!(h.since(0)[2].bids.len(), MOST_LEVELS);
        // The one that held at that time comes along.
        assert_eq!(seen(&h, 2099), [(1000, 1.0), (2100, 0.0), (2500, 4.0)]);
        assert_eq!(seen(&h, 2100), [(2100, 0.0), (2500, 4.0)]);
        assert_eq!(seen(&h, i64::MAX), [(2500, 4.0)]);
        assert!(History::default().since(0).is_empty());
        // The clock of this computer can go back.
        assert_eq!(seen(&history(&[(5000, 1.0), (3000, 2.0), (7000, 3.0)]), 0), [(5000, 2.0), (7000, 3.0)]);
    }

    #[test]
    fn a_book_rests_before_it_leaves_the_list() {
        let names = |all: &[&str]| all.iter().map(|n| Arc::from(*n)).collect::<BTreeSet<Arc<str>>>();
        let (rest, start) = (Duration::from_secs(60), Instant::now());
        let mut d = Depths::default();
        let mut look = |wanted: &[&str], at: u64| {
            let wanted = names(wanted);
            let again = d.choose(&wanted, rest, start + Duration::from_secs(at));
            d.histories = wanted.iter().map(|n| (n.clone(), History::default())).collect();
            (d.asked.iter().map(ToString::to_string).collect::<Vec<_>>().join(" "), again.map(|a| a.as_secs()))
        };
        assert_eq!(look(&["A", "B"], 0), ("A B".into(), None));
        // Back and forth changes nothing for the server.
        assert_eq!(look(&["A"], 1), ("A B".into(), None));
        assert_eq!(look(&["A", "B"], 2), ("A B".into(), None));
        assert_eq!(look(&["A"], 3), ("A B".into(), None));
        // With another one the list changes anyway, but B may come back soon.
        assert_eq!(look(&["A", "C"], 10), ("A B C".into(), None));
        assert_eq!(look(&["A", "D"], 70), ("A C D".into(), None));
        // However long C rests, it does not leave by itself.
        assert_eq!(look(&["A", "D"], 671), ("A C D".into(), None));
        assert_eq!(look(&["A", "E"], 672), ("A D E".into(), None));
        // Nobody is disturbed if all end.
        assert_eq!(look(&[], 700), ("A D E".into(), Some(32)));
        assert_eq!(look(&[], 732), ("A E".into(), Some(28)));
        assert_eq!(look(&[], 760), (String::new(), None));
    }

    #[test]
    fn it_ends_after_an_hour() {
        let all: Vec<_> = (0..5000).map(|i| (i * 1000, 1.0 + i as f64)).collect();
        let h = history(&all);
        assert_eq!(h.moments.len(), 3601);
        // This one still held an hour ago.
        assert_eq!(h.moments[0].at, 4999 * 1000 - KEPT);
        let flapping: Vec<_> = (0..5000).flat_map(|i| [(i * 1000, 1.0 + i as f64), (i * 1000 + 500, 0.0)]).collect();
        assert!(history(&flapping).moments.len() <= MOST_MOMENTS);
    }
}
