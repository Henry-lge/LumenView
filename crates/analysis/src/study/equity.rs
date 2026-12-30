//! How the account went trade by trade, and where its profit came from.

use std::collections::BTreeMap;

use super::{Basis, Caveat, Source, Trade};
use crate::clock::{DAY, HOUR, follows_new_york, new_york, session_at, weekday};
use crate::hours::Hours;
use crate::types::{SessionKind, round, types};

types! {
    #[derive(Copy)]
    struct EquityPoint {
        /// When the trade was closed.
        pub time: i64,
        /// The balance after it, or the profit until then if no balance is known.
        pub value: f64,
        /// How far it is below the highest value before, never below 0.
        pub down: f64,
    }

    struct Share {
        /// The symbol, `sunday` to `saturday`, a session, `none` between the sessions, or the begin of a day in
        /// milliseconds.
        pub key: String,
        pub trades: usize,
        pub profit: f64,
    }

    struct Equity {
        pub basis: Basis,
        /// The balance without all profits here. Money paid in or out counts as if it had always been there, so that
        /// it is no profit. `None`: not known, then the values begin at 0.
        pub start: Option<f64>,
        /// One for each closed trade, ascending.
        pub points: Vec<EquityPoint>,
        pub trades: usize,
        /// Trades with a profit, in percent.
        pub won: f64,
        /// All profits against all losses. `None`: there were no losses.
        pub factor: Option<f64>,
        pub profit: f64,
        /// The largest fall from a high before, in money.
        pub drawdown: f64,
        /// By the time a trade was opened. Empty while the broker's clock is not known.
        pub sessions: Vec<Share>,
        /// The best first.
        pub symbols: Vec<Share>,
        /// By the day a trade was closed, on the broker's clock.
        pub weekdays: Vec<Share>,
        /// The newest first.
        pub days: Vec<Share>,
    }
}

const WEEKDAYS: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];

fn shares<K: Ord>(all: &[Trade], key: impl Fn(&Trade) -> K, name: impl Fn(&K) -> String) -> Vec<Share> {
    let mut out: BTreeMap<K, (usize, f64)> = BTreeMap::new();
    for t in all {
        let own = out.entry(key(t)).or_default();
        *own = (own.0 + 1, own.1 + t.profit);
    }
    out.into_iter().map(|(k, (trades, profit))| Share { key: name(&k), trades, profit: round(profit, 2) }).collect()
}

/// `trades`: the oldest end first. `balance`: after the last of them. `clock`:
/// now in UTC, and how far the broker is ahead of it.
pub fn equity(trades: &[Trade], balance: Option<f64>, clock: (i64, Option<i64>), hours: &Hours) -> Option<Equity> {
    let (first, last) = (trades.first()?, trades.last()?);
    let total: f64 = trades.iter().map(|t| t.profit).sum();
    let start = balance.map(|b| b - total);
    let (mut value, mut high, mut drawdown) = (start.unwrap_or(0.0), start.unwrap_or(0.0), 0f64);
    let points = trades.iter().map(|t| {
        value += t.profit;
        high = high.max(value);
        drawdown = drawdown.max(high - value);
        EquityPoint { time: t.close_time, value: round(value, 2), down: round(high - value, 2) }
    });
    let points: Vec<_> = points.collect();
    let sum = |sign: f64| trades.iter().map(|t| (t.profit * sign).max(0.0)).sum::<f64>();
    let (won, lost) = (sum(1.0), sum(-1.0));
    let (now, offset) = clock;
    let mut caveats = vec![];
    let sessions = offset.map_or_else(Vec::new, |offset| {
        let follows = follows_new_york(now, offset);
        if !follows {
            caveats.push(Caveat::ClockShift);
        }
        let utc = |t: i64| t - if follows { new_york(t - offset) + 7 * HOUR } else { offset };
        let place = |t: &Trade| match session_at(utc(t.open_time), hours) {
            Some(SessionKind::Asia) => 0,
            Some(SessionKind::London) => 1,
            Some(SessionKind::Overlap) => 2,
            Some(SessionKind::NewYork) => 3,
            None => 4,
        };
        shares(trades, place, |k| ["asia", "london", "overlap", "newYork", "none"][*k].into())
    });
    let mut symbols = shares(trades, |t| t.symbol.clone(), Clone::clone);
    symbols.sort_by(|a, b| b.profit.total_cmp(&a.profit));
    let mut days = shares(trades, |t| t.close_time.div_euclid(DAY) * DAY, i64::to_string);
    days.reverse();
    let count = trades.iter().filter(|t| t.profit > 0.0).count();
    Some(Equity {
        basis: Basis {
            source: Source::Trades,
            timeframe: None,
            from: trades.iter().map(|t| t.open_time).min().or(Some(first.open_time)),
            to: Some(last.close_time),
            count: trades.len(),
            caveats,
        },
        start: start.map(|s| round(s, 2)),
        points,
        trades: trades.len(),
        won: round(100.0 * count as f64 / trades.len() as f64, 1),
        factor: (lost > 0.0).then(|| round(won / lost, 2)),
        profit: round(total, 2),
        drawdown: round(drawdown, 2),
        sessions,
        symbols,
        // From Monday on.
        weekdays: shares(trades, |t| (weekday(t.close_time) + 6) % 7, |k| WEEKDAYS[((k + 1) % 7) as usize].into()),
        days,
    })
}

