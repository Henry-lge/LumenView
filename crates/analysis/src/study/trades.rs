//! What the user's own trades tell about stops, targets and rules.

use std::collections::{BTreeMap, HashMap};

use lumenview_api::{Candle, Deal, DealEntry, Side, Timeframe};
use lumenview_prop::{Judge, Limit};

use super::math::{Dice, quantile, sorted};
use super::{Basis, Caveat, Source};
use crate::build::Units;
use crate::clock::DAY;
use crate::levels::length;
use crate::risk::{AccountRules, RiskSettings};
use crate::types::{round, types};

const FEWEST_TRADES: usize = 30;
const FEWEST_DAYS: usize = 20;
/// Below this a simulation would only repeat the same few days.
const LEAST_DAYS: usize = 5;
/// The same for single trades.
const LEAST_TRADES: usize = 5;

types! {
    /// A closed trade, real or simulated. Times are on the broker's clock.
    #[serde(deny_unknown_fields)]
    struct Trade {
        pub symbol: String,
        pub side: Side,
        pub volume: f64,
        pub open_time: i64,
        pub open_price: f64,
        pub close_time: i64,
        pub close_price: f64,
        /// With commission and swap, in the account's currency.
        pub profit: f64,
        /// The first stop loss, a price. Brokers do not tell it afterwards, so
        /// it is missing for trades from the history.
        pub stop_loss: Option<f64>,
    }

    struct Excursion {
        pub symbol: String,
        pub side: Side,
        pub open_time: i64,
        pub close_time: i64,
        /// How far it went against the trade, and in its favour, in pips and never below 0.
        pub mae: f64,
        pub mfe: f64,
        /// From open to close in pips, without costs.
        pub result: f64,
        /// From the entry to the first stop loss in pips, which is 1 R. `None`: not known.
        pub risk: Option<f64>,
        /// Of the candles it was read from.
        pub timeframe: Timeframe,
    }

    struct WhatIf {
        /// In pips from the entry.
        pub distance: f64,
        /// Trades that would have ended there.
        pub hit: usize,
        /// Winners among them for a stop, losers for a target.
        pub changed: usize,
        /// The sum of all trades in pips then, without costs.
        pub total: f64,
    }

    struct SymbolExcursions {
        pub symbol: String,
        pub trades: usize,
        pub winners: usize,
        /// The sum as it was, in pips and without costs.
        pub total: f64,
        /// Within this 50, 80 and 90 percent of the winners went against the user before they won.
        pub winners_mae: Option<[f64; 3]>,
        /// `winners_mae` in R, from the winners whose first stop loss is known.
        pub winners_mae_r: Option<[f64; 3]>,
        /// Trades whose first stop loss is known.
        pub with_risk: usize,
        /// How far 50, 80 and 90 percent of the losers were in profit at most.
        pub losers_mfe: Option<[f64; 3]>,
        /// The same trades with another stop, or with another target. Only one of
        /// them at a time, as candles do not tell which would have come first. A wider stop than
        /// the one used cannot be judged.
        pub stops: Vec<WhatIf>,
        pub targets: Vec<WhatIf>,
    }

    struct Excursions {
        pub basis: Basis,
        pub symbols: Vec<SymbolExcursions>,
        /// The newest first.
        pub trades: Vec<Excursion>,
        /// Trades without candles, or too many to look at.
        pub skipped: usize,
    }

    struct FanPoint {
        /// 0 is the begin.
        pub day: usize,
        /// 5, 25, 50, 75 and 95 percent. A run that broke a rule stays where it ended.
        pub balance: [f64; 5],
    }

    struct MonteCarlo {
        pub basis: Basis,
        /// Days with trades that were drawn from, and the trades in them.
        pub days: usize,
        pub trades: usize,
        /// Trades that were left out, as their first stop is not known. `None`: without `riskPerTrade` none are.
        pub without_stop: Option<usize>,
        pub runs: usize,
        /// Days of trading in each run.
        pub horizon: usize,
        pub start: f64,
        /// The user's own limits in money. `None`: not set, or in percent of an unknown balance.
        pub daily_limit: Option<f64>,
        pub max_limit: Option<f64>,
        /// The balance at which the largest loss is reached, as of now.
        pub max_floor: Option<f64>,
        /// How many runs broke the rule at some time, in percent.
        pub daily_broken: Option<f64>,
        pub max_broken: Option<f64>,
        pub any_broken: Option<f64>,
        /// After how many days half of the broken runs had broken.
        pub broken_after: Option<usize>,
        /// Runs that reached the target before they broke a rule, in percent.
        pub target_reached: Option<f64>,
        /// With the rules of the account: runs that did neither until the end, in percent.
        pub still_open: Option<f64>,
        /// It counts with the rules of the account, and a run ends at their target.
        pub by_rules: bool,
        /// The balance at the end, a run that broke a rule stops there. 5, 25, 50, 75 and 95 percent.
        pub balance: [f64; 5],
        /// How it gets there, for every day or for some of a long horizon. The last one is `balance`.
        pub path: Vec<FanPoint>,
        /// The largest fall from a high before, the same quantiles.
        pub drawdown: [f64; 5],
    }
}

