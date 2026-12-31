//! Market depth of one symbol, kept from full states and changes.

use std::collections::BTreeMap;

use crate::wire::{
    DepthRecord, SIDE_ASK, SIDE_BID, SIDE_CLEAR, STATE_CHANGE, STATE_CHANGE_ON_SECOND, STATE_CHECK,
    STATE_FIRST,
};

/// How far a book can be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepthState {
    /// Subscribed, but nothing arrived yet. It stays so if there is no depth.
    Waiting,
    /// The levels are certain.
    Live,
    /// Something did not fit. The next full state helps, after about 31 s.
    Unknown,
    /// The connection broke right after subscribing, so it is not tried again.
    Refused,
}

/// One price level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    /// Price.
    pub price: f64,
    /// Amount as the server sends it. **Its unit is not known; these are not lots.**
    pub amount: i64,
}

/// Market depth of a symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct Depth {
    /// Name of the symbol.
    pub symbol: String,
    /// How far it can be trusted. There are levels only if it is live.
    pub state: DepthState,
    /// Buyers, best price first.
    pub bids: Vec<Level>,
    /// Sellers, best price first.
    pub asks: Vec<Level>,
    /// Milliseconds on the server clock.
    pub time: Option<i64>,
    /// Arrival in Unix milliseconds.
    pub received_at: Option<i64>,
    /// How often a full state differed from the levels kept until then.
    pub corrected: u64,
}

/// Prices and amounts of one side, both in raw numbers.
type Levels = BTreeMap<i64, i64>;

#[derive(Default)]
pub(crate) struct Book {
    state: Option<bool>,
    asks: Levels,
    bids: Levels,
    time: i64,
    received_at: i64,
    corrected: u64,
}

impl Book {
    /// Nothing is certain until the next full state.
    pub(crate) fn lose(&mut self) {
        if self.state.is_some() {
            self.state = Some(false);
        }
    }

    pub(crate) fn apply(&mut self, record: &DepthRecord, received_at: i64) {
        let starts_clean = record.levels.first().is_some_and(|l| l.side == SIDE_CLEAR);
        let done = match record.state {
            // A new start may differ from the levels kept until then.
            STATE_FIRST if starts_clean => self.replace(record),
            // Without the clearing level, the first type is a check at a full second.
            STATE_FIRST | STATE_CHECK => {
                let before = (self.state == Some(true)).then(|| {
                    (
                        std::mem::take(&mut self.asks),
                        std::mem::take(&mut self.bids),
                    )
                });
                let done = self.replace(record);
                if done && before.is_some_and(|(asks, bids)| asks != self.asks || bids != self.bids)
                {
                    self.corrected += 1;
                }
                done
            }
            // Without a certain state a change says nothing.
            STATE_CHANGE | STATE_CHANGE_ON_SECOND => {
                self.state == Some(true) && self.change(record)
            }
            _ => false,
        };
        self.state = Some(done);
        self.time = i64::from(record.time) * 1000 + i64::from(record.milliseconds);
        self.received_at = received_at;
    }

    fn side(&mut self, side: u8) -> Option<&mut Levels> {
        match side {
            SIDE_ASK => Some(&mut self.asks),
            SIDE_BID => Some(&mut self.bids),
            _ => None,
        }
    }

    fn clear(&mut self) {
        self.asks.clear();
        self.bids.clear();
    }

    /// Takes the levels as they are.
    fn replace(&mut self, record: &DepthRecord) -> bool {
        self.clear();
        for level in &record.levels {
            if level.side == SIDE_CLEAR {
                self.clear();
                continue;
            }
            let Some(side) = self.side(level.side).filter(|_| level.amount > 0) else {
                return false;
            };
            side.insert(level.price, level.amount);
        }
        true
    }

    /// Adds the amounts to the levels; amount 0 removes one.
    fn change(&mut self, record: &DepthRecord) -> bool {
        for level in &record.levels {
            if level.side == SIDE_CLEAR {
                self.clear();
                continue;
            }
            let Some(side) = self.side(level.side) else {
                return false;
            };
            if level.amount == 0 {
                if side.remove(&level.price).is_none() {
                    return false;
                }
                continue;
            }
            let amount = side.entry(level.price).or_default();
            match amount.checked_add(level.amount) {
                Some(sum) if sum > 0 => *amount = sum,
                _ => return false,
            }
        }
        true
    }

