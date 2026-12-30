//! What the deals of an account tell about its past. They only know closed
//! trades. While nothing was open, equity and balance were the same, so for
//! these moments the past is exact.

use std::collections::{HashMap, HashSet};

use lumenview_api::{Deal, DealEntry};

use crate::clock::Clock;
use crate::judge::{Judge, Limit};
use crate::profile::Profile;

const EPS: f64 = 1e-7;
/// Less than this is only rounding.
const CENT: f64 = 0.01;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PastDay {
    pub day: i64,
    /// At its begin, or at the start of the account.
    pub balance: f64,
    /// Of what was closed, with all costs.
    pub result: f64,
    /// Positions that were opened.
    pub opened: usize,
    /// Nothing was open at its begin.
    pub flat: bool,
    /// The floor of the whole account at its end, as far as closed trades tell.
    pub floor: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PastBreak {
    pub limit: Limit,
    pub day: i64,
    pub at: i64,
    pub equity: f64,
    pub floor: f64,
}

pub(crate) struct Past {
    /// All days from the start until today.
    pub days: Vec<PastDay>,
    /// The highest base of the drawdown that is certain.
    pub peak: f64,
    pub breaks: Vec<PastBreak>,
    /// How much the balance differs from the starting balance with all results:
    /// a deposit, a withdrawal or a wrong starting balance.
    pub mismatch: Option<f64>,
}

/// `deals`: at least those since the start, ascending. `open`: tickets of the
/// open positions. `equities`: those noted at a reset, by day.
pub(crate) fn past(
    profile: &Profile,
    clock: Clock,
    balance: f64,
    deals: &[Deal],
    open: &[&str],
    equities: impl Fn(i64) -> Option<f64>,
) -> Past {
    let deals: Vec<(i64, &Deal)> =
        deals.iter().map(|d| (clock.utc(d.time), d)).filter(|(t, _)| *t >= profile.since).collect();
    let result = |d: &Deal| d.profit + d.commission + d.swap;
    let mut now = balance - deals.iter().map(|(_, d)| result(d)).sum::<f64>();
    let mismatch = Some(now - profile.start_balance).filter(|m| m.abs() > CENT);

    // What was open before the first deal closes more than it opens, or is
    // still open without having been opened.
    let mut lots: HashMap<&str, f64> = HashMap::new();
    let mut opened: HashSet<&str> = HashSet::new();
    for (_, d) in &deals {
        match d.entry {
            DealEntry::In => {
                opened.insert(&d.position);
                *lots.entry(&d.position).or_default() -= d.volume;
            }
            DealEntry::Out => *lots.entry(&d.position).or_default() += d.volume,
            DealEntry::Other => {}
        }
    }
    lots.retain(|_, l| *l > EPS);
    for ticket in open.iter().filter(|t| !opened.contains(**t)) {
        lots.insert(ticket, f64::INFINITY);
    }

    let mut judge = Judge::new(profile);
    let mut breaks = Vec::new();
    let first = clock.day(profile.reset, profile.since);
    let begin = |day, balance, flat| PastDay { day, balance, result: 0.0, opened: 0, flat, floor: None };
    let mut today = begin(first, now, lots.is_empty());
    let mut days = Vec::new();
    let mut next_day = |today: &mut PastDay, judge: &mut Judge, balance: f64, flat: bool| {
        let next = begin(today.day + 1, balance, flat);
        today.floor = judge.max_floor();
        judge.begin_day(balance, if flat { balance } else { equities(next.day).unwrap_or(balance) });
        days.push(std::mem::replace(today, next));
    };
    for (at, d) in &deals {
        while today.day < clock.day(profile.reset, *at) {
            next_day(&mut today, &mut judge, now, lots.is_empty());
        }
        now += result(d);
        today.result += result(d);
        let held = lots.entry(&d.position).or_default();
        match d.entry {
            DealEntry::In => {
                today.opened += 1;
                *held += d.volume;
            }
            DealEntry::Out => *held -= d.volume,
            DealEntry::Other => {}
        }
        if *held <= EPS {
            lots.remove(d.position.as_str());
        }
        judge.booked(now);
        if lots.is_empty() {
            let floors = (judge.daily_floor(), judge.max_floor());
            if let Some(limit) = judge.seen(now) {
                let floor = if limit == Limit::Daily { floors.0 } else { floors.1 }.unwrap_or_default();
                breaks.push(PastBreak { limit, day: today.day, at: *at, equity: now, floor });
            }
        }
    }
    while today.day < clock.day(profile.reset, clock.now) {
        next_day(&mut today, &mut judge, now, lots.is_empty());
    }
    days.push(today);
    if mismatch.is_some() {
        // Nobody knows when the difference came, so no earlier balance is certain.
        return Past { days, peak: profile.start_balance, breaks: vec![], mismatch };
    }
    Past { days, peak: judge.peak, breaks, mismatch }
}