/// Positions that are completely closed, the oldest end first. Those opened
/// before the first deal are left out, their begin is unknown.
pub fn trades_of(deals: &[Deal]) -> Vec<Trade> {
    let mut by_position: HashMap<&str, Vec<&Deal>> = HashMap::new();
    for d in deals.iter().filter(|d| d.position != "0" && !d.position.is_empty()) {
        by_position.entry(&d.position).or_default().push(d);
    }
    let mut out: Vec<Trade> = by_position
        .into_values()
        .filter_map(|list| {
            // Not to be split into begin and end.
            if list.iter().any(|d| d.entry == DealEntry::Other) {
                return None;
            }
            let of = |entry| list.iter().filter(move |d| d.entry == entry);
            let lots = |entry| of(entry).map(|d| d.volume).sum::<f64>();
            let price = |entry| of(entry).map(|d| d.price * d.volume).sum::<f64>() / lots(entry);
            let (volume, gone) = (lots(DealEntry::In), lots(DealEntry::Out));
            if volume <= 0.0 || (volume - gone).abs() > 1e-6 {
                return None;
            }
            Some(Trade {
                symbol: list[0].symbol.clone(),
                side: of(DealEntry::In).next()?.side,
                volume,
                open_time: of(DealEntry::In).map(|d| d.time).min()?,
                open_price: price(DealEntry::In),
                close_time: of(DealEntry::Out).map(|d| d.time).max()?,
                close_price: price(DealEntry::Out),
                profit: list.iter().map(|d| d.profit + d.commission + d.swap).sum(),
                stop_loss: None,
            })
        })
        .collect();
    out.sort_by(|a, b| a.close_time.cmp(&b.close_time).then(a.open_time.cmp(&b.open_time)));
    out
}

/// The finest candles that cover a trade with a bearable number.
pub(crate) fn frame(t: &Trade) -> Timeframe {
    let long = t.close_time - t.open_time;
    [Timeframe::M1, Timeframe::M5, Timeframe::M15, Timeframe::H1, Timeframe::H4]
        .into_iter()
        .find(|tf| long / length(*tf) < 1000)
        .unwrap_or(Timeframe::D1)
}

/// From the opening to the first stop loss, in price.
fn risk(t: &Trade) -> Option<f64> {
    let sl = t.stop_loss?;
    let risk = if t.side == Side::Buy { t.open_price - sl } else { sl - t.open_price };
    // A stop on the side of the profit was not the first one.
    (risk > 0.0).then_some(risk)
}

/// The result against the risk. From prices alone, so without commission and swap.
fn in_r(t: &Trade) -> Option<f64> {
    let moved = t.close_price - t.open_price;
    let result = if t.side == Side::Buy { moved } else { -moved };
    Some(result / risk(t)?)
}