    /// The book with prices of a symbol with `digits`.
    pub(crate) fn view(&self, symbol: &str, digits: u32) -> Depth {
        let live = self.state == Some(true);
        let level = |(price, amount): (&i64, &i64)| Level {
            price: *price as f64 / 10f64.powi(digits as i32),
            amount: *amount,
        };
        Depth {
            symbol: symbol.to_string(),
            state: match self.state {
                None => DepthState::Waiting,
                Some(true) => DepthState::Live,
                Some(false) => DepthState::Unknown,
            },
            bids: if live {
                self.bids.iter().rev().map(level).collect()
            } else {
                Vec::new()
            },
            asks: if live {
                self.asks.iter().map(level).collect()
            } else {
                Vec::new()
            },
            time: live.then_some(self.time),
            received_at: live.then_some(self.received_at),
            corrected: self.corrected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::DepthLevel;

    /// Invented changes, checked against levels kept in a second way.
    #[test]
    fn follows_many_changes() {
        let mut seed = 1_u64;
        let mut random = |below: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % below
        };
        // Wanted amounts: sellers from price 100 up, buyers from 100 down.
        let mut want = [[0_i64; 6]; 2];
        want[0][1] = 50;
        want[1][1] = 50;
        let price = |side: usize, at: usize| 100 + at as i64 * if side == 0 { 1 } else { -1 };
        let full = |want: &[[i64; 6]; 2]| {
            let mut levels = Vec::new();
            for (side, amounts) in want.iter().enumerate() {
                for (at, amount) in amounts.iter().enumerate().filter(|(_, a)| **a > 0) {
                    levels.push((side as u8 + 1, price(side, at), *amount));
                }
            }
            levels
        };

        let mut book = Book::default();
        let mut start = vec![(SIDE_CLEAR, 0, 0)];
        start.extend(full(&want));
        book.apply(&record(STATE_FIRST, &start), 0);
        let mut removed = 0;
        for step in 1..=900 {
            if step % 100 == 0 {
                book.apply(&record(STATE_CHECK, &full(&want)), 0);
            } else {
                let mut changes = Vec::new();
                for (side, amounts) in want.iter_mut().enumerate() {
                    let at = random(6) as usize;
                    let new = random(4) as i64 * 10;
                    let old = std::mem::replace(&mut amounts[at], new);
                    if new != old {
                        let change = if new == 0 { 0 } else { new - old };
                        changes.push((side as u8 + 1, price(side, at), change));
                        removed += i32::from(new == 0);
                    }
                }
                book.apply(&record(STATE_CHANGE, &changes), 0);
            }
            assert_eq!((book.state, book.corrected), (Some(true), 0));
            let kept = book
                .asks
                .iter()
                .map(|(price, amount)| (SIDE_ASK, *price, *amount));
            let bids = book.bids.iter().rev();
            let kept = kept.chain(bids.map(|(price, amount)| (SIDE_BID, *price, *amount)));
            assert_eq!(kept.collect::<Vec<_>>(), full(&want));
        }
        assert!(removed > 100);
    }

    fn record(state: u32, levels: &[(u8, i64, i64)]) -> DepthRecord {
        DepthRecord {
            symbol: 1,
            time: 0,
            milliseconds: 0,
            state,
            flags: 0,
            levels: levels
                .iter()
                .map(|(side, price, amount)| DepthLevel {
                    side: *side,
                    price: *price,
                    amount: *amount,
                })
                .collect(),
        }
    }

    #[test]
    fn doubt_ends_with_the_next_full_state() {
        for bad in [(1, 50, 0), (1, 10, -5), (1, 10, -9), (3, 10, 5)] {
            let mut book = Book::default();
            assert_eq!(book.view("X", 0).state, DepthState::Waiting);
            book.apply(&record(1, &[(0, 0, 0), (1, 10, 5), (2, 9, 5)]), 0);
            assert_eq!(book.view("X", 0).state, DepthState::Live);
            book.apply(&record(2, &[bad]), 0);
            assert_eq!(book.view("X", 0).state, DepthState::Unknown);
            assert!(book.view("X", 0).asks.is_empty());
            book.apply(&record(2, &[(1, 10, 1)]), 0);
            assert_eq!(book.view("X", 0).state, DepthState::Unknown);
            book.apply(&record(3, &[(1, 10, 7), (2, 9, 5)]), 0);
            assert_eq!(
                book.view("X", 0).asks,
                [Level {
                    price: 10.0,
                    amount: 7
                }]
            );
            assert_eq!(book.corrected, 0);
            book.apply(&record(3, &[(1, 10, 8), (2, 9, 5)]), 0);
            assert_eq!(book.corrected, 1);
        }
    }

    #[test]
    fn full_seconds_have_types_of_their_own() {
        let mut book = Book::default();
        // A change alone is no start.
        book.apply(&record(0, &[(1, 10, 5)]), 0);
        assert_eq!(book.state, Some(false));
        book.apply(&record(1, &[(0, 0, 0), (1, 10, 5), (2, 9, 5)]), 0);
        book.apply(&record(0, &[(1, 10, -2), (1, 11, 4), (2, 9, 0)]), 0);
        assert_eq!(book.state, Some(true));
        assert_eq!(book.asks, Levels::from([(10, 3), (11, 4)]));
        assert!(book.bids.is_empty());

        // A check that fits, then one that does not.
        book.apply(&record(1, &[(1, 10, 3), (1, 11, 4)]), 0);
        assert_eq!((book.state, book.corrected), (Some(true), 0));
        book.apply(&record(1, &[(1, 10, 3)]), 0);
        assert_eq!((book.state, book.corrected), (Some(true), 1));
        assert_eq!(book.asks, Levels::from([(10, 3)]));

        // A new start is not a correction.
        book.apply(&record(1, &[(0, 0, 0), (1, 12, 1)]), 0);
        assert_eq!((book.state, book.corrected), (Some(true), 1));

        // Doubt stays doubt, and ends with a check.
        book.apply(&record(0, &[(1, 50, 0)]), 0);
        assert_eq!(book.state, Some(false));
        book.apply(&record(0, &[(1, 12, 1)]), 0);
        assert_eq!(book.state, Some(false));
        book.apply(&record(1, &[(1, 12, 2)]), 0);
        assert_eq!((book.state, book.corrected), (Some(true), 1));

        // Other types stay unknown.
        book.apply(&record(4, &[(1, 12, 1)]), 0);
        assert_eq!(book.state, Some(false));
    }
}
