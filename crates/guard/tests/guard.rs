use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use lumenview_api::*;
use lumenview_guard::sim::{ACCOUNT, FOREIGN, Fail, Fill, MemoryMarks, SimCore};
use lumenview_guard::{Guard, LogEvent, Policy};

struct Setup {
    sim: Arc<SimCore>,
    guard: Guard,
    marks: Arc<MemoryMarks>,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

fn policy() -> Policy {
    Policy {
        enabled: true,
        symbols: Some(vec!["EURUSD".into(), "XAUUSD".into()]),
        require_stop_loss: true,
        max_volume: Some(0.05),
        max_risk_per_order: Some(10.0),
        max_margin_per_order: Some(40.0),
        max_open: Some(3),
        max_daily_loss: Some(20.0),
        max_deviation_points: Some(30),
    }
}

fn locked() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ai.jsonl");
    let sim = Arc::new(SimCore::default());
    let marks = Arc::new(MemoryMarks::default());
    let guard = Guard::open(sim.clone(), &path, marks.clone()).unwrap();
    Setup { sim, guard, marks, path, _dir: dir }
}

fn setup() -> Setup {
    let s = locked();
    s.guard.set_policy(ACCOUNT, policy()).unwrap();
    s
}

fn ai() -> Actor {
    Actor::Ai { client: "test".into() }
}

/// Buys 0.01 EURUSD at 1.1001 and risks about 4.86 with the deviation.
fn buy(id: &str) -> OrderRequest {
    OrderRequest {
        client_order_id: id.into(),
        symbol: "EURUSD".into(),
        side: Side::Buy,
        kind: OrderKind::Market,
        volume: 0.01,
        price: None,
        stop_limit_price: None,
        sl: Some(1.095),
        tp: None,
        max_deviation_points: None,
        comment: None,
    }
}

fn sell(id: &str) -> OrderRequest {
    OrderRequest { side: Side::Sell, sl: Some(1.105), ..buy(id) }
}

fn pending(id: &str) -> OrderRequest {
    OrderRequest { kind: OrderKind::Limit, price: Some(1.099), sl: Some(1.094), ..buy(id) }
}

fn sl(v: f64) -> Modify {
    Modify { sl: Change::Set(v), ..Modify::default() }
}

impl Setup {
    async fn place(&self, r: OrderRequest) -> Result<OrderResult> {
        self.guard.place_order(ACCOUNT, &ai(), r).await
    }
    async fn refused(&self, r: OrderRequest) -> ErrorCode {
        let before = self.sent();
        let code = self.place(r).await.unwrap_err().code;
        assert_eq!(self.sent(), before, "a refused order was sent");
        code
    }
    async fn ticket(&self, r: OrderRequest) -> String {
        self.place(r).await.unwrap().ticket.unwrap()
    }
    async fn modify(&self, ticket: &str, m: Modify) -> Result<OrderResult> {
        self.guard.modify(ACCOUNT, &ai(), ticket, m).await
    }
    fn sent(&self) -> usize {
        self.sim.state().sent.len()
    }
    fn limits(&self, change: impl FnOnce(&mut Policy)) {
        let mut p = policy();
        change(&mut p);
        self.guard.set_policy(ACCOUNT, p).unwrap();
    }
    /// Restarts the program and lets the user allow trading again.
    fn reopen(self) -> Setup {
        let s = self.restart();
        s.guard.set_policy(ACCOUNT, policy()).unwrap();
        s
    }
    fn restart(self) -> Setup {
        let Setup { sim, guard, marks, path, _dir } = self;
        drop(guard);
        let guard = Guard::open(sim.clone(), &path, marks.clone()).unwrap();
        Setup { sim, guard, marks, path, _dir }
    }
}

#[tokio::test]
async fn locked_by_default_but_not_for_the_user() {
    let s = locked();
    assert_eq!(s.refused(buy("1")).await, ErrorCode::TradingDisabled);
    let r = s.guard.place_order(ACCOUNT, &Actor::User, buy("1")).await.unwrap();
    assert_eq!(r.status, OrderStatus::Filled);
    // The AI does not own what the user opened.
    s.guard.set_policy(ACCOUNT, policy()).unwrap();
    let err = s.guard.close(ACCOUNT, &ai(), &r.ticket.unwrap(), None).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotOwned);
}

#[tokio::test]
async fn a_restart_or_logout_ends_the_permission_and_nothing_else() {
    let s = setup();
    s.limits(|p| p.max_daily_loss = Some(9.0));
    s.place(buy("1")).await.unwrap();
    let ticket = s.guard.status(ACCOUNT).owned_tickets[0].clone();
    let s = s.restart();
    let status = s.guard.status(ACCOUNT);
    assert_eq!((status.policy.enabled, status.policy.max_daily_loss), (false, Some(9.0)));
    assert_eq!(status.owned_tickets, std::slice::from_ref(&ticket));
    assert_eq!(s.guard.close(ACCOUNT, &ai(), &ticket, None).await.unwrap_err().code, ErrorCode::TradingDisabled);

    // The loss of the day still counts.
    s.sim.set_price("EURUSD", 1.095, 1.0951);
    s.sim.set_price("EURUSD", 1.1, 1.1001);
    s.limits(|p| p.max_daily_loss = Some(9.0));
    assert_eq!(s.refused(buy("2")).await, ErrorCode::LimitExceeded);

    s.limits(|_| {});
    s.guard.revoke(ACCOUNT).unwrap();
    assert_eq!(s.refused(buy("2")).await, ErrorCode::TradingDisabled);
    s.limits(|_| {});
    s.place(buy("2")).await.unwrap();
}

#[tokio::test]
async fn places_and_closes_its_own() {
    let s = setup();
    let r = s.place(buy("1")).await.unwrap();
    assert_eq!((r.status, r.client_order_id.as_deref()), (OrderStatus::Filled, Some("1")));
    assert_eq!(s.sim.state().sent[0].client_order_id, "ai:1");
    assert_eq!(s.sim.state().sent[0].max_deviation_points, Some(30));
    s.guard.close(ACCOUNT, &ai(), &r.ticket.unwrap(), None).await.unwrap();
    assert_eq!(s.sim.state().positions.len(), 1);
}

