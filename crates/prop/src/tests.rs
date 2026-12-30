use std::collections::HashMap;

use lumenview_api::{Deal, DealEntry, OrderKind, OrderRequest, PendingOrder, Position, Quote, Side, SymbolInfo};

use super::*;

/// 2026-01-12, a Monday, midnight UTC. The server is two hours ahead.
const MONDAY: i64 = 1_768_176_000_000;
const OFFSET: i64 = 2 * HOUR;

/// A time in UTC, `day` 0 is that Monday on the server's clock.
fn at(day: i64, hour: i64) -> i64 {
    MONDAY - OFFSET + day * DAY + hour * HOUR
}

fn percent(value: f64) -> Amount {
    Amount { value, percent: true }
}

fn profile() -> Profile {
    Profile {
        name: String::new(),
        start_balance: 10_000.0,
        since: at(0, 1),
        reset: Reset { minutes: 0, zone: Zone::Broker },
        daily: Some(Daily { limit: percent(5.0), base: Base::Higher }),
        max: Some(Max {
            limit: Amount { value: 1000.0, percent: false },
            follows: Follows::Nothing,
            stops_at_start: false,
        }),
        target: Some(percent(8.0)),
        trading_days: Some(3),
        gain_days: Some(GainDays { count: 2, gain: percent(0.5) }),
        best_day: Some(50.0),
        lots: Lots::default(),
        open_trades: None,
        no_hedging: false,
        require_stop: false,
        news: None,
        weekend: None,
        own: vec![],
        warn_at: Some(80.0),
        lock: true,
        early: 0.0,
        unlock: Unlock::NextDay,
    }
}

fn trailing(follows: Follows, stops_at_start: bool) -> Profile {
    let limit = Amount { value: 1000.0, percent: false };
    Profile { daily: None, max: Some(Max { limit, follows, stops_at_start }), ..profile() }
}

fn deal(position: &str, entry: DealEntry, utc: i64, profit: f64) -> Deal {
    Deal {
        ticket: "1".into(),
        order: "1".into(),
        position: position.into(),
        symbol: "EURUSD".into(),
        side: Side::Buy,
        entry,
        volume: 1.0,
        price: 1.1,
        profit,
        commission: 0.0,
        swap: 0.0,
        time: utc + OFFSET,
        magic: None,
        comment: None,
    }
}

/// A trade that is over, opened and closed at these times.
fn trade(name: &str, from: i64, to: i64, profit: f64) -> [Deal; 2] {
    [deal(name, DealEntry::In, from, 0.0), deal(name, DealEntry::Out, to, profit)]
}

fn position(ticket: &str, side: Side, sl: Option<f64>) -> Position {
    Position {
        ticket: ticket.into(),
        symbol: "EURUSD".into(),
        side,
        volume: 1.0,
        open_price: 1.1,
        open_time: 0,
        sl,
        tp: None,
        profit: None,
        swap: None,
        magic: None,
        comment: None,
    }
}

fn pending(side: Side, volume: f64) -> PendingOrder {
    PendingOrder {
        ticket: "9".into(),
        symbol: "EURUSD".into(),
        side,
        kind: OrderKind::Limit,
        volume,
        price: 1.09,
        stop_limit_price: None,
        sl: Some(1.089),
        tp: None,
        magic: None,
        comment: None,
    }
}

/// An account at one moment.
struct Account {
    deals: Vec<Deal>,
    positions: Vec<Position>,
    orders: Vec<PendingOrder>,
    record: Record,
}

impl Account {
    fn new(deals: impl IntoIterator<Item = Deal>) -> Self {
        let mut deals: Vec<_> = deals.into_iter().collect();
        deals.sort_by_key(|d| d.time);
        Self { deals, positions: vec![], orders: vec![], record: Record::default() }
    }

    fn balance(&self, utc: i64) -> f64 {
        10_000.0 + self.deals.iter().filter(|d| d.time <= utc + OFFSET).map(|d| d.profit).sum::<f64>()
    }

    /// `floating`: what the open positions earn.
    fn look(&mut self, p: &Profile, utc: i64, floating: f64) -> Status {
        let deals: Vec<_> = self.deals.iter().filter(|d| d.time <= utc + OFFSET).cloned().collect();
        let balance = self.balance(utc);
        let now = Now {
            clock: Clock { now: utc, offset: OFFSET },
            balance,
            equity: Some(balance + floating),
            certain: true,
            deals: &deals,
            open: Some(Open { positions: &self.positions, orders: &self.orders }),
        };
        evaluate(p, &mut self.record, &now)
    }