/// `c`: candles that cover the trade. `None` if they do not.
pub fn excursion(t: &Trade, c: &[Candle], tf: Timeframe, units: Units) -> Option<Excursion> {
    let first = c.partition_point(|k| k.time + length(tf) <= t.open_time);
    let part = &c[first..c.partition_point(|k| k.time <= t.close_time)];
    if part.first()?.time > t.open_time + length(tf) || t.close_time < t.open_time {
        return None;
    }
    // Both ends were certainly reached.
    let ends = [t.open_price, t.close_price];
    let high = part.iter().map(|k| k.high).chain(ends).fold(f64::MIN, f64::max);
    let low = part.iter().map(|k| k.low).chain(ends).fold(f64::MAX, f64::min);
    let (up, down) = (high - t.open_price, t.open_price - low);
    let moved = t.close_price - t.open_price;
    let (mfe, mae, result) = if t.side == Side::Buy { (up, down, moved) } else { (down, up, -moved) };
    Some(Excursion {
        symbol: t.symbol.clone(),
        side: t.side,
        open_time: t.open_time,
        close_time: t.close_time,
        mae: units.pips(mae),
        mfe: units.pips(mfe),
        result: units.pips(result),
        risk: risk(t).map(|r| units.pips(r)).filter(|r| *r > 0.0),
        timeframe: tf,
    })
}

fn three(v: Vec<f64>, digits: u32) -> Option<[f64; 3]> {
    let v = sorted(v);
    let at = |q| quantile(&v, q).map(|v| round(v, digits));
    Some([at(0.5)?, at(0.8)?, at(0.9)?])
}

fn of_symbol(symbol: &str, all: &[&Excursion]) -> SymbolExcursions {
    let won = |e: &&&Excursion| e.result > 0.0;
    let total = |f: &dyn Fn(&Excursion) -> f64| round(all.iter().map(|e| f(e)).sum(), 1);
    let candidates = |of: &dyn Fn(&Excursion) -> f64| {
        let v = sorted(all.iter().map(|e| of(e)).filter(|v| *v > 0.0).collect());
        let mut out: Vec<f64> =
            [0.2, 0.35, 0.5, 0.65, 0.8, 0.9].iter().filter_map(|q| quantile(&v, *q)).map(|v| round(v, 1)).collect();
        out.retain(|v| *v > 0.0);
        out.dedup();
        out
    };
    let what = |distance: f64, of: &dyn Fn(&Excursion) -> f64, sign: f64| WhatIf {
        distance,
        hit: all.iter().filter(|e| of(e) >= distance).count(),
        changed: all.iter().filter(|e| of(e) >= distance && e.result * sign < 0.0).count(),
        total: total(&|e| if of(e) >= distance { sign * distance } else { e.result }),
    };
    SymbolExcursions {
        symbol: symbol.into(),
        trades: all.len(),
        winners: all.iter().filter(won).count(),
        total: total(&|e| e.result),
        winners_mae: three(all.iter().filter(won).map(|e| e.mae).collect(), 1),
        winners_mae_r: three(all.iter().filter(won).filter_map(|e| Some(e.mae / e.risk?)).collect(), 2),
        with_risk: all.iter().filter(|e| e.risk.is_some()).count(),
        losers_mfe: three(all.iter().filter(|e| e.result < 0.0).map(|e| e.mfe).collect(), 1),
        stops: candidates(&|e| e.mae).into_iter().map(|d| what(d, &|e| e.mae, -1.0)).collect(),
        targets: candidates(&|e| e.mfe).into_iter().map(|d| what(d, &|e| e.mfe, 1.0)).collect(),
    }
}

pub fn excursions(mut all: Vec<Excursion>, skipped: usize) -> Option<Excursions> {
    all.sort_by_key(|e| std::cmp::Reverse(e.close_time));
    let mut by_symbol: BTreeMap<&str, Vec<&Excursion>> = BTreeMap::new();
    all.iter().for_each(|e| by_symbol.entry(&e.symbol).or_default().push(e));
    let symbols: Vec<_> = by_symbol.into_iter().map(|(s, e)| of_symbol(s, &e)).collect();
    let few = symbols.iter().any(|s| s.trades < FEWEST_TRADES);
    let basis = Basis {
        source: Source::Trades,
        timeframe: None,
        from: all.iter().map(|e| e.open_time).min(),
        to: Some(all.first()?.close_time),
        count: all.len(),
        caveats: vec![Caveat::BidOnly, Caveat::CoarseEdges],
    };
    Some(Excursions { basis: basis.few(few), symbols, trades: all, skipped })
}

/// Of the path of a simulation.
const MOST_POINTS: usize = 50;
/// Trades drawn in all runs together, which takes well under a second.
const MOST_DRAWN: usize = 200_000_000;
/// Trades a day in a simulation.
const MOST_PER_DAY: usize = 100;