#[tokio::test]
async fn leaves_foreign_positions_alone() {
    let s = setup();
    for err in [
        s.guard.close(ACCOUNT, &ai(), FOREIGN, None).await.unwrap_err(),
        s.guard.cancel(ACCOUNT, &ai(), FOREIGN).await.unwrap_err(),
        s.modify(FOREIGN, sl(1.0)).await.unwrap_err(),
    ] {
        assert_eq!(err.code, ErrorCode::NotOwned);
    }
    assert_eq!(s.sim.state().positions[0].volume, 0.5);
}

#[tokio::test]
async fn same_id_is_sent_once() {
    let s = setup();
    let (a, b) = tokio::join!(s.place(buy("1")), s.place(buy("1")));
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(s.sent(), 1);
    let other = OrderRequest { side: Side::Sell, sl: Some(1.105), ..buy("1") };
    assert_eq!(s.refused(other).await, ErrorCode::InvalidArgument);
    let s = s.reopen();
    assert_eq!(s.place(buy("1")).await.unwrap().status, OrderStatus::Filled);
    assert_eq!(s.sent(), 1);
}

/// An AI sends two orders at once, or repeats one that takes long.
#[tokio::test(start_paused = true)]
async fn an_order_waits_only_a_moment_for_the_one_before() {
    let s = setup();
    s.sim.state().late = Duration::from_secs(1);
    let (one, two) = tokio::join!(s.place(buy("1")), s.place(buy("2")));
    assert!(one.is_ok() && two.is_ok() && s.sent() == 2, "{two:?}");
    s.sim.state().late = Duration::from_secs(10);
    let (first, again, other) = tokio::join!(s.place(buy("3")), s.place(buy("3")), s.place(sell("4")));
    assert_eq!(first.unwrap(), again.unwrap());
    assert_eq!((other.unwrap_err().code, s.sent()), (ErrorCode::NotSent, 3));
    let id = |r: &OrderRequest| r.client_order_id.clone();
    assert!(!s.sim.state().sent.iter().map(id).any(|id| id.ends_with('4')));
}

#[tokio::test]
async fn unknown_outcome_blocks_until_the_user_has_checked() {
    let s = setup();
    s.sim.state().fail = Some(Fail::Unknown);
    assert_eq!(s.place(buy("1")).await.unwrap().status, OrderStatus::Unknown);
    assert_eq!(s.place(buy("1")).await.unwrap().status, OrderStatus::Unknown);
    assert_eq!(s.refused(buy("2")).await, ErrorCode::LimitExceeded);
    let s = s.reopen();
    assert_eq!(s.refused(buy("2")).await, ErrorCode::LimitExceeded);
    assert_eq!(s.sent(), 1);
    s.guard.acknowledge(ACCOUNT).await.unwrap();
    assert_eq!(s.place(buy("2")).await.unwrap().status, OrderStatus::Filled);
}

#[tokio::test]
async fn unknown_close_blocks_the_ticket() {
    let s = setup();
    let ticket = s.ticket(OrderRequest { volume: 0.02, sl: Some(1.0975), ..buy("1") }).await;
    s.sim.state().fail = Some(Fail::Unknown);
    let r = s.guard.close(ACCOUNT, &ai(), &ticket, Some(0.01)).await.unwrap();
    assert_eq!(r.status, OrderStatus::Unknown);
    let err = s.guard.close(ACCOUNT, &ai(), &ticket, Some(0.01)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::LimitExceeded);
}

#[tokio::test]
async fn an_order_that_was_not_sent_can_be_repeated() {
    let s = setup();
    s.sim.state().fail = Some(Fail::NotSent);
    assert_eq!(s.place(buy("1")).await.unwrap_err().code, ErrorCode::NotSent);
    assert_eq!(s.place(buy("1")).await.unwrap().status, OrderStatus::Filled);
}

#[tokio::test]
async fn a_rejected_order_is_not_owned_and_blocks_nothing() {
    let s = setup();
    s.sim.state().fail = Some(Fail::Rejected);
    assert_eq!(s.place(buy("1")).await.unwrap().status, OrderStatus::Rejected);
    assert!(s.guard.status(ACCOUNT).owned_tickets.is_empty());
    s.place(buy("2")).await.unwrap();
}

#[tokio::test]
async fn an_order_interrupted_by_a_crash_counts_as_unknown() {
    let s = setup();
    s.place(buy("1")).await.unwrap();
    let Setup { sim, guard, marks, path, _dir } = s;
    drop(guard);
    // The program died before the outcome was written, and while it was.
    let text = std::fs::read_to_string(&path).unwrap();
    let cut = text.trim_end().rfind('\n').unwrap() + 20;
    std::fs::write(&path, &text[..cut]).unwrap();
    let guard = Guard::open(sim.clone(), &path, marks.clone()).unwrap();
    let s = Setup { sim, guard, marks, path, _dir };
    s.limits(|_| {});
    assert_eq!(s.guard.status(ACCOUNT).unknown_orders, ["1"]);
    assert_eq!(s.place(buy("1")).await.unwrap().status, OrderStatus::Unknown);
    assert_eq!(s.refused(buy("2")).await, ErrorCode::LimitExceeded);
    // The cut line was replaced, so the log is still readable.
    assert_eq!(s.reopen().guard.status(ACCOUNT).unknown_orders, ["1"]);
}

#[tokio::test]
async fn emergency_stop() {
    let s = setup();
    let ticket = s.ticket(buy("1")).await;
    s.guard.stop().unwrap();
    assert_eq!(s.refused(buy("2")).await, ErrorCode::TradingDisabled);
    assert_eq!(s.guard.close(ACCOUNT, &ai(), &ticket, None).await.unwrap_err().code, ErrorCode::TradingDisabled);
    let s = s.reopen();
    assert_eq!(s.refused(buy("2")).await, ErrorCode::TradingDisabled);
    s.guard.resume().unwrap();
    assert_eq!(s.refused(buy("2")).await, ErrorCode::TradingDisabled);
    s.limits(|_| {});
    s.place(buy("2")).await.unwrap();
}

