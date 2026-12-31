//! Does the server go on telling the changes of an order book without a gap
//! when the list of symbols changes? Nobody knows, so the app takes every book
//! for unknown then. This goes on applying the changes and compares them with
//! the next whole book. It only reads.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use lumenview_core::diagnosis::RawSink;
use lv_mt5::DepthState;
use lv_mt5::wire::{DepthRecord, STATE_CHANGE, STATE_FIRST};

use crate::measure::{Book, STATE_CHANGE_ON_THE_SECOND};

/// One whole book of the followed symbol.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Compared {
    pub at: Instant,
    /// The server began anew, as after the first question.
    pub anew: bool,
    /// `None`: there was nothing certain to compare it with.
    pub same: Option<bool>,
    /// How many changes were applied since the whole book before.
    pub changes: u32,
}

#[derive(Default)]
struct Seen {
    /// The first symbol that comes is the one to follow.
    symbol: Option<u32>,
    book: Book,
    changes: u32,
    compared: Vec<Compared>,
}

#[derive(Clone, Default)]
pub struct Follower(Arc<Mutex<Seen>>);

impl Follower {
    pub fn sink(&self) -> RawSink {
        let seen = self.0.clone();
        Arc::new(move |body| seen.lock().unwrap().read(body))
    }

    /// Whole books since then.
    pub fn since(&self, at: Instant) -> Vec<Compared> {
        self.0.lock().unwrap().compared.iter().filter(|c| c.at >= at).copied().collect()
    }

    /// Whether the book is known without a doubt right now.
    pub fn knows(&self) -> bool {
        self.0.lock().unwrap().book.state() == DepthState::Live
    }
}

impl Seen {
    fn read(&mut self, body: &[u8]) {
        let Ok(records) = DepthRecord::read_all(body) else { return };
        for r in records {
            if *self.symbol.get_or_insert(r.symbol) != r.symbol {
                continue;
            }
            let before: Option<BTreeMap<_, _>> =
                (self.book.state() == DepthState::Live).then(|| self.book.levels.clone());
            self.book.apply(&r);
            if matches!(r.state, STATE_CHANGE | STATE_CHANGE_ON_THE_SECOND) {
                self.changes += 1;
                continue;
            }
            let same = before.filter(|_| self.book.state() == DepthState::Live).map(|b| b == self.book.levels);
            self.compared.push(Compared {
                at: Instant::now(),
                anew: r.state == STATE_FIRST,
                same,
                changes: std::mem::take(&mut self.changes),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use lv_mt5::model::Side;
    use mt5_sim::{DepthKind, depth_record};

    use super::*;

    #[test]
    fn a_change_on_the_second_is_no_gap() {
        let whole = depth_record(5, 1200, DepthKind::Whole, &[(Side::Buy, 99, 3)]);
        let mut change = depth_record(5, 2000, DepthKind::Change, &[(Side::Buy, 99, 1)]);
        change.state = STATE_CHANGE_ON_THE_SECOND;
        let check = depth_record(5, 2300, DepthKind::Check, &[(Side::Buy, 99, 4)]);
        let mut seen = Seen::default();
        seen.read(&DepthRecord::write_all(&[whole, change, check]));
        let said: Vec<_> = seen.compared.iter().map(|c| (c.anew, c.same, c.changes)).collect();
        assert_eq!(said, [(true, None, 0), (false, Some(true), 1)]);
    }
}