#[cfg(test)]
mod tests {
    use lumenview_api::Side;

    use super::*;

    fn trade(symbol: &str, day: i64, hour: i64, profit: f64) -> Trade {
        // A Monday in winter.
        let open = (20_458 + day) * DAY + hour * HOUR;
        Trade {
            symbol: symbol.into(),
            side: Side::Buy,
            volume: 0.1,
            open_time: open,
            open_price: 1.0,
            close_time: open + HOUR,
            close_price: 1.0,
            profit,
            stop_loss: None,
        }
    }

    #[test]
    fn ends_at_the_balance() {
        let t = [
            trade("EURUSD", 0, 10, 100.0),
            trade("EURUSD", 1, 10, -40.0),
            trade("XAUUSD", 1, 18, -10.0),
            trade("XAUUSD", 2, 3, 60.0),
        ];
        let now = 20_461 * DAY;
        let e = equity(&t, Some(10_110.0), (now, Some(2 * HOUR)), &Hours::USUAL).unwrap();
        assert_eq!((e.start, e.profit, e.drawdown, e.won), (Some(10_000.0), 110.0, 50.0, 50.0));
        assert_eq!(e.points.iter().map(|p| p.value).collect::<Vec<_>>(), [10_100.0, 10_060.0, 10_050.0, 10_110.0]);
        assert_eq!(e.points.iter().map(|p| p.down).collect::<Vec<_>>(), [0.0, 40.0, 50.0, 0.0]);
        assert_eq!(e.factor, Some(3.2));
        let of = |s: &[Share]| s.iter().map(|s| (s.key.clone(), s.trades, s.profit)).collect::<Vec<_>>();
        assert_eq!(of(&e.symbols), [("EURUSD".into(), 2, 60.0), ("XAUUSD".into(), 2, 50.0)]);
        // 10 o'clock there is 8 in London, 18 is 11 in New York, 3 is 1 in London.
        assert_eq!(
            of(&e.sessions),
            [("asia".into(), 1, 60.0), ("london".into(), 2, 60.0), ("overlap".into(), 1, -10.0)]
        );
        assert_eq!(
            of(&e.weekdays),
            [("monday".into(), 1, 100.0), ("tuesday".into(), 2, -50.0), ("wednesday".into(), 1, 60.0)]
        );
        assert_eq!(e.days[0].key, (20_460 * DAY).to_string());
    }

    #[test]
    fn begins_at_nothing_without_a_balance() {
        let e = equity(&[trade("EURUSD", 0, 10, -5.0)], None, (0, None), &Hours::USUAL).unwrap();
        assert_eq!((e.start, e.points[0].value, e.drawdown, e.factor), (None, -5.0, 5.0, Some(0.0)));
        assert!(e.sessions.is_empty());
        assert!(equity(&[], Some(1.0), (0, None), &Hours::USUAL).is_none());
    }
}