/// The limits of a run, from the rules of the account if it has some.
enum Limits<'a> {
    Rules(Judge<'a>),
    Simple { daily: Option<f64>, floor: Option<f64>, midnight: f64 },
}

impl Limits<'_> {
    /// Tells the limit that these closed trades broke.
    fn broken(&mut self, balance: f64) -> Option<Limit> {
        match self {
            Self::Rules(judge) => {
                judge.booked(balance);
                judge.seen(balance)
            }
            Self::Simple { daily, floor, midnight } => {
                if floor.is_some_and(|f| balance <= f) {
                    return Some(Limit::Max);
                }
                daily.is_some_and(|l| *midnight - balance >= l).then_some(Limit::Daily)
            }
        }
    }
}

/// What to simulate.
#[derive(Clone, Copy)]
pub struct Simulation {
    /// Days of trading.
    pub horizon: usize,
    pub runs: usize,
    /// Without it that of the rules of the account.
    pub target: Option<f64>,
    /// Draws so many single trades a day. Without it whole days are drawn, so
    /// that trades of a good or bad day stay together.
    pub trades_per_day: Option<usize>,
    /// Every trade risks so many percent of the balance before it. Only trades
    /// with a known stop count then. Without it their profits in money do.
    pub risk_per_trade: Option<f64>,
}