#[tokio::test]
async fn the_end_of_the_emergency_stop_allows_nothing() {
    let s = setup();
    let other = Policy { enabled: true, ..Policy::default() };
    s.guard.set_policy("another", other.clone()).unwrap();
    let before = s.guard.status(ACCOUNT).policy;
    let locked = |s: &Setup| {
        // Only the permission is gone.
        assert_eq!(s.guard.status(ACCOUNT).policy, Policy { enabled: false, ..before.clone() });
        assert_eq!(s.guard.status("another").policy, Policy { enabled: false, ..other.clone() });
    };
    assert!(before.enabled);
    s.guard.stop().unwrap();
    locked(&s);
    // Nor does one that was given during the stop.
    s.guard.set_policy(ACCOUNT, before.clone()).unwrap();
    s.guard.resume().unwrap();
    locked(&s);
    assert!(!s.guard.status(ACCOUNT).stopped);
    assert_eq!(s.refused(buy("1")).await, ErrorCode::TradingDisabled);
    let s = s.restart();
    locked(&s);

    // The disk is full.
    s.guard.set_policy(ACCOUNT, before.clone()).unwrap();
    s.guard.set_policy("another", other.clone()).unwrap();
    s.guard.fail_log(&s.path).unwrap();
    assert!(s.guard.stop().is_err());
    locked(&s);
    assert!(s.guard.resume().is_err() && s.guard.status(ACCOUNT).stopped);
    locked(&s);
    assert_eq!(s.refused(buy("1")).await, ErrorCode::TradingDisabled);
}

#[tokio::test]
async fn limits_of_one_order() {
    let s = setup();
    use ErrorCode::*;
    let cases = [
        ("volume", OrderRequest { volume: 0.06, ..buy("x") }, LimitExceeded),
        ("volume step", OrderRequest { volume: 0.015, ..buy("x") }, InvalidArgument),
        ("volume below minimum", OrderRequest { volume: 0.001, ..buy("x") }, InvalidArgument),
        ("no volume", OrderRequest { volume: f64::NAN, ..buy("x") }, InvalidArgument),
        ("no stop loss", OrderRequest { sl: None, ..buy("x") }, LimitExceeded),
        ("stop loss 0", OrderRequest { sl: Some(0.0), ..buy("x") }, InvalidArgument),
        ("stop loss on the wrong side", OrderRequest { sl: Some(1.2), ..buy("x") }, InvalidArgument),
        ("risk", OrderRequest { sl: Some(1.08), ..buy("x") }, LimitExceeded),
        ("price of a market order", OrderRequest { price: Some(1.0), ..buy("x") }, InvalidArgument),
        ("no price", OrderRequest { price: None, ..pending("x") }, InvalidArgument),
        ("no limit", OrderRequest { kind: OrderKind::StopLimit, ..pending("x") }, InvalidArgument),
        ("symbol", OrderRequest { symbol: "BTCUSD".into(), ..buy("x") }, LimitExceeded),
        ("id", OrderRequest { client_order_id: "a b".into(), ..buy("x") }, InvalidArgument),
        ("comment", OrderRequest { comment: Some("x".repeat(19)), ..buy("x") }, InvalidArgument),
    ];
    for (name, order, code) in cases {
        assert_eq!(s.refused(order).await, code, "{name}");
    }
    s.limits(|p| p.max_margin_per_order = Some(1.0));
    assert_eq!(s.refused(buy("x")).await, LimitExceeded);
    // The refused orders are in the log, which must stay readable.
    s.reopen();
}