    fn order(&mut self, p: &Profile, utc: i64, order: &OrderRequest) -> Verdict {
        let status = self.look(p, utc, 0.0);
        let symbols = HashMap::from([("EURUSD".to_owned(), eurusd())]);
        let quote = Quote { symbol: "EURUSD".into(), bid: 1.1, ask: 1.1002, time: 0, received_at: 0, stale: false };
        let quotes = HashMap::from([("EURUSD".to_owned(), quote)]);
        let balance = self.balance(utc);
        let now = Now {
            clock: Clock { now: utc, offset: OFFSET },
            balance,
            equity: Some(balance),
            certain: true,
            deals: &self.deals,
            open: Some(Open { positions: &self.positions, orders: &self.orders }),
        };
        judge_order(p, &status, &now, &Market { symbols: &symbols, quotes: &quotes, news: Some(false) }, order)
    }
}

fn eurusd() -> SymbolInfo {
    SymbolInfo {
        name: "EURUSD".into(),
        description: None,
        path: None,
        digits: 5,
        contract_size: Some(100_000.0),
        tick_size: Some(1e-5),
        tick_value: Some(1.0),
        volume_min: Some(0.01),
        volume_max: Some(50.0),
        volume_step: Some(0.01),
        tradable: Some(true),
    }
}

fn buy(volume: f64, sl: Option<f64>) -> OrderRequest {
    OrderRequest {
        client_order_id: "1".into(),
        symbol: "EURUSD".into(),
        side: Side::Buy,
        kind: OrderKind::Market,
        volume,
        price: None,
        stop_limit_price: None,
        sl,
        tp: None,
        max_deviation_points: None,
        comment: None,
    }
}

#[test]
fn the_daily_limit_counts_from_the_reset() {
    let mut a =
        Account::new([trade("1", at(0, 9), at(0, 15), 300.0), trade("2", at(1, 9), at(1, 10), -100.0)].concat());
    let s = a.look(&profile(), at(1, 12), 0.0);
    let d = s.daily.unwrap();
    // 5 percent of the start, from what the day began with.
    assert_eq!((d.from, d.floor, d.left, d.used), (10_300.0, 9_800.0, Some(400.0), Some(20.0)));
    assert_eq!((d.level, d.approximate), (Level::Fine, false));
    assert_eq!((s.day_begin, s.next_reset), (at(1, 0), at(2, 0)));
    assert_eq!(a.look(&profile(), at(1, 12), -310.0).daily.unwrap().level, Level::Warn);
    assert_eq!(a.record.log.len(), 1);
    a.look(&profile(), at(1, 13), -310.0);
    assert_eq!(a.record.log.len(), 1, "told once a day");
}

#[test]
fn a_broken_day_locks_until_the_reset() {
    let p = profile();
    let mut a = Account::new([]);
    a.positions = vec![position("1", Side::Buy, None)];
    let s = a.look(&p, at(1, 12), -500.0);
    assert_eq!((s.locked, s.locked_until, s.may_lift), (Some(Limit::Daily), Some(at(2, 0)), false));
    // Better prices, other rules and a new start of the program do not help.
    let soft = Profile { daily: None, lock: false, unlock: Unlock::Confirmed, ..p.clone() };
    a.record = serde_json::from_value(serde_json::to_value(&a.record).unwrap()).unwrap();
    assert_eq!(a.look(&soft, at(1, 13), 200.0).locked, Some(Limit::Daily));
    assert!(!a.record.lift(at(1, 13)));
    assert_eq!(a.look(&p, at(2, 0), 0.0).locked, None);
}

#[test]
fn the_user_may_end_a_lock_if_the_rules_said_so_before() {
    let p = Profile { unlock: Unlock::Confirmed, ..profile() };
    let mut a = Account::new([]);
    a.positions = vec![position("1", Side::Buy, None)];
    assert!(a.look(&p, at(1, 12), -600.0).may_lift);
    assert!(a.record.lift(at(1, 12)));
    let s = a.look(&p, at(1, 13), -600.0);
    assert_eq!((s.locked, s.daily.unwrap().level), (None, Level::Broken));
}

