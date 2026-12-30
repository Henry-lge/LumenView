//! Order books around the invented prices, told as a real server was seen to
//! tell them. That a new request replaces the list is an assumption.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use lv_mt5::model::Side;
use lv_mt5::wire::{DepthLevel, DepthRecord, SIDE_ASK, SIDE_BID, SIDE_CLEAR, STATE_CHANGE, STATE_CHECK, STATE_FIRST};

use crate::prices::noise;
use crate::{Conn, Symbol};

/// How the server treats those who ask for order books.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DepthMode {
    #[default]
    Normal,
    /// The broker has none, and does not answer.
    Silent,
    /// The server does not like the question.
    HangUp,
}

/// What a new list does to the books. Nobody has measured it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DepthList {
    /// Every book is told anew and at once.
    #[default]
    Fresh,
    /// Books of both lists go on, new ones wait for a while.
    GoesOn,
    /// The same, but a change of each level of the books that go on gets lost.
    Loses,
}

/// What a message says about a book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepthKind {
    /// All of it, which begins with an empty book.
    Whole,
    /// Amounts to add. 0 takes a level away.
    Change,
    /// All of it once more, to compare.
    Check,
}

/// Side, price in points and raw size.
pub type Level = (Side, i64, i64);

const LEVELS: i64 = 5;

#[derive(Default)]
pub(crate) struct Told {
    book: BTreeMap<(bool, i64), i64>,
    /// When the whole book was told last.
    whole: Option<Instant>,
    /// Nothing is told before.
    from: Option<Instant>,
}

/// One symbol of a message. `time`: milliseconds on the server's clock.
pub fn depth_record(id: u32, time: i64, kind: DepthKind, levels: &[Level]) -> DepthRecord {
    let (state, flags) = match kind {
        DepthKind::Whole => (STATE_FIRST, 0),
        DepthKind::Change => (STATE_CHANGE, 0),
        DepthKind::Check => (STATE_CHECK, 2),
    };
    let clear = (kind == DepthKind::Whole).then_some(DepthLevel { side: SIDE_CLEAR, price: 0, amount: 0 });
    let level = |(side, price, amount): &Level| {
        let side = if *side == Side::Buy { SIDE_BID } else { SIDE_ASK };
        DepthLevel { side, price: *price, amount: *amount }
    };
    DepthRecord {
        symbol: id,
        time: (time / 1000) as u32,
        milliseconds: (time % 1000) as u32,
        state,
        flags,
        levels: clear.into_iter().chain(levels.iter().map(level)).collect(),
    }
}

pub fn depth_message(records: &[DepthRecord]) -> Vec<u8> {
    DepthRecord::write_all(records)
}

/// Shares and test symbols have no book, as with many brokers.
fn has_book(symbol: &Symbol) -> bool {
    !symbol.path.starts_with("Shares") && !symbol.path.starts_with("Test")
}

impl Conn {
    pub(crate) fn watch_depth(&mut self, wanted: BTreeSet<usize>) {
        let symbols = &self.shared.config.symbols;
        let wanted: Vec<_> = wanted.into_iter().filter(|i| has_book(&symbols[*i])).collect();
        let (list, wait) = (self.shared.config.depth_list, self.shared.config.depth_check / 2);
        let mut old = std::mem::take(&mut self.books);
        for i in wanted {
            let mut told = match list {
                DepthList::Fresh => Told::default(),
                _ => old.remove(&i).unwrap_or(Told { from: Some(Instant::now() + wait), ..Told::default() }),
            };
            if list == DepthList::Loses {
                // Every level, as one alone may be gone before anybody looks.
                for size in told.book.values_mut() {
                    *size += 25_000_000_000_000;
                }
            }
            self.books.insert(i, told);
        }
    }

    fn book(&self, i: usize) -> BTreeMap<(bool, i64), i64> {
        let (bid, ask) = self.shared.quote(i);
        let (bid, ask) = (bid as i64, ask as i64);
        let step = ((ask - bid) / 6).max(1);
        // Some sizes change every few seconds.
        let size = |price: i64, side: i64| {
            let n = noise(price * 2 + side + (self.now() + price) / 4 * 7919);
            ((n + 1.0) * 5.0) as i64 * 25_000_000_000_000 + 50_000_000_000_000
        };
        (0..LEVELS)
            .flat_map(|k| [(true, bid - k * step), (false, ask + k * step)])
            .map(|(is_bid, price)| ((is_bid, price), size(price, i64::from(is_bid))))
            .collect()
    }

    /// Only what is new since the last time.
    pub(crate) fn depth_news(&mut self) -> Option<Vec<u8>> {
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_millis());
        let time = self.now() * 1000 + i64::from(ms);
        let mut records = Vec::new();
        for i in self.books.keys().copied().collect::<Vec<_>>() {
            let new = self.book(i);
            let every = self.shared.config.depth_check;
            let told = self.books.get_mut(&i).expect("just seen");
            let side = |is_bid| if is_bid { Side::Buy } else { Side::Sell };
            let mut tell = |kind, book: &BTreeMap<(bool, i64), i64>| {
                let levels: Vec<Level> = book.iter().map(|((b, price), size)| (side(*b), *price, *size)).collect();
                records.push(depth_record(i as u32 + 1, time, kind, &levels));
            };
            if told.from.is_some_and(|from| from > Instant::now()) {
                continue;
            }
            let begins = told.whole.is_none();
            if begins {
                tell(DepthKind::Whole, &new);
            } else {
                let mut changes: BTreeMap<_, _> =
                    told.book.keys().filter(|k| !new.contains_key(k)).map(|k| (*k, 0)).collect();
                for (k, size) in &new {
                    let change = size - told.book.get(k).copied().unwrap_or(0);
                    if change != 0 {
                        changes.insert(*k, change);
                    }
                }
                if !changes.is_empty() {
                    tell(DepthKind::Change, &changes);
                }
                if told.whole.is_some_and(|t| t.elapsed() >= every) {
                    tell(DepthKind::Check, &new);
                    told.whole = None;
                }
            }
            told.whole.get_or_insert_with(Instant::now);
            told.book = new;
        }
        (!records.is_empty()).then(|| depth_message(&records))
    }
}