#[tokio::test]
async fn refuses_what_cannot_be_checked() {
    type Case = (&'static str, fn(&SimCore), ErrorCode);
    let cases: [Case; 6] = [
        ("connection", |c| c.state().connection = ConnectionState::Reconnecting, ErrorCode::NotConnected),
        ("margin mode", |c| c.state().account.margin_mode = None, ErrorCode::TradingDisabled),
        ("netting", |c| c.state().account.margin_mode = Some(MarginMode::Netting), ErrorCode::TradingDisabled),
        ("tick value", |c| c.state().symbols[0].tick_value = None, ErrorCode::LimitExceeded),
        ("volume step", |c| c.state().symbols[0].volume_step = None, ErrorCode::LimitExceeded),
        ("leverage", |c| c.state().account.leverage = 0, ErrorCode::LimitExceeded),
    ];
    for (name, break_it, code) in cases {
        let s = setup();
        break_it(&s.sim);
        assert_eq!(s.refused(buy("1")).await, code, "{name}");
    }
}

#[tokio::test(start_paused = true)]
async fn refuses_old_quotes() {
    let s = setup();
    s.sim.state().quotes[0].stale = true;
    assert_eq!(s.refused(buy("1")).await, ErrorCode::NoQuote);
}

#[tokio::test]
async fn counts_what_is_open() {
    let s = setup();
    s.limits(|p| p.max_open = Some(2));
    let order = s.ticket(pending("1")).await;
    s.place(buy("2")).await.unwrap();
    assert_eq!(s.refused(buy("3")).await, ErrorCode::LimitExceeded);
    s.guard.cancel(ACCOUNT, &ai(), &order).await.unwrap();
    s.place(buy("3")).await.unwrap();
}

#[tokio::test]
async fn counts_an_order_the_server_does_not_list_yet() {
    let s = setup();
    s.limits(|p| p.max_open = Some(1));
    s.place(buy("1")).await.unwrap();
    s.sim.state().positions.clear();
    assert_eq!(s.refused(buy("2")).await, ErrorCode::LimitExceeded);
}

#[tokio::test]
async fn daily_loss_includes_what_open_stops_could_cost() {
    let s = setup();
    s.limits(|p| p.max_daily_loss = Some(12.0));
    // About 4.9 each: the third one could take the loss past 12.
    s.place(buy("1")).await.unwrap();
    s.place(pending("2")).await.unwrap();
    assert_eq!(s.refused(buy("3")).await, ErrorCode::LimitExceeded);
}

#[tokio::test]
async fn daily_loss_counts_only_the_ai_and_only_today() {
    let s = setup();
    s.limits(|p| p.max_daily_loss = Some(9.0));
    s.sim.state().positions[0].sl = Some(1.096);
    s.place(buy("1")).await.unwrap();
    // Hits both stops. The one of the bot loses 180 and does not matter here.
    s.sim.set_price("EURUSD", 1.095, 1.0951);
    s.sim.set_price("EURUSD", 1.1, 1.1001);
    assert_eq!(s.sim.state().deals.len(), 2);
    assert_eq!(s.refused(buy("2")).await, ErrorCode::LimitExceeded);

    s.guard.set_policy(ACCOUNT, Policy { max_daily_loss: Some(15.0), ..policy() }).unwrap();
    s.place(OrderRequest { client_order_id: "3".into(), ..buy("3") }).await.unwrap();
    // On the next day the loss is history, the open position still counts.
    s.sim.state().quotes[0].time += 86_400_000;
    s.place(buy("4")).await.unwrap();
}

#[tokio::test]
async fn stops_may_shrink_a_risk_but_not_raise_it_past_a_limit() {
    let s = setup();
    let ticket = s.ticket(buy("1")).await;
    s.modify(&ticket, sl(1.092)).await.unwrap();
    for bad in [sl(1.08), sl(-1.0), Modify { sl: Change::Clear, ..Modify::default() }] {
        assert!(s.modify(&ticket, bad).await.is_err());
    }
    assert_eq!(s.sim.state().positions[1].sl, Some(1.092));
    // Also with the daily limit used up.
    s.limits(|p| p.max_daily_loss = Some(0.5));
    s.modify(&ticket, sl(1.096)).await.unwrap();
    assert_eq!(s.modify(&ticket, sl(1.095)).await.unwrap_err().code, ErrorCode::LimitExceeded);
}

#[tokio::test]
async fn a_pending_order_cannot_be_moved_away_from_its_stop() {
    let s = setup();
    let ticket = s.ticket(pending("1")).await;
    let price = |p| Modify { price: Some(p), ..Modify::default() };
    s.modify(&ticket, price(1.098)).await.unwrap();
    // The server hides the stop loss of 1.094, the guard remembers it.
    assert_eq!(s.modify(&ticket, price(1.12)).await.unwrap_err().code, ErrorCode::LimitExceeded);
    s.modify(&ticket, sl(1.092)).await.unwrap();
    assert_eq!(s.modify(&ticket, price(1.1035)).await.unwrap_err().code, ErrorCode::LimitExceeded);
}

#[tokio::test]
async fn the_log_tells_everything_and_is_set_aside_when_damaged() {
    let s = setup();
    s.place(buy("1")).await.unwrap();
    s.refused(OrderRequest { sl: None, ..buy("2") }).await;
    let log = s.guard.log(3);
    assert!(matches!(log[0].event, LogEvent::Refused { .. }));
    assert!(matches!(log[1].event, LogEvent::Outcome { .. }));
    assert!(matches!(log[2].event, LogEvent::Intent { .. }));

    assert!(Guard::open(s.sim.clone(), &s.path, s.marks.clone()).is_err(), "two processes share one log");
    let Setup { sim, guard, marks, path, _dir } = s;
    drop(guard);
    let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(b"nonsense\n").unwrap();
    drop(file);
    let s = Setup { guard: Guard::open(sim.clone(), &path, marks.clone()).unwrap(), sim, marks, path, _dir };
    let status = s.guard.status(ACCOUNT);
    assert!(status.history_lost && status.owned_tickets.is_empty());
    assert_eq!(s.guard.set_policy(ACCOUNT, policy()).unwrap_err().code, ErrorCode::TradingDisabled);
    let kept = std::fs::read_dir(s.path.parent().unwrap()).unwrap();
    assert_eq!(kept.filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().contains("damaged")).count(), 1);
}

#[tokio::test]
async fn a_deleted_log_locks_until_the_next_day_and_a_check() {
    let s = setup();
    let ticket = s.ticket(buy("1")).await;
    std::fs::remove_file(&s.path).unwrap();
    let s = s.restart();
    let enable = |s: &Setup| s.guard.set_policy(ACCOUNT, policy());
    assert!(s.guard.status(ACCOUNT).history_lost);
    assert_eq!(enable(&s).unwrap_err().code, ErrorCode::TradingDisabled);
    // Limits may be prepared, that alone unlocks nothing.
    s.guard.set_policy(ACCOUNT, Policy { enabled: false, ..policy() }).unwrap();
    assert!(enable(&s).is_err());
    assert_eq!(s.guard.acknowledge(ACCOUNT).await.unwrap_err().code, ErrorCode::LimitExceeded);
    assert_eq!(s.refused(buy("2")).await, ErrorCode::TradingDisabled);

    // Two days later, still locked until the user has checked.
    let Setup { sim, guard, marks, path, _dir } = s;
    drop(guard);
    let text = std::fs::read_to_string(&path).unwrap();
    let entries: Vec<String> = text
        .lines()
        .map(|line| {
            let mut entry: serde_json::Value = serde_json::from_str(line).unwrap();
            entry["time"] = (entry["time"].as_i64().unwrap() - 2 * 86_400_000).into();
            format!("{entry}\n")
        })
        .collect();
    std::fs::write(&path, entries.concat()).unwrap();
    let s = Setup { guard: Guard::open(sim.clone(), &path, marks.clone()).unwrap(), sim, marks, path, _dir };
    assert!(enable(&s).is_err());
    s.guard.acknowledge(ACCOUNT).await.unwrap();
    enable(&s).unwrap();
    assert!(!s.guard.status(ACCOUNT).history_lost);
    // The earlier position now belongs to the user.
    assert_eq!(s.guard.close(ACCOUNT, &ai(), &ticket, None).await.unwrap_err().code, ErrorCode::NotOwned);
    s.place(buy("2")).await.unwrap();
    s.reopen().place(buy("3")).await.unwrap();
}

#[tokio::test]
async fn no_permission_without_the_mark() {
    let s = locked();
    let broken = |on| s.marks.broken.store(on, std::sync::atomic::Ordering::Relaxed);
    broken(true);
    assert!(s.guard.set_policy(ACCOUNT, policy()).is_err());
    assert_eq!(s.refused(buy("1")).await, ErrorCode::TradingDisabled);
    broken(false);
    s.guard.set_policy(ACCOUNT, policy()).unwrap();
    assert!(s.marks.marked.lock().unwrap().contains(ACCOUNT));
}