#[test]
fn the_largest_drawdown_locks_until_a_restart() {
    let mut p = Profile { unlock: Unlock::Confirmed, daily: None, ..profile() };
    let mut a = Account::new(trade("1", at(1, 9), at(1, 10), -1000.0));
    // Nobody was there, but the deals tell it.
    a.deals.extend(trade("2", at(2, 9), at(2, 10), 700.0));
    let s = a.look(&p, at(5, 12), 0.0);
    assert_eq!((s.locked, s.locked_until, s.may_lift), (Some(Limit::Max), None, false));
    assert_eq!((a.record.breaks[0].at, a.record.breaks[0].equity), (at(1, 10), 9000.0));
    assert!(!a.record.lift(at(5, 12)));
    a.record.restart(at(5, 12));
    (p.since, p.start_balance) = (at(5, 12), 9700.0);
    let s = a.look(&p, at(5, 13), 0.0);
    assert_eq!((s.locked, s.mismatch, s.max.unwrap().floor), (None, None, 8700.0));
}

#[test]
fn a_past_loss_with_something_open_is_no_proof() {
    let p = Profile { daily: None, ..profile() };
    let mut deals = trade("1", at(1, 9), at(1, 10), -1000.0).to_vec();
    deals.extend(trade("2", at(1, 8), at(1, 20), 900.0));
    // Trade 2 may have been far in profit while 1 was closed.
    assert_eq!(Account::new(deals.clone()).look(&p, at(2, 1), 0.0).locked, None);
    // Something from before the account counts the same way, as long as it is open.
    let mut a = Account::new(trade("1", at(1, 9), at(1, 10), -1000.0));
    a.positions = vec![position("old", Side::Buy, None)];
    assert_eq!(a.look(&p, at(2, 1), 500.0).locked, None);
}

#[test]
fn an_equity_that_nobody_saw_at_the_reset_is_approximate() {
    let p = profile();
    let held = || {
        let mut a = Account::new([deal("1", DealEntry::In, at(0, 20), 0.0)]);
        a.positions = vec![position("1", Side::Buy, None)];
        a
    };
    let mut a = held();
    let d = a.look(&p, at(1, 5), 250.0).daily.unwrap();
    assert_eq!((d.from, d.approximate), (10_000.0, true));
    a.record.correct(&p, Clock { now: at(1, 5), offset: OFFSET }, Some(10_300.0), None);
    let d = a.look(&p, at(1, 5), 250.0).daily.unwrap();
    assert_eq!((d.from, d.floor, d.approximate), (10_300.0, 9800.0, false));
    // It holds for this day only.
    assert!(a.look(&p, at(2, 5), 250.0).daily.unwrap().approximate);

    let mut a = held();
    a.look(&p, at(1, 0) + 5000, 300.0);
    let d = a.look(&p, at(1, 5), 100.0).daily.unwrap();
    assert_eq!((d.from, d.approximate), (10_300.0, false));
}

#[test]
fn a_correction_takes_back_only_what_was_a_guess() {
    let p = Profile { daily: Some(Daily { limit: percent(5.0), base: Base::Equity }), ..profile() };
    let clock = Clock { now: at(1, 5), offset: OFFSET };
    let mut a = Account::new([deal("1", DealEntry::In, at(0, 20), 0.0)]);
    a.positions = vec![position("1", Side::Buy, None)];
    assert_eq!(a.look(&p, at(1, 5), -510.0).locked, Some(Limit::Daily));
    a.record.correct(&p, clock, Some(9900.0), None);
    assert_eq!(a.look(&p, at(1, 5), -510.0).locked, None);

    let mut a = Account::new([]);
    a.positions = vec![position("1", Side::Buy, None)];
    a.look(&p, at(1, 0), 0.0);
    a.look(&p, at(1, 5), -510.0);
    a.record.correct(&p, clock, Some(9900.0), None);
    assert_eq!(a.look(&p, at(1, 5), -510.0).locked, Some(Limit::Daily));
}

