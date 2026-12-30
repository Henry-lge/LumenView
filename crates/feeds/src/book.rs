//! An order book that is kept up to date with changes.

use std::collections::BTreeMap;

use serde::Serialize;

/// Prices are kept as whole numbers, so that the same price is always the same level.
const SCALE: f64 = 1e8;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Level {
    pub price: f64,
    pub size: f64,
}

/// A change of the book: levels with their new size, 0 removes one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Diff {
    pub time: i64,
    /// Numbers of the first and the last update in it.
    pub first: u64,
    pub last: u64,
    pub bids: Vec<(u64, f64)>,
    pub asks: Vec<(u64, f64)>,
}

/// Updates are missing, the book is wrong from here on.
#[derive(Debug, PartialEq)]
pub(crate) struct Missed;

#[derive(Debug)]
pub(crate) struct Ladder {
    last: u64,
    bids: BTreeMap<u64, f64>,
    asks: BTreeMap<u64, f64>,
}

fn put(side: &mut BTreeMap<u64, f64>, levels: &[(u64, f64)]) {
    for (price, size) in levels {
        if *size > 0.0 {
            side.insert(*price, *size);
        } else {
            side.remove(price);
        }
    }
}

impl Ladder {
    pub fn new(last: u64, bids: &[(u64, f64)], asks: &[(u64, f64)]) -> Self {
        let mut new = Self { last, bids: BTreeMap::new(), asks: BTreeMap::new() };
        put(&mut new.bids, bids);
        put(&mut new.asks, asks);
        new
    }

    /// `false`: it was already in there.
    pub fn apply(&mut self, d: &Diff) -> Result<bool, Missed> {
        if d.last <= self.last {
            return Ok(false);
        }
        if d.first > self.last + 1 {
            return Err(Missed);
        }
        put(&mut self.bids, &d.bids);
        put(&mut self.asks, &d.asks);
        self.last = d.last;
        Ok(true)
    }

    /// The best `most` levels of each side, the best first.
    pub fn best(&self, most: usize) -> (Vec<Level>, Vec<Level>) {
        let level = |(p, s): (&u64, &f64)| Level { price: *p as f64 / SCALE, size: *s };
        (self.bids.iter().rev().take(most).map(level).collect(), self.asks.iter().take(most).map(level).collect())
    }
}

/// `"0.01633102"` as a whole number of hundred-millionths.
pub(crate) fn fixed(text: &str) -> Option<u64> {
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || part.len() > 8 || !digits(whole) || !digits(part) {
        return None;
    }
    whole.parse::<u64>().ok()?.checked_mul(100_000_000)?.checked_add(format!("{part:0<8}").parse().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(first: u64, last: u64, bids: &[(u64, f64)], asks: &[(u64, f64)]) -> Diff {
        Diff { time: 0, first, last, bids: bids.to_vec(), asks: asks.to_vec() }
    }

    #[test]
    fn changes_are_applied_in_order() {
        let e = 100_000_000;
        let mut book = Ladder::new(10, &[(4 * e, 1.0), (3 * e, 2.0)], &[(5 * e, 1.0)]);
        assert_eq!(book.apply(&diff(8, 10, &[(4 * e, 9.0)], &[])), Ok(false), "older than the snapshot");
        assert_eq!(book.apply(&diff(9, 12, &[(4 * e, 0.0)], &[(6 * e, 3.0)])), Ok(true), "overlaps it");
        let (bids, asks) = book.best(10);
        assert_eq!(bids, [Level { price: 3.0, size: 2.0 }]);
        assert_eq!(asks.iter().map(|l| l.price).collect::<Vec<_>>(), [5.0, 6.0]);
        assert_eq!(book.best(1).1.len(), 1);
        assert_eq!(book.apply(&diff(14, 15, &[], &[])), Err(Missed));
        assert_eq!(book.apply(&diff(13, 13, &[(7 * e, 0.0)], &[])), Ok(true), "removing what is not there is fine");
    }

    #[test]
    fn prices_are_exact() {
        assert_eq!(fixed("0.01633102"), Some(1_633_102));
        assert_eq!(fixed("94312.6"), Some(9_431_260_000_000));
        assert_eq!(fixed("7"), Some(700_000_000));
        for bad in ["", ".5", "-1", "1.123456789", "1e5", "1.2.3", "99999999999999999999"] {
            assert_eq!(fixed(bad), None, "{bad}");
        }
    }
}