#[tokio::test]
async fn limits_must_be_numbers() {
    let s = setup();
    for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
        assert!(s.guard.set_policy(ACCOUNT, Policy { max_daily_loss: Some(bad), ..policy() }).is_err());
    }
}

/// A deal that closes `position` with the order `order`.
fn close_deal(s: &Setup, order: &str, position: &str, profit: f64) {
    let mut state = s.sim.state();
    let time = state.quotes[0].time;
    let ticket = format!("d{}", state.deals.len());
    state.positions.retain(|p| p.ticket != position);
    state.deals.push(Deal {
        ticket,
        order: order.into(),
        position: position.into(),
        symbol: "EURUSD".into(),
        side: Side::Sell,
        entry: DealEntry::Out,
        volume: 0.01,
        price: 1.1,
        profit,
        commission: 0.0,
        swap: 0.0,
        time,
        magic: None,
        comment: None,
    });
}

#[tokio::test]
async fn closed_against_a_foreign_position() {
    // The server books the common result on either of the two deals.
    for (own, foreign) in [(-10.0, 0.0), (0.0, -10.0)] {
        let s = setup();
        s.limits(|p| p.max_daily_loss = Some(14.0));
        let ticket = s.ticket(buy("1")).await;
        let other = s.ticket(buy("2")).await;
        close_deal(&s, "77", &ticket, own);
        close_deal(&s, "77", FOREIGN, foreign);
        assert_eq!(s.refused(buy("3")).await, ErrorCode::LimitExceeded);
        assert_eq!(s.guard.status(ACCOUNT).mixed_closes, ["77"]);
        // What lowers the risk stays possible.
        s.modify(&other, sl(1.096)).await.unwrap();
        s.guard.close(ACCOUNT, &ai(), &other, None).await.unwrap();

        // Also after a restart, until the user has checked.
        let s = s.reopen();
        assert_eq!(s.refused(buy("3")).await, ErrorCode::LimitExceeded);
        s.guard.acknowledge(ACCOUNT).await.unwrap();
        assert!(s.guard.status(ACCOUNT).mixed_closes.is_empty());
        // The loss of 10 still counts.
        s.limits(|p| p.max_daily_loss = Some(14.0));
        assert_eq!(s.refused(buy("3")).await, ErrorCode::LimitExceeded);
        s.limits(|p| p.max_daily_loss = Some(30.0));
        s.place(buy("3")).await.unwrap();
    }
}

#[tokio::test]
async fn a_profit_shared_with_a_foreign_position_is_not_credited() {
    let s = setup();
    s.limits(|p| (p.max_daily_loss, p.max_open) = (Some(14.0), Some(9)));
    let (a, b) = (s.ticket(buy("1")).await, s.ticket(buy("2")).await);
    close_deal(&s, "77", &a, 50.0);
    close_deal(&s, "77", FOREIGN, 0.0);
    close_deal(&s, "78", &b, -11.0);
    s.refused(buy("3")).await;
    s.guard.acknowledge(ACCOUNT).await.unwrap();
    assert_eq!(s.refused(buy("3")).await, ErrorCode::LimitExceeded);
}

#[tokio::test]
async fn closes_that_are_the_ais_own() {
    let s = setup();
    s.limits(|p| (p.max_daily_loss, p.max_open) = (Some(26.0), Some(9)));
    let (a, b) = (s.ticket(buy("1")).await, s.ticket(buy("2")).await);
    // Against each other, and one order that was filled in two parts. Deals
    // without an order do not belong together.
    close_deal(&s, "77", &a, -4.0);
    close_deal(&s, "77", &b, 0.0);
    close_deal(&s, "78", &a, -2.0);
    close_deal(&s, "78", &a, -2.0);
    close_deal(&s, "0", &a, -1.0);
    close_deal(&s, "0", FOREIGN, -500.0);
    // 9 lost, and three times about 4.9 at risk, as the first two are too new
    // to count as closed.
    s.place(buy("3")).await.unwrap();
    assert!(s.guard.status(ACCOUNT).mixed_closes.is_empty());
    close_deal(&s, "79", &a, -3.0);
    assert_eq!(s.refused(buy("4")).await, ErrorCode::LimitExceeded);
}

#[tokio::test]
async fn a_filled_order_without_a_ticket_counts_as_unknown() {
    let s = setup();
    s.sim.state().fail = Some(Fail::NoTicket);
    assert_eq!(s.place(buy("1")).await.unwrap().status, OrderStatus::Filled);
    assert_eq!(s.refused(buy("2")).await, ErrorCode::LimitExceeded);
    assert_eq!(s.guard.status(ACCOUNT).unknown_orders, ["1"]);
}

#[tokio::test]
async fn moving_a_pending_order_keeps_the_stops_the_server_hides() {
    let s = setup();
    let ticket = s.ticket(OrderRequest { tp: Some(1.12), ..pending("1") }).await;
    s.modify(&ticket, Modify { price: Some(1.098), ..Modify::default() }).await.unwrap();
    let all = |sl| Modify { price: None, sl: Change::Set(sl), tp: Change::Set(1.12), only_tighter: false };
    assert_eq!(s.sim.state().modified[0], Modify { price: Some(1.098), ..all(1.094) });
    s.modify(&ticket, sl(1.095)).await.unwrap();
    assert_eq!(s.sim.state().modified[1], all(1.095));
    let clear = Modify { tp: Change::Clear, ..Modify::default() };
    s.modify(&ticket, clear).await.unwrap();
    s.modify(&ticket, Modify { price: Some(1.099), ..Modify::default() }).await.unwrap();
    let last = Modify { price: Some(1.099), sl: Change::Set(1.095), tp: Change::Keep, only_tighter: false };
    assert_eq!(s.sim.state().modified[3], last);
    // Beyond the price it would be no stop loss.
    assert_eq!(s.modify(&ticket, sl(1.0995)).await.unwrap_err().code, ErrorCode::InvalidArgument);
}