#[test]
fn a_moving_floor_never_sinks() {
    let p = trailing(Follows::Equity, false);
    let mut a = Account::new([]);
    a.look(&p, at(0, 1), 0.0);
    a.positions = vec![position("1", Side::Buy, None)];
    let floor = |a: &mut Account, p: &Profile, floating| a.look(p, at(0, 1) + 1000, floating).max.unwrap().floor;
    assert_eq!([0.0, 410.0, 100.0].map(|x| floor(&mut a, &p, x)), [9000.0, 9410.0, 9410.0]);
    let m = a.look(&p, at(0, 1) + 2000, 342.0).max.unwrap();
    assert_eq!((m.from, m.left, m.approximate), (10_410.0, Some(932.0), false));
    assert!(a.look(&p, at(0, 5), 342.0).max.unwrap().approximate, "nobody looked for hours");
    // It locks at the start.
    let p = trailing(Follows::Equity, true);
    assert_eq!(floor(&mut a, &p, 1500.0), 10_000.0);
    assert_eq!(a.look(&p, at(0, 5), 0.0).locked, Some(Limit::Max));
}

#[test]
fn what_moves_the_floor() {
    let deals = [trade("1", at(1, 9), at(1, 10), 600.0), trade("2", at(1, 11), at(1, 12), -200.0)].concat();
    for (follows, before, after) in [
        (Follows::Nothing, 9000.0, 9000.0),
        (Follows::Equity, 9600.0, 9600.0),
        (Follows::Balance, 9600.0, 9600.0),
        (Follows::DayEnd, 9000.0, 9400.0),
    ] {
        let mut a = Account::new(deals.clone());
        let mut floor = |t| a.look(&trailing(follows, false), t, 0.0).max.unwrap().floor;
        assert_eq!((floor(at(1, 13)), floor(at(2, 1))), (before, after), "{follows:?}");
    }
}

#[test]
fn goals_and_days() {
    let days = [
        trade("1", at(0, 9), at(0, 10), 50.0),
        trade("2", at(1, 9), at(1, 10), 49.0),
        trade("3", at(2, 9), at(3, 10), 500.0),
        trade("4", at(4, 9), at(4, 10), 201.0),
    ];
    let mut a = Account::new(days.concat());
    let s = a.look(&profile(), at(4, 12), 0.0);
    let days = |d: DayCount| (d.needed, d.done, d.today);
    // Trade 3 was opened on one day and earned on another.
    assert_eq!(days(s.trading_days.unwrap()), (3, 3, true));
    assert_eq!(days(s.gain_days.unwrap()), (2, 2, true));
    let t = s.target.unwrap();
    assert_eq!((t.target, t.gained, t.left, t.reached), (800.0, 800.0, 0.0, true));
    assert_eq!(s.best_day.unwrap(), BestDay { percent: Some(62.5), limit: 50.0, kept: false });
    assert_eq!(s.days.iter().map(|d| d.result).collect::<Vec<_>>(), [50.0, 49.0, 0.0, 500.0, 201.0]);
}

#[test]
fn a_deposit_is_told_and_proves_nothing() {
    let mut a = Account::new(trade("1", at(1, 9), at(1, 10), -900.0));
    let p = Profile { start_balance: 10_500.0, daily: None, ..profile() };
    let s = a.look(&p, at(2, 9), 0.0);
    assert_eq!((s.mismatch, s.locked), (Some(-500.0), Some(Limit::Max)), "9100 is below 9500 now");
    let p = Profile { start_balance: 9000.0, ..p };
    assert_eq!(Account::new(a.deals).look(&p, at(2, 9), 0.0).locked, None);
}

#[test]
fn unknown_is_neither_kept_nor_broken() {
    let p = profile();
    let mut record = Record::default();
    let clock = Clock { now: at(1, 5), offset: OFFSET };
    let mut now = Now { clock, balance: 10_000.0, equity: None, certain: false, deals: &[], open: None };
    let s = evaluate(&p, &mut record, &now);
    assert_eq!((s.daily.unwrap().level, s.equity, s.locked), (Level::Unknown, None, None));
    // An old price may show a loss, but does not lock for good.
    now.equity = Some(8000.0);
    now.open = Some(Open { positions: &[], orders: &[] });
    let s = evaluate(&p, &mut record, &now);
    assert_eq!((s.daily.unwrap().level, s.locked), (Level::Broken, None));
    let none = HashMap::new();
    let market = Market { symbols: &none, quotes: &HashMap::new(), news: None };
    now.equity = None;
    let s = evaluate(&p, &mut record, &now);
    let v = judge_order(&p, &s, &now, &market, &buy(1.0, Some(1.09)));
    assert_eq!((v.problems, v.refused), (vec![Problem::Unknown], true));
}