/// The limits are those of the user alone.
pub fn monte_carlo(trades: &[Trade], rules: &RiskSettings, balance: f64, of: Simulation) -> Option<MonteCarlo> {
    let Simulation { horizon, runs, target, trades_per_day, risk_per_trade } = of;
    // What each trade brought: money, or multiples of its risk.
    let mut used: Vec<(&Trade, f64)> =
        trades.iter().filter_map(|t| Some((t, if risk_per_trade.is_some() { in_r(t)? } else { t.profit }))).collect();
    used.sort_by_key(|(t, _)| t.close_time);
    let mut by_day: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    used.iter().for_each(|(t, v)| by_day.entry(t.close_time.div_euclid(DAY)).or_default().push(*v));
    let days: Vec<Vec<f64>> = by_day.into_values().collect();
    let enough = if trades_per_day.is_some() { used.len() >= LEAST_TRADES } else { days.len() >= LEAST_DAYS };
    if !enough || !balance.is_finite() || balance <= 0.0 {
        return None;
    }
    let per_day = trades_per_day.map(|n| n.clamp(1, MOST_PER_DAY));
    let horizon = horizon.clamp(1, 250);
    // At least 2000 runs are left with the most trades and the longest horizon.
    let runs = runs.clamp(100, 20_000).min(MOST_DRAWN / (horizon * per_day.unwrap_or(used.len().div_ceil(days.len()))));
    let part = |l: crate::risk::Limit, of: f64| if l.percent { l.value / 100.0 * of } else { l.value };
    // As the analysis counts them: percent of the starting balance, or else of the balance at midnight.
    let daily = |midnight: f64| rules.daily.map(|l| part(l, rules.start_balance.unwrap_or(midnight)));
    let floor = rules.max.zip(rules.start_balance).map(|(l, start)| start - part(l, start));
    let own = rules.rules.as_ref();
    let judge = own.map(|AccountRules { profile, status }| {
        let mut judge = Judge::new(profile);
        // Where the trailing limit stands by now.
        let peak = status.as_ref().and_then(|s| s.max.as_ref()).map_or(balance, |m| m.from);
        judge.peak = judge.peak.max(peak);
        judge
    });
    // The rules count from the starting balance, a target of the question from now.
    let goal = match (target, own.map(|r| &r.profile)) {
        (Some(t), _) => Some(balance + t),
        (None, Some(p)) => p.target.map(|t| p.start_balance + t.money(p.start_balance)),
        (None, None) => None,
    };
    let mut dice = Dice(used.len() as u64);
    let (mut by_daily, mut by_max, mut reached) = (0, 0, 0);
    let (mut after, mut ends, mut falls) = (vec![], vec![], vec![]);
    let step = horizon.div_ceil(MOST_POINTS);
    let mut path: Vec<(usize, Vec<f64>)> =
        (1..=horizon).filter(|d| d % step == 0 || *d == horizon).map(|d| (d, Vec::with_capacity(runs))).collect();
    for _ in 0..runs {
        let mut limits = judge.map_or(Limits::Simple { daily: None, floor, midnight: balance }, Limits::Rules);
        let (mut now, mut top, mut fall) = (balance, balance, 0f64);
        let (mut done, mut at) = (false, 0);
        'days: for day in 1..=horizon {
            match &mut limits {
                Limits::Rules(judge) => judge.begin_day(now, now),
                Limits::Simple { daily: limit, midnight, .. } => (*limit, *midnight) = (daily(now), now),
            }
            // Empty for single trades, each of them is drawn below.
            let whole = if per_day.is_none() { days[dice.below(days.len())].as_slice() } else { &[] };
            for i in 0..per_day.unwrap_or(whole.len()) {
                let result = whole.get(i).copied().unwrap_or_else(|| used[dice.below(used.len())].1);
                now += risk_per_trade.map_or(result, |percent| now.max(0.0) * percent / 100.0 * result);
                top = top.max(now);
                fall = fall.max(top - now);
                if let Some(limit) = limits.broken(now) {
                    match limit {
                        Limit::Daily => by_daily += 1,
                        Limit::Max => by_max += 1,
                    }
                    after.push(day as f64);
                    break 'days;
                }
                if !done && goal.is_some_and(|g| now >= g) {
                    done = true;
                    reached += 1;
                    if own.is_some() {
                        break 'days;
                    }
                }
            }
            if path[at].0 == day {
                path[at].1.push(now);
                at += 1;
            }
        }
        path[at..].iter_mut().for_each(|p| p.1.push(now));
        ends.push(now);
        falls.push(fall);
    }
    let percent = |n: usize| round(100.0 * n as f64 / runs as f64, 1);
    let five = |v: Vec<f64>| {
        let v = sorted(v);
        [0.05, 0.25, 0.5, 0.75, 0.95].map(|q| round(quantile(&v, q).unwrap_or_default(), 2))
    };
    let broken = after.len();
    let start = own.map(|r| r.profile.start_balance);
    let of_rules = |limit: Option<lumenview_prop::Amount>| Some(limit?.money(start?));
    let (daily_limit, max_limit) = match own.map(|r| &r.profile) {
        Some(p) => (of_rules(p.daily.map(|d| d.limit)), of_rules(p.max.map(|m| m.limit))),
        None => (daily(balance), rules.max.zip(rules.start_balance).map(|(l, start)| part(l, start))),
    };
    let basis = Basis {
        source: Source::Trades,
        timeframe: None,
        from: used.iter().map(|(t, _)| t.open_time).min(),
        to: used.iter().map(|(t, _)| t.close_time).max(),
        count: used.len(),
        caveats: vec![Caveat::Estimate, Caveat::NoFloatingLoss],
    };
    Some(MonteCarlo {
        basis: basis.few((per_day.is_none() && days.len() < FEWEST_DAYS) || used.len() < FEWEST_TRADES),
        days: days.len(),
        trades: used.len(),
        without_stop: risk_per_trade.map(|_| trades.len() - used.len()),
        runs,
        horizon,
        start: balance,
        daily_limit: daily_limit.map(|v| round(v, 2)),
        max_limit: max_limit.map(|v| round(v, 2)),
        max_floor: judge.map_or(floor, |j| j.max_floor()).map(|v| round(v, 2)),
        daily_broken: daily_limit.map(|_| percent(by_daily)),
        max_broken: max_limit.map(|_| percent(by_max)),
        any_broken: daily_limit.or(max_limit).map(|_| percent(broken)),
        broken_after: quantile(&sorted(after), 0.5).map(|v| v.ceil() as usize),
        target_reached: goal.map(|_| percent(reached)),
        still_open: own.map(|_| percent(runs - broken - reached)),
        by_rules: own.is_some(),
        path: std::iter::once(FanPoint { day: 0, balance: [balance; 5] })
            .chain(path.into_iter().map(|(day, all)| FanPoint { day, balance: five(all) }))
            .collect(),
        balance: five(ends),
        drawdown: five(falls),
    })
}