#[tokio::test(start_paused = true)]
async fn limits_changed_during_the_check_count() {
    let s = setup();
    s.sim.state().quotes[0].stale = true;
    // The check waits for a quote while the user lowers a limit.
    let (r, ()) = tokio::join!(s.place(buy("1")), async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        s.limits(|p| p.max_risk_per_order = Some(1.0));
        s.sim.state().quotes[0].stale = false;
    });
    assert_eq!(r.unwrap_err().code, ErrorCode::NotSent);
    assert_eq!(s.sent(), 0);
}

/// A buy above the market, with the same distance to its stop loss as [`buy`].
fn stop(id: &str) -> OrderRequest {
    OrderRequest { kind: OrderKind::Stop, price: Some(1.101), sl: Some(1.096), ..buy(id) }
}

fn stop_limit(id: &str) -> OrderRequest {
    OrderRequest { kind: OrderKind::StopLimit, stop_limit_price: Some(1.1005), sl: Some(1.0955), ..stop(id) }
}

#[tokio::test]
async fn every_kind_of_pending_order_is_placed_changed_and_cancelled() {
    for order in [pending("1"), stop("1"), stop_limit("1")] {
        let s = setup();
        assert_eq!(s.place(order.clone()).await.unwrap().status, OrderStatus::Placed);
        assert_eq!(s.place(order.clone()).await.unwrap().status, OrderStatus::Placed);
        assert_eq!(s.sent(), 1, "the same id was sent twice");
        let ticket = s.sim.state().orders[0].ticket.clone();
        let price = order.price.unwrap() + 0.0002;
        s.modify(&ticket, Modify { price: Some(price), ..Modify::default() }).await.unwrap();
        assert_eq!(s.sim.state().orders[0].price, price);
        s.guard.cancel(ACCOUNT, &ai(), &ticket).await.unwrap();
        assert!(s.sim.state().orders.is_empty());

        // Each limit counts from the price of the order, not from the market.
        let mut refused = vec![
            (OrderRequest { sl: None, ..order.clone() }, ErrorCode::LimitExceeded),
            (OrderRequest { sl: Some(1.08), ..order.clone() }, ErrorCode::LimitExceeded),
            (OrderRequest { volume: 0.06, ..order.clone() }, ErrorCode::LimitExceeded),
            (OrderRequest { symbol: "BTCUSD".into(), ..order.clone() }, ErrorCode::LimitExceeded),
        ];
        if order.kind != OrderKind::Limit {
            // Would be filled at once at the market, far above its price.
            let below = OrderRequest { price: Some(1.09), sl: Some(1.089), ..order.clone() };
            refused.push((below, ErrorCode::InvalidArgument));
        }
        for (i, (order, code)) in refused.into_iter().enumerate() {
            let order = OrderRequest { client_order_id: format!("r{i}"), ..order };
            assert_eq!(s.refused(order.clone()).await, code, "{order:?}");
        }
        s.guard.revoke(ACCOUNT).unwrap();
        assert_eq!(s.refused(OrderRequest { client_order_id: "2".into(), ..order }).await, ErrorCode::TradingDisabled);
    }
}

#[tokio::test]
async fn a_stop_order_cannot_be_moved_to_the_wrong_side() {
    let s = setup();
    let ticket = s.ticket(stop("1")).await;
    let change = Modify { price: Some(1.0999), ..Modify::default() };
    assert_eq!(s.modify(&ticket, change).await.unwrap_err().code, ErrorCode::InvalidArgument);
}

#[tokio::test]
async fn pending_orders_of_others_stay_alone() {
    let s = setup();
    let user = s.guard.place_order(ACCOUNT, &Actor::User, pending("u")).await.unwrap().ticket.unwrap();
    assert_eq!(s.modify(&user, sl(1.095)).await.unwrap_err().code, ErrorCode::NotOwned);
    assert_eq!(s.guard.cancel(ACCOUNT, &ai(), &user).await.unwrap_err().code, ErrorCode::NotOwned);
}

#[tokio::test]
async fn a_filled_order_stays_the_ais_even_with_another_ticket() {
    for (fill, restart) in [(Fill::SameTicket, false), (Fill::NewTicket, false), (Fill::NewTicket, true)] {
        let mut s = setup();
        s.limits(|p| p.max_open = Some(1));
        s.sim.state().fill = fill;
        let order = s.ticket(stop("1")).await;
        // A sight of the list, as after a while.
        assert_eq!(s.refused(buy("2")).await, ErrorCode::LimitExceeded);
        s.sim.set_price("EURUSD", 1.1012, 1.1013);
        let ticket = s.sim.state().positions[1].ticket.clone();
        assert_eq!(ticket == order, fill == Fill::SameTicket);
        if restart {
            s = s.restart();
        }
        s.limits(|p| p.max_open = Some(1));
        assert_eq!(s.refused(buy("3")).await, ErrorCode::LimitExceeded, "{fill:?} {restart}");
        s.modify(&ticket, sl(1.097)).await.unwrap();
        s.guard.close(ACCOUNT, &ai(), &ticket, None).await.unwrap();
        s.place(buy("4")).await.unwrap();
        // Its loss counts, too.
        s.limits(|p| p.max_daily_loss = Some(5.0));
        s.sim.state().deals.iter_mut().filter(|d| d.position == ticket).for_each(|d| d.profit = -3.0);
        assert_eq!(s.refused(buy("5")).await, ErrorCode::LimitExceeded);
    }
}

#[tokio::test]
async fn a_fill_that_nobody_can_assign_blocks_until_the_user_has_checked() {
    let s = setup();
    s.sim.state().fill = Fill::Untraced;
    s.place(stop("1")).await.unwrap();
    s.place(buy("2")).await.unwrap();
    s.sim.set_price("EURUSD", 1.1012, 1.1013);
    assert_eq!(s.refused(buy("3")).await, ErrorCode::LimitExceeded);
    assert_eq!(s.guard.status(ACCOUNT).unknown_orders, ["1"]);
    let s = s.reopen();
    assert_eq!(s.refused(buy("3")).await, ErrorCode::LimitExceeded);
    s.guard.acknowledge(ACCOUNT).await.unwrap();
    s.place(buy("3")).await.unwrap();
    // Checked once is enough.
    let s = s.reopen();
    s.limits(|p| (p.max_open, p.max_daily_loss) = (Some(9), Some(90.0)));
    s.place(buy("4")).await.unwrap();
    assert!(s.guard.status(ACCOUNT).unknown_orders.is_empty());
}