#[test]
fn an_order_may_not_lose_more_than_is_left() {
    let p = profile();
    let mut a = Account::new(trade("1", at(1, 9), at(1, 10), -300.0));
    let mut problems = |p: &Profile, o| a.order(p, at(1, 12), &o).problems;
    // 200 are left. From the ask at 1.1002 it is 20 more than from the bid.
    assert_eq!(problems(&p, buy(1.0, Some(1.0983))), []);
    assert_eq!(problems(&p, buy(1.0, Some(1.0982))), [Problem::DailyLoss]);
    let v = a.order(&p, at(1, 12), &buy(1.0, Some(1.0992)));
    assert_eq!((v.loss, v.others, v.refused), (Some(100.0), Some(0.0), false));
    // What is open can lose, too.
    a.positions = vec![position("7", Side::Buy, Some(1.0989))];
    let v = a.order(&p, at(1, 12), &buy(1.0, Some(1.0992)));
    assert_eq!((v.others, v.unlimited, v.problems), (Some(110.0), false, vec![Problem::DailyLoss]));
    // Without the lock the rules only tell.
    assert!(!a.order(&Profile { lock: false, ..p }, at(1, 12), &buy(1.0, Some(1.0992))).refused);
}

#[test]
fn a_stop_loss_is_only_needed_where_the_user_wants_it() {
    let p = profile();
    let strict = Profile { require_stop: true, ..profile() };
    let mut a = Account::new(trade("1", at(1, 9), at(1, 10), -300.0));
    let noon = at(1, 12);
    let v = a.order(&p, noon, &buy(1.0, None));
    assert_eq!((v.loss, v.problems, v.refused), (None, vec![], false));
    let v = a.order(&strict, noon, &buy(1.0, None));
    assert_eq!((v.problems, v.refused), (vec![Problem::NoStop], true));
    assert_eq!(a.order(&strict, noon, &buy(1.0, Some(1.0992))).problems, []);
    // It does not depend on the limits.
    let v = a.order(&Profile { daily: None, max: None, ..strict }, noon, &buy(1.0, None));
    assert_eq!((v.problems, v.refused), (vec![Problem::NoStop], true));

    // 200 are left. What is open can lose 190, or all of it.
    a.positions = vec![position("7", Side::Buy, Some(1.0981))];
    assert_eq!(a.order(&p, noon, &buy(1.0, None)).problems, []);
    a.positions = vec![position("7", Side::Buy, Some(1.0980))];
    let v = a.order(&p, noon, &buy(1.0, None));
    assert_eq!((v.others, v.problems, v.refused), (Some(200.0), vec![Problem::DailyLoss], true));
    // An open position without a stop loss does not stand in the way either.
    a.positions = vec![position("7", Side::Buy, None)];
    let v = a.order(&p, noon, &buy(1.0, None));
    assert_eq!((v.unlimited, v.problems), (true, vec![]));

    let mut a = Account::new(trade("1", at(1, 9), at(1, 10), -500.0));
    let v = a.order(&p, noon, &buy(0.01, None));
    assert_eq!((v.problems, v.refused), (vec![Problem::Locked, Problem::DailyLoss], true));
}

#[test]
fn rules_without_the_stop_loss_field_stay_readable() {
    let off = serde_json::to_value(profile()).unwrap();
    assert!(off.get("requireStop").is_none(), "an older version could not read it");
    assert!(!serde_json::from_value::<Profile>(off).unwrap().require_stop);
    let strict = Profile { require_stop: true, ..profile() };
    let on = serde_json::to_value(&strict).unwrap();
    assert_eq!(on["requireStop"], true);
    assert_eq!(serde_json::from_value::<Profile>(on).unwrap(), strict);
}

#[test]
fn lots_trades_and_hedges() {
    let lots = Lots { per_order: Some(2.0), per_symbol: Some(3.0), total: Some(4.0) };
    let p = Profile { daily: None, max: None, lots, open_trades: Some(3), no_hedging: true, ..profile() };
    let mut a = Account::new([]);
    a.positions = vec![position("1", Side::Buy, None)];
    // A pending order counts as if it were open.
    a.orders = vec![pending(Side::Buy, 1.5)];
    let mut problems = |o| a.order(&p, at(1, 12), &o).problems;
    assert_eq!(problems(buy(0.5, None)), []);
    assert_eq!(problems(buy(0.51, None)), [Problem::LotsPerSymbol]);
    assert_eq!(problems(buy(2.1, None)), [Problem::LotsPerOrder, Problem::LotsPerSymbol, Problem::LotsTotal]);
    assert_eq!(problems(OrderRequest { side: Side::Sell, ..buy(0.1, None) }), [Problem::Hedging]);
    a.positions.push(position("2", Side::Sell, None));
    let s = a.look(&p, at(1, 12), 0.0);
    assert_eq!((s.hedged, s.lots.unwrap().now, s.open_trades.unwrap().kept), (vec!["EURUSD".to_owned()], 3.5, true));
    assert_eq!((s.waiting, s.too_many_lots[0].volume), (1, 3.5));
    let v = a.order(&p, at(1, 12), &buy(0.1, None));
    assert_eq!(v.problems, [Problem::LotsPerSymbol, Problem::OpenTrades, Problem::Hedging]);
}

#[test]
fn before_the_weekend() {
    let p = Profile { daily: None, max: None, weekend: Some(60), ..profile() };
    let mut a = Account::new([]);
    // New York closes on Friday at midnight of the server.
    assert_eq!(a.order(&p, at(4, 22), &buy(0.1, None)).problems, []);
    assert_eq!(a.order(&p, at(4, 23), &buy(0.1, None)).problems, [Problem::Weekend]);
    a.positions = vec![position("1", Side::Buy, None)];
    assert!(!a.look(&p, at(4, 23), 0.0).open_at_weekend && a.look(&p, at(5, 1), 0.0).open_at_weekend);
}

#[test]
fn odd_rules_are_refused() {
    let odd = |change: &dyn Fn(&mut Profile)| {
        let mut p = profile();
        change(&mut p);
        p.validate().is_err()
    };
    assert_eq!(profile().validate(), Ok(()));
    assert!(odd(&|p| p.start_balance = 0.0) && odd(&|p| p.since = 0) && odd(&|p| p.reset.minutes = 1440));
    assert!(odd(&|p| p.daily.as_mut().unwrap().limit = percent(101.0)));
    assert!(odd(&|p| p.max.as_mut().unwrap().limit.value = f64::NAN));
    assert!(odd(&|p| p.lots.total = Some(-1.0)) && odd(&|p| p.warn_at = Some(100.0)));
    assert!(odd(&|p| p.gain_days.as_mut().unwrap().count = 0) && odd(&|p| p.open_trades = Some(0)));
    // A misspelt rule must not count as "no rule".
    let mut json = serde_json::to_value(profile()).unwrap();
    assert_eq!(serde_json::from_value::<Profile>(json.clone()).unwrap(), profile());
    json["maxDrawdown"] = 5.into();
    assert!(serde_json::from_value::<Profile>(json).is_err());
}

#[test]
fn it_can_lock_before_the_limit() {
    let early = Profile { early: 50.0, ..profile() };
    let locked = |p: &Profile, floating| {
        let mut a = Account::new([]);
        a.positions = vec![position("1", Side::Buy, None)];
        a.look(p, at(0, 12), floating).locked
    };
    assert_eq!((locked(&early, -449.0), locked(&early, -450.0)), (None, Some(Limit::Daily)));
    assert_eq!(locked(&profile(), -450.0), None);
    // An order may not lead there either: 460 lost, 500 are allowed.
    let mut a = Account::new([]);
    let order = buy(1.0, Some(1.0956));
    assert_eq!(a.order(&profile(), at(0, 12), &order).problems, []);
    assert_eq!(a.order(&early, at(0, 12), &order).problems, [Problem::DailyLoss]);
}

#[test]
fn the_floor_of_earlier_days_is_told() {
    let mut a =
        Account::new([trade("1", at(0, 9), at(0, 15), 300.0), trade("2", at(1, 9), at(1, 10), -100.0)].concat());
    let s = a.look(&trailing(Follows::Balance, false), at(1, 12), 0.0);
    assert_eq!(s.days.iter().map(|d| d.floor).collect::<Vec<_>>(), [Some(9300.0), Some(9300.0)]);
    assert_eq!(s.today, -100.0);
}