impl Setup {
    fn orders(&self) -> usize {
        self.sim.state().orders.len()
    }
    fn cancelling(&self) -> bool {
        self.guard.status(ACCOUNT).cancelling
    }
}

/// Longer than the longest pause between two attempts.
async fn later() {
    tokio::time::sleep(Duration::from_secs(150)).await;
}

#[tokio::test(start_paused = true)]
async fn the_emergency_stop_cancels_the_pending_orders_of_the_ai() {
    let s = setup();
    s.guard.place_order(ACCOUNT, &Actor::User, pending("u")).await.unwrap();
    s.place(buy("1")).await.unwrap();
    s.place(pending("2")).await.unwrap();
    s.place(stop("3")).await.unwrap();
    s.guard.stop().unwrap();
    // Locked before anything is cancelled.
    assert_eq!((s.orders(), s.cancelling(), s.guard.status(ACCOUNT).stopped), (3, true, true));
    assert_eq!(s.refused(buy("4")).await, ErrorCode::TradingDisabled);
    later().await;
    // The order of the user and all positions are left.
    assert_eq!((s.orders(), s.sim.state().positions.len(), s.cancelling()), (1, 2, false));
    s.guard.resume().unwrap();
    s.limits(|_| {});
    s.place(buy("5")).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_emergency_stop_catches_an_order_on_its_way() {
    let s = setup();
    s.sim.state().late = Duration::from_secs(1);
    let (placed, ()) = tokio::join!(s.place(pending("1")), async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        s.guard.stop().unwrap();
        assert!(s.cancelling());
    });
    assert_eq!(placed.unwrap().status, OrderStatus::Placed);
    later().await;
    assert_eq!((s.orders(), s.cancelling()), (0, false));
}

#[tokio::test(start_paused = true)]
async fn the_emergency_stop_tells_of_an_order_it_cannot_cancel() {
    let s = setup();
    s.place(pending("1")).await.unwrap();
    s.sim.state().fail = Some(Fail::Unknown);
    assert_eq!(s.place(stop("2")).await.unwrap().status, OrderStatus::Unknown);
    s.guard.stop().unwrap();
    later().await;
    // The second one has no ticket and is still at the broker.
    assert_eq!((s.orders(), s.cancelling()), (1, false));
    let told = |s: &Setup| s.guard.status(ACCOUNT).unknown_pending == ["2"];
    assert!(told(&s));
    let is_end = |e: &LogEvent| matches!(e, LogEvent::Clearing { done: true, unclear } if *unclear == ["2"]);
    assert!(s.guard.log(20).iter().any(|e| is_end(&e.event)));
    let s = s.restart();
    assert!(told(&s));
    s.guard.acknowledge(ACCOUNT).await.unwrap();
    assert!(!told(&s));
}

#[tokio::test(start_paused = true)]
async fn cancelling_waits_until_everything_is_certain_and_survives_a_restart() {
    let mut s = setup();
    s.place(pending("1")).await.unwrap();
    s.sim.state().connection = ConnectionState::Reconnecting;
    s.guard.stop().unwrap();
    later().await;
    assert_eq!((s.orders(), s.cancelling()), (1, true));
    // The end of the stop changes nothing about it, and allows nothing.
    s.guard.resume().unwrap();
    assert_eq!(s.guard.set_policy(ACCOUNT, policy()).unwrap_err().code, ErrorCode::LimitExceeded);
    s = s.restart();
    assert!(s.cancelling());
    s.sim.state().unconfirmed = true;
    s.sim.state().connection = ConnectionState::Connected;
    later().await;
    assert_eq!((s.orders(), s.cancelling()), (1, true));
    s.sim.state().unconfirmed = false;
    // The first attempts are refused and lost.
    s.sim.state().fail = Some(Fail::Rejected);
    later().await;
    later().await;
    assert_eq!((s.orders(), s.cancelling()), (0, false));
    s.limits(|_| {});
    assert!(!s.restart().cancelling());
}

#[tokio::test(start_paused = true)]
async fn an_order_filled_before_it_is_cancelled_stays_open() {
    let s = setup();
    s.sim.state().fill = Fill::NewTicket;
    s.place(stop("1")).await.unwrap();
    s.sim.state().connection = ConnectionState::Reconnecting;
    s.guard.stop().unwrap();
    s.sim.set_price("EURUSD", 1.1012, 1.1013);
    s.sim.state().connection = ConnectionState::Connected;
    later().await;
    let ticket = s.sim.state().positions[1].ticket.clone();
    let status = s.guard.status(ACCOUNT);
    assert!(!status.cancelling && status.owned_tickets.contains(&ticket));
    assert_eq!(s.sim.state().positions[1].sl, Some(1.096));
}

#[tokio::test(start_paused = true)]
async fn the_end_of_the_permission_leaves_orders_until_the_user_cancels_them() {
    let s = setup();
    s.place(pending("1")).await.unwrap();
    s.guard.revoke(ACCOUNT).unwrap();
    later().await;
    assert_eq!((s.orders(), s.cancelling()), (1, false));
    s.limits(|_| {});
    s.guard.cancel_orders(ACCOUNT).unwrap();
    assert!(!s.guard.status(ACCOUNT).policy.enabled);
    // Also if the disk is full.
    s.guard.fail_log(&s.path).unwrap();
    later().await;
    assert_eq!((s.orders(), s.cancelling()), (0, false));
}

#[tokio::test]
async fn sends_nothing_while_the_positions_are_uncertain() {
    let s = setup();
    let ticket = s.ticket(buy("1")).await;
    s.sim.state().unconfirmed = true;
    assert_eq!(s.refused(buy("2")).await, ErrorCode::Unconfirmed);
    assert_eq!(s.modify(&ticket, sl(1.097)).await.unwrap_err().code, ErrorCode::Unconfirmed);
    assert_eq!(s.guard.close(ACCOUNT, &ai(), &ticket, None).await.unwrap_err().code, ErrorCode::Unconfirmed);
    assert_eq!(s.guard.cancel(ACCOUNT, &ai(), &ticket).await.unwrap_err().code, ErrorCode::Unconfirmed);
    assert_eq!((s.sent(), s.sim.state().modified.len()), (1, 0));
    // The same id can be used once the positions are certain again.
    s.sim.state().unconfirmed = false;
    s.place(buy("2")).await.unwrap();
    s.guard.close(ACCOUNT, &ai(), &ticket, None).await.unwrap();
}

#[tokio::test]
async fn the_wish_for_a_tighter_stop_loss_only_reaches_the_core() {
    let s = setup();
    let ticket = s.ticket(buy("1")).await;
    let old = s.sim.state().positions.iter().find(|p| p.ticket == ticket).unwrap().sl.unwrap();
    let tight = |v| Modify { only_tighter: true, ..sl(v) };
    for (by, v) in [(ai(), old + 0.0001), (Actor::User, old + 0.0002)] {
        s.guard.modify(ACCOUNT, &by, &ticket, tight(v)).await.unwrap();
        assert_eq!(s.sim.state().modified.last(), Some(&tight(v)));
        let refused = s.guard.modify(ACCOUNT, &by, &ticket, tight(v)).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotTighter);
    }
    // The rules for the AI stay.
    let clear = Modify { sl: Change::Clear, ..tight(1.0) };
    assert_eq!(s.modify(&ticket, clear).await.unwrap_err().code, ErrorCode::LimitExceeded);
}

/// What the user gets who only turns the switch on.
fn unlimited() -> Setup {
    let s = locked();
    s.guard.set_policy(ACCOUNT, Policy { enabled: true, ..Policy::default() }).unwrap();
    s
}

#[tokio::test]
async fn without_limits_everything_goes_that_the_broker_takes() {
    let s = unlimited();
    // Real money, too.
    (s.sim.state().account.simulation, s.sim.state().account.is_demo) = (false, Some(false));
    s.sim.state().account.leverage = 0;
    s.sim.state().symbols[0].tick_value = None;
    let big = OrderRequest { volume: 20.0, sl: None, ..buy("1") };
    let ticket = s.ticket(big.clone()).await;
    // Nothing is added to the order.
    assert_eq!(s.sim.state().sent[0].max_deviation_points, None);
    for (i, order) in [pending("2"), stop("3"), stop_limit("4")].into_iter().enumerate() {
        s.place(OrderRequest { sl: None, volume: 5.0 + i as f64, ..order }).await.unwrap();
    }
    s.place(OrderRequest { symbol: "XAUUSD".into(), sl: None, ..buy("5") }).await.unwrap();
    // A stop loss can be set and removed again.
    s.modify(&ticket, sl(1.0)).await.unwrap();
    s.modify(&ticket, Modify { sl: Change::Clear, ..Modify::default() }).await.unwrap();
    // A loss locks nothing.
    close_deal(&s, "77", &ticket, -5000.0);
    s.place(OrderRequest { client_order_id: "6".into(), ..big.clone() }).await.unwrap();

    // These are no limits, but would fail or go wrong at the broker.
    let wrong = |id: &str, volume, sl| OrderRequest { client_order_id: id.into(), volume, sl, ..big.clone() };
    assert_eq!(s.refused(wrong("7", 0.015, None)).await, ErrorCode::InvalidArgument);
    assert_eq!(s.refused(wrong("8", 51.0, None)).await, ErrorCode::InvalidArgument);
    assert_eq!(s.refused(wrong("9", 1.0, Some(1.2))).await, ErrorCode::InvalidArgument);
    s.sim.state().unconfirmed = true;
    assert_eq!(s.refused(wrong("10", 1.0, None)).await, ErrorCode::Unconfirmed);
    s.sim.state().unconfirmed = false;
    assert_eq!(s.guard.close(ACCOUNT, &ai(), FOREIGN, None).await.unwrap_err().code, ErrorCode::NotOwned);
    s.guard.stop().unwrap();
    assert_eq!(s.refused(wrong("11", 1.0, None)).await, ErrorCode::TradingDisabled);
}

#[tokio::test]
async fn each_limit_works_alone() {
    let only = |change: fn(&mut Policy)| {
        let s = unlimited();
        let mut p = Policy { enabled: true, ..Policy::default() };
        change(&mut p);
        s.guard.set_policy(ACCOUNT, p).unwrap();
        s
    };
    let bare = |id: &str| OrderRequest { sl: None, ..buy(id) };
    type Case = (fn(&mut Policy), OrderRequest);
    let cases: [Case; 6] = [
        (|p| p.symbols = Some(vec!["XAUUSD".into()]), bare("1")),
        (|p| p.require_stop_loss = true, bare("1")),
        (|p| p.max_volume = Some(0.02), OrderRequest { volume: 0.03, ..bare("1") }),
        // Without a stop loss a loss cannot be limited.
        (|p| p.max_risk_per_order = Some(1000.0), bare("1")),
        (|p| p.max_daily_loss = Some(1000.0), bare("1")),
        (|p| p.max_margin_per_order = Some(1.0), bare("1")),
    ];
    for (change, order) in cases {
        assert_eq!(only(change).refused(order).await, ErrorCode::LimitExceeded);
    }
    let s = only(|p| p.max_open = Some(1));
    s.place(bare("1")).await.unwrap();
    assert_eq!(s.refused(bare("2")).await, ErrorCode::LimitExceeded);
}

#[tokio::test]
async fn a_lost_log_only_locks_a_limit_of_the_daily_loss() {
    let s = setup();
    std::fs::remove_file(&s.path).unwrap();
    let s = s.restart();
    s.guard.set_policy(ACCOUNT, Policy { enabled: true, ..Policy::default() }).unwrap();
    s.place(buy("2")).await.unwrap();
    // Today's loss stays unknown, also after another start.
    let s = s.restart();
    assert!(s.guard.status(ACCOUNT).history_lost);
    assert_eq!(s.guard.set_policy(ACCOUNT, policy()).unwrap_err().code, ErrorCode::TradingDisabled);
}
