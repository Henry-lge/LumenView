//! Orders against the simulator, with everything that goes wrong in reality.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

use async_trait::async_trait;
use lumenview_api::{
    Actor, ApiError, Change, Core, ErrorCode, Event, Modify, OrderKind, OrderRequest, OrderResult, OrderStatus, Side,
};
use lumenview_core::{AccountKind, App, Batch, Blocked, Error, Gate, Options, Portfolio, Simulator, Stream, Unknown};
use mt5_sim::wire::TradeRequest;
use mt5_sim::{Changes, Config, PendingNews, Server, Trading, action, kind, units};
use tempfile::TempDir;

const SERVER: &str = "Simulation-Demo";
const USER: Actor = Actor::User;

struct Setup {
    app: App,
    sim: Server,
    dir: TempDir,
    a: String,
}

fn config(trading: Trading) -> Config {
    Config { tick_every: Duration::from_millis(50), trading, ..Config::demo(1000, "simulation") }
}

/// The tasks of an app before this one take a moment to end.
async fn open(options: Options) -> App {
    for _ in 0..100 {
        match App::new(options.clone()) {
            Err(Error::Running) => tokio::time::sleep(Duration::from_millis(50)).await,
            app => return app.unwrap(),
        }
    }
    panic!("the folder stays locked");
}

async fn start(sim: &Server, dir: &Path) -> (App, String) {
    start_with(sim, dir, Options::default()).await
}

async fn start_with(sim: &Server, dir: &Path, options: Options) -> (App, String) {
    let simulator = Some(Simulator { server: SERVER.into(), address: sim.addr() });
    let options = Options { config_dir: Some(dir.into()), simulator, ..options };
    let app = open(options).await;
    let login = || app.login(SERVER, 1000, String::from("simulation").into());
    if let Err(lumenview_core::Error::Certificate(c)) = login().await {
        app.trust(SERVER, &c.sha256).unwrap();
        login().await.unwrap();
    }
    let a = app.accounts().await.unwrap()[0].account_id.clone();
    (app, a)
}

async fn with(config: Config) -> Setup {
    let sim = Server::start(config).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (app, a) = start(&sim, dir.path()).await;
    Setup { app, sim, dir, a }
}

/// Ends the program and starts it again.
async fn restart(s: Setup) -> Setup {
    let Setup { app, sim, dir, .. } = s;
    app.logout();
    drop(app);
    let (app, a) = start(&sim, dir.path()).await;
    Setup { app, sim, dir, a }
}

async fn setup(trading: Trading) -> Setup {
    with(config(trading)).await
}

fn buy(id: &str, volume: f64) -> OrderRequest {
    OrderRequest {
        client_order_id: id.into(),
        symbol: "EURUSD".into(),
        side: Side::Buy,
        kind: OrderKind::Market,
        volume,
        price: None,
        stop_limit_price: None,
        sl: None,
        tp: None,
        max_deviation_points: None,
        comment: None,
    }
}

impl Setup {
    async fn place(&self, order: OrderRequest) -> OrderResult {
        self.app.place_order(&self.a, &USER, order).await.unwrap()
    }

    async fn refused(&self, order: OrderRequest) -> ErrorCode {
        self.app.place_order(&self.a, &USER, order).await.unwrap_err().code
    }
}

async fn wait<T>(stream: &Stream, what: &str, mut get: impl FnMut(Batch) -> Option<T>) -> T {
    let found = async {
        loop {
            if let Some(found) = get(stream.next().await) {
                return found;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(25), found).await.unwrap_or_else(|_| panic!("no {what}"))
}

async fn portfolio(stream: &Stream, what: &str, ok: impl Fn(&Portfolio) -> bool) -> Portfolio {
    wait(stream, what, |b| b.portfolio.filter(&ok)).await
}

async fn result(stream: &Stream, id: &str, status: OrderStatus) -> OrderResult {
    let fits = |r: &OrderResult| r.client_order_id.as_deref() == Some(id) && r.status == status;
    wait(stream, "result", |b| b.results.into_iter().find(fits)).await
}

#[tokio::test]
async fn open_change_and_close() {
    let s = setup(Trading::default()).await;
    let stream = s.app.open_stream();
    let foreign = s.sim.foreign_position("EURUSD", true, 0.02).to_string();
    let mut events = s.app.events(&s.a).unwrap();
    let opened = s.place(buy("1", 0.03)).await;
    assert_eq!(
        (opened.status, opened.volume, opened.client_order_id.as_deref()),
        (OrderStatus::Filled, Some(0.03), Some("1"))
    );
    let ticket = opened.ticket.unwrap();
    let mut told = false;
    while let Ok(Ok(e)) = tokio::time::timeout(Duration::from_secs(1), events.recv()).await {
        told |= matches!(e, Event::Order(r) if r.ticket.as_deref() == Some(&ticket));
    }
    assert!(told);

    // Profits are in the currency of the account, so a rate is needed.
    let p = portfolio(&stream, "positions", |p| {
        p.positions.len() == 2 && p.positions.iter().all(|p| p.unit_value.is_some())
    })
    .await;
    assert_eq!((p.blocked, p.currency.as_str()), (None, "EUR"));
    let own = p.positions.iter().find(|p| p.position.ticket == ticket).unwrap();
    let rate = own.unit_value.unwrap() / 3000.0;
    assert!((0.5..1.5).contains(&rate), "{rate}");

    let change = |sl, tp| Modify { price: None, sl, tp, only_tighter: false };
    let sl = own.position.open_price - 0.01;
    let done = s.app.modify(&s.a, &USER, &ticket, change(Change::Set(sl), Change::Keep)).await.unwrap();
    assert_eq!(done.status, OrderStatus::Placed);
    let tp = own.position.open_price + 0.01;
    s.app.modify(&s.a, &USER, &ticket, change(Change::Keep, Change::Set(tp))).await.unwrap();
    let get = async |ticket: &str| s.app.positions(&s.a).await.unwrap().into_iter().find(|p| p.ticket == ticket);
    let now = get(&ticket).await.unwrap();
    assert!((now.sl.unwrap() - sl).abs() < 1e-5 && (now.tp.unwrap() - tp).abs() < 1e-5);

    let part = s.app.close(&s.a, &USER, &ticket, Some(0.0199)).await.unwrap();
    assert_eq!((part.status, part.volume), (OrderStatus::Filled, Some(0.01)));
    assert_eq!(get(&ticket).await.unwrap().volume, 0.02);
    for bad in [0.0, 0.009, 0.03, f64::NAN] {
        let e = s.app.close(&s.a, &USER, &ticket, Some(bad)).await.unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidArgument);
    }
    s.app.close(&s.a, &USER, &ticket, None).await.unwrap();
    assert!(get(&ticket).await.is_none());
    assert_eq!(s.app.close(&s.a, &USER, &ticket, None).await.unwrap_err().code, ErrorCode::NotFound);

    // The position of the other program was never touched.
    let other = get(&foreign).await.unwrap();
    assert_eq!((other.volume, other.sl, other.tp), (0.02, None, None));
}

#[tokio::test]
async fn pending_orders() {
    let s = setup(Trading::default()).await;
    let limit = OrderRequest { kind: OrderKind::Limit, price: Some(0.5), sl: Some(0.4), ..buy("1", 0.01) };
    let placed = s.place(limit).await;
    // Done, says the server, but nothing was executed.
    assert_eq!((placed.status, placed.retcode, placed.price), (OrderStatus::Placed, Some(10_009), None));
    let ticket = placed.ticket.unwrap();
    let change = Modify { price: Some(0.6), sl: Change::Clear, tp: Change::Set(0.7), only_tighter: false };
    assert_eq!(s.app.modify(&s.a, &USER, &ticket, change).await.unwrap().status, OrderStatus::Placed);
    let o = s.app.pending_orders(&s.a).await.unwrap().remove(0);
    assert_eq!((o.price, o.sl, o.tp), (0.6, None, Some(0.7)));
    assert_eq!(s.app.close(&s.a, &USER, &ticket, None).await.unwrap_err().code, ErrorCode::NotFound);
    s.app.cancel(&s.a, &USER, &ticket).await.unwrap();
    assert!(s.app.pending_orders(&s.a).await.unwrap().is_empty());
    let stop_limit =
        OrderRequest { price: Some(2.0), stop_limit_price: Some(1.9), kind: OrderKind::StopLimit, ..buy("2", 0.01) };
    assert_eq!(s.place(stop_limit).await.status, OrderStatus::Placed);
    let o = s.app.pending_orders(&s.a).await.unwrap().remove(0);
    assert_eq!((o.kind, o.price, o.stop_limit_price), (OrderKind::StopLimit, 2.0, Some(1.9)));
}

#[tokio::test]
async fn the_same_id_is_sent_once() {
    let s = setup(Trading::default()).await;
    let (one, two) = tokio::join!(s.place(buy("1", 0.01)), s.place(buy("1", 0.01)));
    // The one that lost the race may not know the result yet.
    assert!(one.status == OrderStatus::Filled || two.status == OrderStatus::Filled);
    let again = s.place(buy("1", 0.01)).await;
    assert_eq!(again.status, OrderStatus::Filled);
    assert_eq!(s.refused(buy("1", 0.02)).await, ErrorCode::InvalidArgument);
    let s = restart(s).await;
    assert_eq!(s.place(buy("1", 0.01)).await, again);
    assert_eq!(s.sim.trades().len(), 1);
}

#[tokio::test]
async fn bad_orders_never_leave() {
    let s = setup(Trading::default()).await;
    for volume in [0.0, 0.009, -1.0, 1e9, f64::NAN] {
        assert_eq!(s.refused(buy("1", volume)).await, ErrorCode::InvalidArgument);
    }
    for order in [
        OrderRequest { price: Some(1.0), ..buy("1", 0.01) },
        OrderRequest { kind: OrderKind::Limit, ..buy("1", 0.01) },
        OrderRequest { kind: OrderKind::Limit, price: Some(0.0), ..buy("1", 0.01) },
        OrderRequest { sl: Some(100.0), ..buy("1", 0.01) },
        OrderRequest { client_order_id: String::new(), ..buy("1", 0.01) },
    ] {
        assert_eq!(s.refused(order).await, ErrorCode::InvalidArgument);
    }
    assert_eq!(s.refused(OrderRequest { symbol: "nope".into(), ..buy("1", 0.01) }).await, ErrorCode::UnknownSymbol);
    assert!(s.sim.trades().is_empty());
    // The id is still free.
    assert_eq!(s.place(buy("1", 0.01)).await.status, OrderStatus::Filled);
}

#[tokio::test]
async fn only_accounts_that_may_trade_with_hedging() {
    let cases = [(0x1e3 | 8, 2, Blocked::ReadOnly), (0x1e3, 0, Blocked::NotHedging), (0x1e3, 7, Blocked::NotHedging)];
    for (account_flags, margin_mode, why) in cases {
        for account_kind in [0, 1] {
            let s = with(Config { account_kind, account_flags, margin_mode, ..config(Trading::default()) }).await;
            let ticket = s.sim.foreign_position("EURUSD", false, 0.01).to_string();
            let stream = s.app.open_stream();
            portfolio(&stream, "reason", |p| p.blocked == Some(why)).await;
            assert_eq!(s.refused(buy("1", 0.01)).await, ErrorCode::TradingDisabled);
            let e = s.app.close(&s.a, &USER, &ticket, None).await.unwrap_err();
            assert_eq!(e.code, ErrorCode::TradingDisabled);
            assert!(s.sim.trades().is_empty());
        }
    }
}

/// Real money, a contest and something that nobody knows work like a demo
/// account, but never pass for one.
#[tokio::test]
async fn every_kind_of_account_trades() {
    for (account_kind, kind, is_demo) in [
        (0, AccountKind::Real, Some(false)),
        (1, AccountKind::Demo, Some(true)),
        (2, AccountKind::Unknown, None),
        (9, AccountKind::Unknown, None),
    ] {
        let s = with(Config { account_kind, ..config(Trading::default()) }).await;
        let stream = s.app.open_stream();
        portfolio(&stream, "kind", |p| p.kind == kind && p.blocked.is_none()).await;
        assert_eq!(s.app.account(&s.a).await.unwrap().is_demo, is_demo);

        let market = s.place(buy("market", 0.03)).await;
        assert_eq!(market.status, OrderStatus::Filled);
        let ticket = market.ticket.unwrap();
        let price = s.app.quote(&s.a, "EURUSD").await.unwrap().bid;
        let near = |by: f64| ((price + by) * 1e4).round() / 1e4;
        let pending = OrderRequest { kind: OrderKind::Limit, price: Some(near(-0.05)), ..buy("limit", 0.01) };
        let pending = s.place(pending).await;
        assert_eq!(pending.status, OrderStatus::Placed);

        let change = Modify { sl: Change::Set(near(-0.03)), tp: Change::Set(near(0.03)), ..Modify::default() };
        assert_eq!(s.app.modify(&s.a, &USER, &ticket, change).await.unwrap().status, OrderStatus::Placed);
        let changed = s.app.positions(&s.a).await.unwrap();
        assert_eq!((changed[0].sl, changed[0].tp), (Some(near(-0.03)), Some(near(0.03))));

        s.app.close(&s.a, &USER, &ticket, Some(0.01)).await.unwrap();
        assert!((s.app.positions(&s.a).await.unwrap()[0].volume - 0.02).abs() < 1e-9);
        s.app.close(&s.a, &USER, &ticket, None).await.unwrap();
        s.app.cancel(&s.a, &USER, &pending.ticket.unwrap()).await.unwrap();
        assert!(s.app.positions(&s.a).await.unwrap().is_empty());
        assert!(s.app.pending_orders(&s.a).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn the_kind_follows_the_account() {
    let s = setup(Trading::default()).await;
    let stream = s.app.open_stream();
    portfolio(&stream, "demo", |p| p.kind == AccountKind::Demo).await;
    s.sim.set_account_kind(0);
    s.app.logout();
    s.app.login(SERVER, 1000, String::from("simulation").into()).await.unwrap();
    let first = portfolio(&s.app.open_stream(), "first", |_| true).await;
    assert_eq!(first.kind, AccountKind::Real, "nothing is left of the demo account");
    portfolio(&stream, "real", |p| p.kind == AccountKind::Real).await;
}

#[tokio::test]
async fn partial_execution_and_refusal() {
    let s = setup(Trading { fill_only: Some(0.01), ..Trading::default() }).await;
    let r = s.place(buy("1", 0.03)).await;
    assert_eq!((r.status, r.volume), (OrderStatus::Partial, Some(0.01)));
    s.sim.set_trading(Trading { refuse: Some(10_019), ..Trading::default() });
    let r = s.place(buy("2", 0.01)).await;
    assert_eq!((r.status, r.retcode, r.ticket), (OrderStatus::Rejected, Some(10_019), None));
    assert_eq!(s.app.positions(&s.a).await.unwrap().len(), 1);
    assert_eq!(s.sim.trades().len(), 2);
}

#[tokio::test]
async fn an_executed_order_is_found_after_the_connection_broke() {
    let s = setup(Trading { drop_on_trade: true, fill_only: Some(0.02), ..Trading::default() }).await;
    // Alike, but not ours.
    s.sim.foreign_position("EURUSD", false, 0.03);
    let stream = s.app.open_stream();
    assert_eq!(s.place(buy("1", 0.03)).await.status, OrderStatus::Unknown);
    let found = result(&stream, "1", OrderStatus::Partial).await;
    assert_eq!(found.volume, Some(0.02));
    let positions = s.app.positions(&s.a).await.unwrap();
    assert!(positions.iter().any(|p| Some(&p.ticket) == found.ticket.as_ref() && p.volume == 0.02));
    // Asking again gives the answer, and sends nothing.
    assert_eq!(s.place(buy("1", 0.03)).await, found);
    assert_eq!(s.sim.trades().len(), 1);
}

#[tokio::test]
async fn a_lost_order_stays_unclear_until_the_user_looked() {
    let s = setup(Trading { lose_orders: true, ..Trading::default() }).await;
    s.sim.foreign_position("EURUSD", false, 0.01);
    let stream = s.app.open_stream();
    assert_eq!(s.place(buy("1", 0.01)).await.status, OrderStatus::Unknown);
    portfolio(&stream, "unclear order", |p| p.unclear.len() == 1).await;
    // Also after a restart.
    drop(stream);
    s.sim.set_trading(Trading::default());
    let s = restart(s).await;
    let stream = s.app.open_stream();
    portfolio(&stream, "unclear order", |p| p.unclear.len() == 1).await;
    assert_eq!(s.place(buy("1", 0.01)).await.status, OrderStatus::Unknown);
    tokio::time::sleep(Duration::from_secs(3)).await;
    s.app.dismiss(&s.a, "1").unwrap();
    portfolio(&stream, "end", |p| p.unclear.is_empty()).await;
    assert!(s.app.dismiss(&s.a, "1").is_err());
    assert_eq!(s.place(buy("1", 0.01)).await.status, OrderStatus::Unknown);
    assert_eq!(s.sim.trades().len(), 1);
}

/// Rounding down is no partial execution.
#[tokio::test]
async fn a_rounded_order_is_found_as_complete() {
    let s = setup(Trading { drop_on_trade: true, ..Trading::default() }).await;
    let stream = s.app.open_stream();
    assert_eq!(s.place(buy("1", 0.029)).await.status, OrderStatus::Unknown);
    assert_eq!(result(&stream, "1", OrderStatus::Filled).await.volume, Some(0.02));
}

#[tokio::test]
async fn an_order_is_found_after_a_restart() {
    let s = setup(Trading { drop_on_trade: true, ..Trading::default() }).await;
    assert_eq!(s.place(buy("1", 0.01)).await.status, OrderStatus::Unknown);
    let s = restart(s).await;
    let stream = s.app.open_stream();
    assert!(result(&stream, "1", OrderStatus::Filled).await.ticket.is_some());
}

#[tokio::test]
async fn an_unclear_close_blocks_the_ticket_until_it_is_settled() {
    let s = setup(Trading::default()).await;
    let ticket = s.place(buy("1", 0.02)).await.ticket.unwrap();
    let stream = s.app.open_stream();
    s.sim.set_trading(Trading { drop_on_trade: true, ..Trading::default() });
    let unclear = s.app.close(&s.a, &USER, &ticket, Some(0.01)).await.unwrap();
    assert_eq!((unclear.status, unclear.ticket.as_ref()), (OrderStatus::Unknown, Some(&ticket)));
    s.sim.set_trading(Trading::default());
    let again = s.app.close(&s.a, &USER, &ticket, Some(0.01)).await.unwrap_err();
    assert_eq!(again.code, ErrorCode::NotSent);
    let fits = |r: &OrderResult| r.ticket.as_ref() == Some(&ticket) && r.status == OrderStatus::Filled;
    let done = wait(&stream, "result", |b| b.results.into_iter().find(fits)).await;
    assert_eq!(done.volume, Some(0.01));
    s.app.close(&s.a, &USER, &ticket, None).await.unwrap();
    assert!(s.app.positions(&s.a).await.unwrap().is_empty());
    assert_eq!(s.sim.trades().len(), 3);
}

/// Events of other programs, and brokers that answer tersely.
#[tokio::test]
async fn unusual_answers() {
    let s = setup(Trading { foreign_event: true, ..Trading::default() }).await;
    let r = s.place(buy("1", 0.01)).await;
    assert_eq!((r.status, r.volume), (OrderStatus::Filled, Some(0.01)));
    s.sim.set_trading(Trading { short_answers: true, ..Trading::default() });
    let r = s.place(buy("2", 0.01)).await;
    assert_eq!((r.status, r.volume, r.ticket.is_some()), (OrderStatus::Filled, Some(0.01), true));
}

/// Another symbol with the same comment would not be a proof either, so
/// without our tag the order stays unclear.
#[tokio::test]
async fn replaced_comments_are_not_guessed() {
    let s = setup(Trading { drop_on_trade: true, own_comments: true, ..Trading::default() }).await;
    assert_eq!(s.place(buy("1", 0.01)).await.status, OrderStatus::Unknown);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(s.place(buy("1", 0.01)).await.status, OrderStatus::Unknown);
    assert_eq!(s.sim.trades().len(), 1);
}

/// A server that hides the stops, and one that claims there are none.
#[tokio::test]
async fn unknown_stops_are_never_sent_as_none() {
    for shown in [f64::NAN, 0.0] {
        let hidden = Trading { stops_shown_as: Some(shown), ..Trading::default() };
        let s = setup(Trading::default()).await;
        let bid = s.place(buy("0", 0.01)).await.price.unwrap();
        let sl = ((bid - 0.02) * 1e4).round() / 1e4;
        s.sim.set_trading(hidden.clone());
        let stream = s.app.open_stream();

        // The app placed both itself, so a hidden value is known.
        let own = s.place(OrderRequest { sl: Some(sl), ..buy("1", 0.01) }).await.ticket.unwrap();
        let price = Some(sl);
        let limit = OrderRequest { kind: OrderKind::Limit, price, sl: Some(sl - 0.01), ..buy("2", 0.01) };
        let waiting = s.place(limit).await.ticket.unwrap();
        let move_tp = Modify { price: None, sl: Change::Keep, tp: Change::Set(sl + 0.05), only_tighter: false };
        let moved = s.app.modify(&s.a, &USER, &own, move_tp.clone()).await;
        let price = Modify { price: Some(sl - 0.001), sl: Change::Keep, tp: Change::Keep, only_tighter: false };
        let shifted = s.app.modify(&s.a, &USER, &waiting, price.clone()).await;
        if shown == 0.0 {
            // The server contradicts what it confirmed.
            assert_eq!(moved.unwrap_err().code, ErrorCode::InvalidArgument);
            assert_eq!(shifted.unwrap_err().code, ErrorCode::InvalidArgument);
            let both = |b: &Portfolio| b.positions.len() == 2 && b.orders.len() == 1;
            let p = portfolio(&stream, "unknown stops", both).await;
            let held = p.positions.iter().find(|p| p.position.ticket == own).unwrap();
            assert_eq!(held.unknown, Unknown { sl: true, tp: false });
            assert_eq!(p.orders[0].unknown, Unknown { sl: true, tp: false });
            // Said explicitly it goes out.
            let set = Modify { sl: Change::Set(sl), ..move_tp };
            s.app.modify(&s.a, &USER, &own, set).await.unwrap();
        } else {
            moved.unwrap();
            shifted.unwrap();
        }
        // The server still has the stop loss of both. Only a new login tells.
        s.sim.set_trading(Trading::default());
        s.sim.drop_connections();
        tokio::time::sleep(Duration::from_millis(200)).await;
        while s.app.positions(&s.a).await.is_err() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let p = s.app.positions(&s.a).await.unwrap().into_iter().find(|p| p.ticket == own).unwrap();
        assert!((p.sl.unwrap() - sl).abs() < 1e-9 && p.tp.is_some());
        let o = &s.app.pending_orders(&s.a).await.unwrap()[0];
        assert!((o.sl.unwrap() - (sl - 0.01)).abs() < 1e-9);

        // After a restart nothing confirmed is left.
        drop(stream);
        s.sim.set_trading(Trading { stops_shown_as: Some(f64::NAN), ..Trading::default() });
        let Setup { app, sim, a, dir: _dir } = restart(s).await;
        for (ticket, change) in [(&own, Modify { sl: Change::Keep, ..Modify::default() }), (&waiting, price)] {
            assert_eq!(app.modify(&a, &USER, ticket, change).await.unwrap_err().code, ErrorCode::InvalidArgument);
        }
        let clear = Modify { price: None, sl: Change::Clear, tp: Change::Clear, only_tighter: false };
        app.modify(&a, &USER, &own, clear).await.unwrap();
        sim.set_trading(Trading::default());
        sim.drop_connections();
        tokio::time::sleep(Duration::from_millis(200)).await;
        while app.positions(&a).await.is_err() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let p = app.positions(&a).await.unwrap().into_iter().find(|p| p.ticket == own).unwrap();
        assert_eq!((p.sl, p.tp), (None, None));
    }
}

/// The confirmed value may be the old one or the new one.
#[tokio::test]
async fn an_unclear_change_makes_the_stops_unknown() {
    let s = setup(Trading::default()).await;
    let price = s.place(buy("0", 0.01)).await.price.unwrap();
    let ticket = s.place(OrderRequest { sl: Some(price - 0.02), ..buy("1", 0.01) }).await.ticket.unwrap();
    let hidden = Trading { stops_shown_as: Some(f64::NAN), ..Trading::default() };
    s.sim.set_trading(Trading { drop_on_trade: true, ..hidden.clone() });
    let set = |sl| Modify { price: None, sl, tp: Change::Keep, only_tighter: false };
    let r = s.app.modify(&s.a, &USER, &ticket, set(Change::Set(price - 0.01))).await.unwrap();
    assert_eq!(r.status, OrderStatus::Unknown);
    s.sim.set_trading(hidden);
    let stream = s.app.open_stream();
    let p = portfolio(&stream, "unknown stop", |p| p.positions.iter().any(|p| p.unknown.sl)).await;
    assert!(p.positions.iter().all(|p| p.position.sl.is_none()));
}

#[tokio::test]
async fn a_second_program_does_not_start() {
    let dir = tempfile::tempdir().unwrap();
    let options = Options { config_dir: Some(dir.path().into()), ..Options::default() };
    let first = App::new(options.clone()).unwrap();
    assert!(matches!(App::new(options.clone()), Err(Error::Running)));
    drop(first);
    App::new(options).unwrap();
}

/// Some codes do not tell whether the order was executed.
#[tokio::test]
async fn an_ambiguous_answer_is_looked_up() {
    for (code, short_answers) in [(10_012, false), (10_011, true), (10_031, false), (10_099, true)] {
        let s = setup(Trading { answer: Some(code), short_answers, ..Trading::default() }).await;
        let stream = s.app.open_stream();
        assert_eq!(s.place(buy("1", 0.02)).await.status, OrderStatus::Unknown);
        let found = result(&stream, "1", OrderStatus::Filled).await;
        assert_eq!(s.place(buy("1", 0.02)).await, found);
        let ticket = found.ticket.unwrap();
        let closed = s.app.close(&s.a, &USER, &ticket, None).await.unwrap();
        assert_eq!(closed.status, OrderStatus::Unknown);
        let fits = |r: &OrderResult| r.client_order_id.is_none() && r.status == OrderStatus::Filled;
        assert_eq!(wait(&stream, "result", |b| b.results.into_iter().find(fits)).await.volume, Some(0.02));
        assert_eq!(s.sim.trades().len(), 2);
    }
}

#[tokio::test]
async fn an_order_that_was_executed_is_not_called_deleted() {
    for fill_on_cancel in [true, false] {
        let s = setup(Trading::default()).await;
        let limit = OrderRequest { kind: OrderKind::Limit, price: Some(0.5), ..buy("1", 0.02) };
        let ticket = s.place(limit).await.ticket.unwrap();
        let stream = s.app.open_stream();
        s.sim.set_trading(Trading { drop_on_trade: true, fill_on_cancel, ..Trading::default() });
        assert_eq!(s.app.cancel(&s.a, &USER, &ticket).await.unwrap().status, OrderStatus::Unknown);
        let settled = |r: &OrderResult| r.ticket.as_ref() == Some(&ticket) && r.status != OrderStatus::Unknown;
        let done = wait(&stream, "result", |b| b.results.into_iter().find(settled)).await;
        if fill_on_cancel {
            assert_eq!((done.status, done.volume, done.price), (OrderStatus::Filled, Some(0.02), Some(0.5)));
        } else {
            assert_eq!((done.status, done.volume), (OrderStatus::Placed, None));
        }
        assert_eq!(s.app.positions(&s.a).await.unwrap().len(), usize::from(fill_on_cancel));
    }
}

/// The real server lists positions as of the login. That was the bug.
#[tokio::test]
async fn a_new_position_shows_up_without_a_new_login() {
    let s = setup(Trading::default()).await;
    let stream = s.app.open_stream();
    portfolio(&stream, "empty list", |p| p.positions.is_empty()).await;
    let ticket = s.place(OrderRequest { sl: Some(1.0), ..buy("1", 0.02) }).await.ticket.unwrap();
    // First as what the server said, then as what it lists.
    let p = portfolio(&stream, "new position", |p| !p.checking.is_empty() || !p.positions.is_empty()).await;
    assert!(p.positions.is_empty() && p.checking[0].ticket == ticket && !p.checking[0].missing);
    assert_eq!((p.checking[0].filled, p.checking[0].request.sl), (0.02, Some(1.0)));
    let p = portfolio(&stream, "position", |p| !p.positions.is_empty()).await;
    assert_eq!((p.positions[0].position.ticket.as_str(), p.positions[0].position.sl), (ticket.as_str(), Some(1.0)));
    assert!(p.checking.is_empty() && p.problem.is_none());
    let listed = s.app.positions(&s.a).await.unwrap();
    assert_eq!((listed.len(), listed[0].ticket.as_str()), (1, ticket.as_str()));
    s.app.close(&s.a, &USER, &ticket, None).await.unwrap();
    portfolio(&stream, "empty list", |p| p.positions.is_empty() && p.checking.is_empty()).await;
    assert_eq!(s.sim.logins(), 1);
}

/// Every change sends both stops, so an old one would undo what was done on
/// the phone.
#[tokio::test]
async fn keep_means_what_another_program_has_set() {
    let s = setup(Trading::default()).await;
    let ticket = s.place(OrderRequest { sl: Some(0.9), ..buy("1", 0.02) }).await.ticket.unwrap();
    let sent = |at: usize| f64::from_le_bytes(s.sim.trades().last().unwrap()[at..at + 8].try_into().unwrap());
    let set_tp = |tp| Modify { price: None, sl: Change::Keep, tp: Change::Set(tp), only_tighter: false };
    let stream = s.app.open_stream();
    portfolio(&stream, "position", |p| p.positions.len() == 1).await;
    for (sl, tp) in [(0.95, 1.5), (0.0, 1.6)] {
        s.sim.foreign_order(&mt5_sim::stops("EURUSD", ticket.parse().unwrap(), sl, 0.0));
        let seen = |p: &Portfolio| p.positions[0].position.sl == Some(sl).filter(|v| *v > 0.0);
        portfolio(&stream, "foreign change", seen).await;
        s.app.modify(&s.a, &USER, &ticket, set_tp(tp)).await.unwrap();
        assert_eq!((sent(128), sent(136)), (sl, tp));
    }
    assert_eq!(s.sim.logins(), 1);
}

#[tokio::test]
async fn nothing_is_sent_or_claimed_while_the_positions_are_uncertain() {
    let s = setup(Trading::default()).await;
    let ticket = s.place(buy("1", 0.02)).await.ticket.unwrap();
    let limit = OrderRequest { kind: OrderKind::Limit, price: Some(0.5), ..buy("2", 0.01) };
    let waiting = s.place(limit).await.ticket.unwrap();
    let stream = s.app.open_stream();
    let known = |p: &Portfolio| p.positions.iter().any(|p| p.unit_value.is_some()) && p.orders.len() == 1;
    portfolio(&stream, "both", known).await;
    assert!(s.app.accounts().await.unwrap()[0].equity.is_some());

    s.sim.set_trading(Trading { list_garbled: true, ..Trading::default() });
    assert_eq!(s.app.positions(&s.a).await.unwrap_err().code, ErrorCode::Unconfirmed);
    assert_eq!(s.app.pending_orders(&s.a).await.unwrap_err().code, ErrorCode::Unconfirmed);
    let account = &s.app.accounts().await.unwrap()[0];
    assert_eq!((account.equity, account.free_margin, account.margin), (None, None, None));
    let sent = s.sim.trades().len();
    let change = Modify { price: None, sl: Change::Keep, tp: Change::Set(1.5), only_tighter: false };
    for ticket in [&ticket, &waiting] {
        let refused = [
            s.app.modify(&s.a, &USER, ticket, change.clone()).await,
            s.app.cancel(&s.a, &USER, ticket).await,
            s.app.close(&s.a, &USER, ticket, None).await,
        ];
        assert!(refused.iter().all(|r| r.as_ref().unwrap_err().code == ErrorCode::Unconfirmed), "{refused:?}");
    }
    assert_eq!(s.sim.trades().len(), sent);
    let p = portfolio(&stream, "problem", |p| p.problem.is_some()).await;
    assert_eq!((p.problem, p.positions.len()), (Some(ErrorCode::Unconfirmed), 1));
    assert!(s.sim.logins() <= 3, "{}", s.sim.logins());
}

/// Nobody should open what cannot be changed or closed afterwards.
#[tokio::test]
async fn an_unreadable_list_is_not_an_empty_one() {
    let s = setup(Trading { list_garbled: true, ..Trading::default() }).await;
    let stream = s.app.open_stream();
    portfolio(&stream, "problem", |p| p.problem == Some(ErrorCode::Unconfirmed)).await;
    let limit = OrderRequest { kind: OrderKind::Limit, price: Some(0.5), ..buy("2", 0.01) };
    for order in [buy("1", 0.02), limit] {
        let refused = s.app.place_order(&s.a, &USER, order).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::Unconfirmed);
    }
    assert!(s.sim.trades().is_empty());
    // The id was not used up.
    s.sim.set_trading(Trading::default());
    s.app.reconnect().unwrap();
    portfolio(&stream, "end", |p| p.problem.is_none()).await;
    assert_eq!(s.place(buy("1", 0.02)).await.status, OrderStatus::Filled);
}

/// The server's message about an order comes a moment after its answer.
#[tokio::test]
async fn orders_can_follow_each_other_at_once() {
    for changes in [Changes::Sent, Changes::Missing] {
        let s = setup(Trading { changes, ..Trading::default() }).await;
        for id in ["1", "2", "3"] {
            assert_eq!(s.place(buy(id, 0.01)).await.status, OrderStatus::Filled);
        }
        assert_eq!(s.app.positions(&s.a).await.unwrap().len(), 3);
        assert!(s.sim.logins() <= 4, "{}", s.sim.logins());
    }
}

#[tokio::test]
async fn an_order_without_a_position_is_reported_as_missing() {
    let s = setup(Trading { phantom: true, ..Trading::default() }).await;
    let stream = s.app.open_stream();
    assert_eq!(s.place(buy("1", 0.02)).await.status, OrderStatus::Filled);
    let p = portfolio(&stream, "warning", |p| p.checking.iter().any(|c| c.missing)).await;
    assert!(p.positions.is_empty() && p.problem.is_none());
    assert!(s.app.positions(&s.a).await.unwrap().is_empty());
    s.app.dismiss(&s.a, "1").unwrap();
    portfolio(&stream, "end", |p| p.checking.is_empty()).await;
}

/// It may be closed on the phone before this program saw it.
#[tokio::test]
async fn a_position_that_is_closed_at_once_is_not_missing() {
    let s = setup(Trading { changes: Changes::Missing, ..Trading::default() }).await;
    let ticket: u64 = s.place(buy("1", 0.02)).await.ticket.unwrap().parse().unwrap();
    let close = TradeRequest {
        action: action::MARKET,
        volume: units(0.02),
        symbol: "EURUSD".into(),
        kind: 1,
        filling: 1,
        price: 1.0,
        position: ticket,
        ..Default::default()
    };
    s.sim.foreign_order(&close);
    let stream = s.app.open_stream();
    let p = portfolio(&stream, "end", |p| p.problem.is_none() && p.checking.is_empty()).await;
    assert!(p.positions.is_empty());
}

/// "Gone" and "not executed" need a certain list.
#[tokio::test]
async fn an_unclear_cancel_is_not_settled_by_an_unreadable_list() {
    let s = setup(Trading::default()).await;
    let limit = OrderRequest { kind: OrderKind::Limit, price: Some(0.5), ..buy("1", 0.02) };
    let ticket = s.place(limit).await.ticket.unwrap();
    s.app.positions(&s.a).await.unwrap();
    let mut events = s.app.events(&s.a).unwrap();
    s.sim.set_trading(Trading { lose_orders: true, list_garbled: true, ..Trading::default() });
    // Its own look at the list comes before the order, so it is not sent.
    assert_eq!(s.app.cancel(&s.a, &USER, &ticket).await.unwrap_err().code, ErrorCode::Unconfirmed);
    assert_eq!(s.sim.trades().len(), 1);
    while let Ok(e) = events.try_recv() {
        assert!(!matches!(e, Event::Order(_)), "{e:?}");
    }
}

/// The answer to an order is lost. Until the user has looked, nobody opens
/// anything new, but what is open can still be changed and closed.
#[tokio::test]
async fn an_unclear_order_locks_new_ones() {
    let s = setup(Trading::default()).await;
    let first = s.place(buy("0", 0.01)).await.ticket.unwrap();
    let limit = |id: &str| OrderRequest { kind: OrderKind::Limit, price: Some(1.0), ..buy(id, 0.01) };
    let waiting = s.place(limit("limit")).await.ticket.unwrap();
    let stream = s.app.open_stream();
    s.sim.set_trading(Trading { lose_orders: true, ..Trading::default() });
    // Two at once: the second one waits for the answer to the first.
    let (one, two) =
        tokio::join!(s.app.place_order(&s.a, &USER, buy("1", 0.01)), s.app.place_order(&s.a, &USER, buy("2", 0.01)));
    assert_eq!(one.unwrap().status, OrderStatus::Unknown);
    assert_eq!(two.unwrap_err().code, ErrorCode::UnclearOrder);
    s.sim.set_trading(Trading::default());
    portfolio(&stream, "the unclear order", |p| p.problem.is_none() && p.unclear.len() == 1).await;
    let sent = s.sim.trades().len();
    let ai = Actor::Ai { client: "test".into() };
    for order in [buy("3", 0.01), limit("4")] {
        assert_eq!(s.refused(order.clone()).await, ErrorCode::UnclearOrder);
        assert_eq!(s.app.place_order(&s.a, &ai, order).await.unwrap_err().code, ErrorCode::UnclearOrder);
    }
    // The same one again only tells what is known.
    assert_eq!(s.place(buy("1", 0.01)).await.status, OrderStatus::Unknown);
    assert_eq!(s.sim.trades().len(), sent);

    let sl = Modify { price: None, sl: Change::Set(1.0), tp: Change::Keep, only_tighter: false };
    assert_eq!(s.app.modify(&s.a, &USER, &first, sl).await.unwrap().status, OrderStatus::Placed);
    assert_eq!(s.app.cancel(&s.a, &USER, &waiting).await.unwrap().status, OrderStatus::Placed);
    assert_eq!(s.app.close(&s.a, &USER, &first, None).await.unwrap().status, OrderStatus::Filled);

    drop(stream);
    let s = restart(s).await;
    assert_eq!(s.refused(buy("3", 0.01)).await, ErrorCode::UnclearOrder);
    s.app.dismiss(&s.a, "1").unwrap();
    // What was refused was never written down, so its id is still free.
    assert_eq!(s.place(buy("3", 0.01)).await.status, OrderStatus::Filled);
}

/// An unclear order that the program finds by itself locks nothing any more.
#[tokio::test]
async fn an_order_that_is_found_ends_the_lock() {
    let s = setup(Trading { drop_on_trade: true, ..Trading::default() }).await;
    let stream = s.app.open_stream();
    assert_eq!(s.place(buy("1", 0.01)).await.status, OrderStatus::Unknown);
    assert_eq!(s.refused(buy("2", 0.01)).await, ErrorCode::UnclearOrder);
    s.sim.set_trading(Trading::default());
    result(&stream, "1", OrderStatus::Filled).await;
    portfolio(&stream, "nothing unclear", |p| p.problem.is_none() && p.unclear.is_empty()).await;
    assert_eq!(s.place(buy("2", 0.01)).await.status, OrderStatus::Filled);
}

/// The price has moved on when an order had to wait for long.
#[tokio::test]
async fn an_order_waits_only_a_moment_for_the_one_before() {
    let s = setup(Trading { late: Duration::from_secs(1), ..Trading::default() }).await;
    let limit = |id: &str| OrderRequest { kind: OrderKind::Limit, price: Some(1.0), ..buy(id, 0.01) };
    let ai = Actor::Ai { client: "test".into() };
    let after = |ms: u64, by: Actor, order: OrderRequest| {
        let (app, a) = (s.app.clone(), s.a.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            let start = std::time::Instant::now();
            (app.place_order(&a, &by, order).await, start.elapsed())
        })
    };
    let (one, two) = (after(0, USER, buy("1", 0.01)), after(300, USER, buy("2", 0.01)));
    assert_eq!(one.await.unwrap().0.unwrap().status, OrderStatus::Filled);
    assert_eq!(two.await.unwrap().0.unwrap().status, OrderStatus::Filled);
    assert_eq!(s.sim.trades().len(), 2);

    s.sim.set_trading(Trading { late: Duration::from_secs(6), ..Trading::default() });
    let first = after(0, USER, buy("3", 0.01));
    let others = [after(300, USER, buy("4", 0.01)), after(300, ai, buy("5", 0.01)), after(300, USER, limit("6"))];
    // The first one again is no other order.
    let again = after(300, USER, buy("3", 0.01));
    for other in others {
        let (refused, took) = other.await.unwrap();
        assert_eq!(refused.unwrap_err().code, ErrorCode::NotSent);
        assert!((2.9..4.0).contains(&took.as_secs_f64()), "{took:?}");
    }
    assert!(!first.is_finished());
    assert_eq!(first.await.unwrap().0.unwrap().status, OrderStatus::Filled);
    // It was on its way already, so nobody knew more.
    assert_eq!(again.await.unwrap().0.unwrap().status, OrderStatus::Unknown);
    s.sim.set_trading(Trading::default());
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(s.sim.trades().len(), 3, "what was refused never goes out");
    // It was not written down either, so its id is still free.
    assert_eq!(s.place(buy("4", 0.01)).await.status, OrderStatus::Filled);
}

/// A change that hangs holds up new orders for a moment only, but not what
/// ends a position.
#[tokio::test]
async fn an_order_waits_only_a_moment_for_a_change() {
    let s = setup(Trading::default()).await;
    let ticket = s.place(buy("1", 0.01)).await.ticket.unwrap();
    let limit = |id: &str| OrderRequest { kind: OrderKind::Limit, price: Some(1.0), ..buy(id, 0.01) };
    let hang = |seconds: u64, sl: f64| {
        s.sim.set_trading(Trading { late: Duration::from_secs(seconds), ..Trading::default() });
        let (app, a, ticket) = (s.app.clone(), s.a.clone(), ticket.clone());
        let sl = Modify { price: None, sl: Change::Set(sl), tp: Change::Keep, only_tighter: false };
        tokio::spawn(async move { app.modify(&a, &USER, &ticket, sl).await })
    };
    let changing = hang(1, 1.0);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let other = s.place(buy("2", 0.01)).await.ticket.unwrap();
    assert_eq!(changing.await.unwrap().unwrap().status, OrderStatus::Placed);

    for (id, order) in [("3", buy("3", 0.01)), ("4", limit("4"))] {
        let before = s.sim.trades().len();
        let mut closed = 0;
        let changing = hang(8, if id == "3" { 1.01 } else { 1.02 });
        tokio::time::sleep(Duration::from_millis(300)).await;
        let start = std::time::Instant::now();
        assert_eq!(s.refused(order.clone()).await, ErrorCode::NotSent, "{:?}", start.elapsed());
        assert!((2.9..4.0).contains(&start.elapsed().as_secs_f64()), "{:?}", start.elapsed());
        assert!(!changing.is_finished());
        if id == "4" {
            // Closing waits as long as it takes.
            s.sim.set_trading(Trading::default());
            assert_eq!(s.app.close(&s.a, &USER, &other, None).await.unwrap().status, OrderStatus::Filled);
            closed = 1;
        }
        assert_eq!(changing.await.unwrap().unwrap().status, OrderStatus::Placed);
        s.sim.set_trading(Trading::default());
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(s.sim.trades().len(), before + 1 + closed, "the order went out");
        assert_ne!(s.place(order).await.status, OrderStatus::Unknown, "its id is still free");
    }
}

/// The same order twice at once, while it still waits for another one.
#[tokio::test]
async fn the_same_order_twice_in_the_queue_is_refused_twice_or_sent_once() {
    let s = setup(Trading { late: Duration::from_secs(5), ..Trading::default() }).await;
    let place = |id: &str| s.app.place_order(&s.a, &USER, buy(id, 0.01));
    let (first, one, two) = tokio::join!(place("1"), place("2"), place("2"));
    let results = [first, one, two];
    let sent = results.iter().filter(|r| r.is_ok()).count();
    let refused = results.iter().filter(|r| matches!(r, Err(e) if e.code == ErrorCode::NotSent)).count();
    // Either id may come first.
    assert!((sent, refused) == (1, 2) || (sent, refused) == (2, 1), "{results:?}");
    assert_eq!(s.sim.trades().len(), 1);
}

/// While an order waits for its answer it is not unclear yet.
#[tokio::test]
async fn an_order_on_its_way_is_not_unclear() {
    let s = setup(Trading { silent: true, ..Trading::default() }).await;
    let stream = s.app.open_stream();
    portfolio(&stream, "account", |p| p.problem.is_none()).await;
    let (app, a) = (s.app.clone(), s.a.clone());
    let sending = tokio::spawn(async move { app.place_order(&a, &USER, buy("1", 0.01)).await });
    while s.sim.trades().is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    s.sim.foreign_position("EURUSD", true, 0.02);
    let mut seen = 0;
    while !sending.is_finished() {
        if let Ok(b) = tokio::time::timeout(Duration::from_millis(100), stream.next()).await
            && let Some(p) = b.portfolio
            && !sending.is_finished()
        {
            assert!(p.unclear.is_empty());
            seen += 1;
        }
    }
    assert!(seen > 0, "the account was never shown meanwhile");
    assert_eq!(sending.await.unwrap().unwrap().status, OrderStatus::Unknown);
}

/// The program ends before anybody could notice that the position is missing.
#[tokio::test]
async fn a_position_is_looked_for_again_after_a_restart() {
    let s = setup(Trading { phantom: true, ..Trading::default() }).await;
    assert_eq!(s.place(buy("1", 0.02)).await.status, OrderStatus::Filled);
    s.sim.set_trading(Trading::default());
    let s = restart(s).await;
    let stream = s.app.open_stream();
    portfolio(&stream, "warning", |p| p.checking.iter().any(|c| c.missing)).await;
    assert_eq!(s.refused(buy("2", 0.01)).await, ErrorCode::UnclearOrder);
    s.app.dismiss(&s.a, "1").unwrap();
    // One that is there locks nothing.
    assert_eq!(s.place(buy("2", 0.01)).await.status, OrderStatus::Filled);
    drop(stream);
    let s = restart(s).await;
    let stream = s.app.open_stream();
    portfolio(&stream, "the position", |p| p.positions.len() == 1 && p.checking.is_empty()).await;
    assert_eq!(s.place(buy("3", 0.01)).await.status, OrderStatus::Filled);
}

/// The server reports an order as executed, but there is no position.
#[tokio::test]
async fn a_missing_position_locks_new_orders_also_after_a_restart() {
    let s = setup(Trading { phantom: true, ..Trading::default() }).await;
    let stream = s.app.open_stream();
    assert_eq!(s.place(buy("1", 0.02)).await.status, OrderStatus::Filled);
    portfolio(&stream, "warning", |p| p.checking.iter().any(|c| c.missing)).await;
    s.sim.set_trading(Trading::default());
    assert_eq!(s.refused(buy("2", 0.01)).await, ErrorCode::UnclearOrder);
    drop(stream);
    let s = restart(s).await;
    assert_eq!(s.refused(buy("2", 0.01)).await, ErrorCode::UnclearOrder);
    let stream = s.app.open_stream();
    portfolio(&stream, "warning again", |p| p.problem.is_none() && p.checking.iter().any(|c| c.missing)).await;
    s.app.dismiss(&s.a, "1").unwrap();
    assert_eq!(s.place(buy("2", 0.01)).await.status, OrderStatus::Filled);
    drop(stream);
    let s = restart(s).await;
    assert_eq!(s.place(buy("3", 0.01)).await.status, OrderStatus::Filled);
}

/// We set it, and a new login lists it. Before the program has looked, somebody
/// removes it with a message that is not readable. The next login does not list
/// it any more, so what the server once confirmed to us does not count.
#[tokio::test]
async fn a_removed_stop_does_not_come_back_with_a_new_login() {
    let s = setup(Trading { changes: Changes::Garbled, ..Trading::default() }).await;
    let stream = s.app.open_stream();
    let price = Some(1.0);
    let limit = OrderRequest { kind: OrderKind::Limit, price, sl: Some(0.99), tp: Some(1.01), ..buy("1", 0.01) };
    let ticket = s.place(limit).await.ticket.unwrap();
    s.sim.set_trading(Trading { pending: PendingNews::Odd, ..Trading::default() });
    s.sim.foreign_order_meanwhile(TradeRequest {
        action: action::REVISE,
        symbol: "EURUSD".into(),
        order: ticket.parse().unwrap(),
        kind: kind::BUY_LIMIT,
        volume: units(0.01),
        price: 1.0,
        ..Default::default()
    });
    let unknown = Unknown { sl: true, tp: true };
    // From the new login on neither the old values nor "none" may be shown as
    // certain, not even for a moment.
    let look = |p: &Portfolio| {
        let sure = p.problem.is_none() && s.sim.logins() >= 2 && s.sim.open().1.first().is_some_and(|o| o.sl == 0.0);
        if sure && let [o] = &p.orders[..] {
            assert_eq!((o.unknown, o.order.sl, o.order.tp), (unknown, None, None));
        }
        sure && p.orders.len() == 1
    };
    portfolio(&stream, "an order without certain stops", look).await;
    let logins = s.sim.logins();
    s.app.reconnect().unwrap();
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(3) || s.sim.logins() == logins {
        assert!(start.elapsed() < Duration::from_secs(20), "no new login");
        // What a window sees that opens right now.
        let shown = s.app.open_stream();
        if let Ok(batch) = tokio::time::timeout(Duration::from_millis(100), shown.next()).await {
            batch.portfolio.iter().for_each(|p| _ = look(p));
        }
        if let Ok(orders) = s.app.pending_orders(&s.a).await {
            assert!(orders.iter().all(|o| (o.sl, o.tp) == (None, None)), "{orders:?}");
        }
    }
    portfolio(&s.app.open_stream(), "still an order without certain stops", look).await;
    let sent = s.sim.trades().len();
    let keep = Modify { price: Some(1.001), sl: Change::Keep, tp: Change::Keep, only_tighter: false };
    let refused = s.app.modify(&s.a, &USER, &ticket, keep).await.unwrap_err();
    assert_eq!((refused.code, s.sim.trades().len()), (ErrorCode::InvalidArgument, sent));
    let set = Modify { price: None, sl: Change::Set(0.98), tp: Change::Set(1.02), only_tighter: false };
    s.sim.set_trading(Trading::default());
    s.app.modify(&s.a, &USER, &ticket, set).await.unwrap();
    portfolio(&s.app.open_stream(), "the new stops", |p| {
        p.orders.iter().any(|o| (o.order.sl, o.order.tp) == (Some(0.98), Some(1.02)) && o.unknown == Unknown::default())
    })
    .await;
}

/// The server changes an order, but neither answers nor reports it. The old
/// values are never shown as certain, and only a new login tells the new ones.
#[tokio::test]
async fn a_change_without_any_word_is_looked_up_with_a_new_login() {
    let s = setup(Trading { pending: PendingNews::Untold, ..Trading::default() }).await;
    let stream = s.app.open_stream();
    let price = Some(1.0);
    let limit = OrderRequest { kind: OrderKind::Limit, price, sl: Some(0.99), ..buy("1", 0.01) };
    let ticket = s.place(limit).await.ticket.unwrap();
    portfolio(&stream, "the order", |p| p.problem.is_none() && p.orders.len() == 1).await;
    let logins = s.sim.logins();
    s.sim.set_trading(Trading { silent: true, pending: PendingNews::Untold, ..Trading::default() });
    let change = Modify { price: Some(0.999), sl: Change::Set(0.98), tp: Change::Keep, only_tighter: false };
    let r = s.app.modify(&s.a, &USER, &ticket, change).await.unwrap();
    assert_eq!(r.status, OrderStatus::Unknown);
    let sure = |p: &Portfolio| p.problem.is_none() && p.orders.len() == 1;
    let old = |p: &Portfolio| p.orders[0].order.price == 1.0 || p.orders[0].order.sl == Some(0.99);
    // With the answer the list is not certain any more.
    assert!(s.app.pending_orders(&s.a).await.is_ok_and(|o| o[0].price == 0.999 && o[0].sl == Some(0.98)));
    let p = portfolio(&stream, "the new values", |p| sure(p) && !old(p)).await;
    assert_eq!((p.orders[0].order.price, p.orders[0].order.sl), (0.999, Some(0.98)));
    assert_eq!((s.sim.logins(), s.sim.trades().len()), (logins + 1, 2));
}

/// Success comes as the short answer alone, or nothing comes at all, and in
/// both cases no message about the change. A new login tells what happened.
#[tokio::test]
async fn success_without_a_report_is_looked_up_with_a_new_login() {
    for short in [true, false] {
        let s = setup(Trading::default()).await;
        let stream = s.app.open_stream();
        let limit =
            |id: &str| OrderRequest { kind: OrderKind::Limit, price: Some(1.0), sl: Some(0.99), ..buy(id, 0.01) };
        let ticket = s.place(limit("1")).await.ticket.unwrap();
        portfolio(&stream, "the order", |p| p.problem.is_none() && p.orders.len() == 1).await;
        let quiet = Trading { short_answers: short, silent: !short, changes: Changes::Missing, ..Trading::default() };
        s.sim.set_trading(quiet);
        let logins = s.sim.logins();

        // A change.
        let change = Modify { price: Some(0.999), sl: Change::Set(0.98), tp: Change::Keep, only_tighter: false };
        let r = s.app.modify(&s.a, &USER, &ticket, change).await.unwrap();
        assert_eq!(r.status, if short { OrderStatus::Placed } else { OrderStatus::Unknown });
        let o = s.app.pending_orders(&s.a).await.unwrap().remove(0);
        assert_eq!((o.price, o.sl), (0.999, Some(0.98)), "short: {short}");
        assert_eq!(s.sim.logins(), logins + 1);

        // A new order. It is found by its mark.
        let r = s.app.place_order(&s.a, &USER, limit("2")).await.unwrap();
        assert_eq!(r.status, if short { OrderStatus::Placed } else { OrderStatus::Unknown }, "{r:?}");
        assert_eq!(s.app.pending_orders(&s.a).await.unwrap().len(), 2, "short: {short}");
        assert_eq!(s.sim.logins(), logins + 2);
        portfolio(&stream, "both orders", |p| {
            p.problem.is_none() && p.orders.len() == 2 && p.unclear.is_empty() && p.checking.is_empty()
        })
        .await;
        let again = s.app.place_order(&s.a, &USER, limit("2")).await.unwrap();
        assert!(again.status == OrderStatus::Placed && again.ticket.is_some(), "{again:?}");

        // The end of an order.
        let r = s.app.cancel(&s.a, &USER, &again.ticket.unwrap()).await.unwrap();
        assert_eq!(r.status, if short { OrderStatus::Placed } else { OrderStatus::Unknown });
        let left = s.app.pending_orders(&s.a).await.unwrap();
        assert_eq!(left.iter().map(|o| &o.ticket).collect::<Vec<_>>(), [&ticket], "short: {short}");
        assert_eq!((s.sim.logins(), s.sim.trades().len()), (logins + 3, 4));
    }
}

fn tighten(sl: f64) -> Modify {
    Modify { sl: Change::Set(sl), only_tighter: true, ..Modify::default() }
}

#[tokio::test]
async fn a_stop_loss_only_gets_tighter_if_asked() {
    let s = setup(Trading::default()).await;
    let stops = |ticket: &str| {
        let p = s.sim.open().0.into_iter().find(|p| p.ticket.to_string() == ticket).unwrap();
        (p.sl, p.tp)
    };
    for (id, side, tp, good, same, wider) in [
        ("1", Side::Buy, 1.6, [0.5, 0.500_01, 0.6], [0.6, 0.600_004, 0.599_996], 0.599_99),
        ("2", Side::Sell, 0.4, [1.6, 1.599_99, 1.5], [1.5, 1.499_996, 1.500_004], 1.500_01),
    ] {
        let order = OrderRequest { side, tp: Some(tp), ..buy(id, 0.01) };
        let ticket = s.place(order).await.ticket.unwrap();
        // The first one: there was none.
        for sl in good {
            let done = s.app.modify(&s.a, &USER, &ticket, tighten(sl)).await.unwrap();
            assert_eq!((done.status, stops(&ticket)), (OrderStatus::Placed, (sl, tp)));
        }
        let sent = s.sim.trades().len();
        // Compared as it would go out: these are equal after rounding.
        for sl in same.into_iter().chain([wider]) {
            let refused = s.app.modify(&s.a, &USER, &ticket, tighten(sl)).await.unwrap_err();
            assert_eq!(refused.code, ErrorCode::NotTighter, "{sl}");
        }
        for sl in [Change::Clear, Change::Keep, Change::Set(f64::NAN)] {
            let change = Modify { sl, tp: Change::Set(tp + 0.1), ..tighten(1.0) };
            let refused = s.app.modify(&s.a, &USER, &ticket, change).await.unwrap_err();
            assert_eq!(refused.code, ErrorCode::InvalidArgument);
        }
        assert_eq!((s.sim.trades().len(), stops(&ticket)), (sent, (good[2], tp)));
        // Without the wish it works as ever.
        let change = Modify { only_tighter: false, ..tighten(wider) };
        s.app.modify(&s.a, &USER, &ticket, change).await.unwrap();
        assert_eq!(stops(&ticket), (wider, tp));
    }
    let limit = OrderRequest { kind: OrderKind::Limit, price: Some(0.9), sl: Some(0.5), ..buy("3", 0.01) };
    let ticket = s.place(limit).await.ticket.unwrap();
    let sent = s.sim.trades().len();
    let refused = s.app.modify(&s.a, &USER, &ticket, tighten(0.6)).await.unwrap_err();
    assert_eq!((refused.code, s.sim.trades().len()), (ErrorCode::InvalidArgument, sent));
}

/// Somebody sets a better stop loss on a phone before the change goes out.
#[tokio::test]
async fn a_better_stop_loss_from_a_phone_stays() {
    let s = setup(Trading::default()).await;
    let ticket = s.place(OrderRequest { sl: Some(0.5), ..buy("1", 0.01) }).await.ticket.unwrap();
    let phone = |sl| s.sim.foreign_order(&mt5_sim::stops("EURUSD", ticket.parse().unwrap(), sl, 0.0));
    let sl = || s.sim.open().0.iter().find(|p| p.ticket.to_string() == ticket).unwrap().sl;
    let stream = s.app.open_stream();
    let seen = |sl: f64| move |p: &Portfolio| p.positions.iter().any(|p| p.position.sl == Some(sl));

    // Known before it is asked for.
    phone(0.7);
    portfolio(&stream, "the stop loss of the phone", seen(0.7)).await;
    let sent = s.sim.trades().len();
    let refused = s.app.modify(&s.a, &USER, &ticket, tighten(0.6)).await.unwrap_err();
    assert_eq!((refused.code, s.sim.trades().len(), sl()), (ErrorCode::NotTighter, sent, 0.7));

    // While the change waits for the answer to another one. The first time
    // nobody interferes, so it is the phone that makes the difference.
    let other = s.place(buy("2", 0.01)).await.ticket.unwrap();
    for (new, phone_sets) in [(0.75, None), (0.8, Some(0.9)), (0.95, Some(0.85))] {
        s.sim.set_trading(Trading { late: Duration::from_secs(2), ..Trading::default() });
        let sent = s.sim.trades().len();
        let change = |ticket: &String, change: Modify| {
            let (app, a, ticket) = (s.app.clone(), s.a.clone(), ticket.clone());
            tokio::spawn(async move { app.modify(&a, &USER, &ticket, change).await })
        };
        let first = change(&other, Modify { sl: Change::Set(new - 0.3), ..Modify::default() });
        while s.sim.trades().len() == sent {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let change = change(&ticket, tighten(new));
        tokio::time::sleep(Duration::from_millis(700)).await;
        s.sim.set_trading(Trading::default());
        if let Some(sl) = phone_sets {
            phone(sl);
            portfolio(&stream, "the stop loss of the phone", seen(sl)).await;
        }
        assert!(!change.is_finished() && !first.is_finished(), "nothing had to wait");
        assert_eq!(first.await.unwrap().unwrap().status, OrderStatus::Placed);
        let done = change.await.unwrap();
        match phone_sets {
            None => {
                assert_eq!(done.unwrap().status, OrderStatus::Placed);
                assert_eq!((s.sim.trades().len(), sl()), (sent + 2, new));
            }
            Some(set) => {
                assert_eq!(done.unwrap_err().code, ErrorCode::Unconfirmed);
                assert_eq!((s.sim.trades().len(), sl()), (sent + 1, set));
            }
        }
    }
    // The next try sees the state that the phone left.
    s.app.modify(&s.a, &USER, &ticket, tighten(0.95)).await.unwrap();
    assert_eq!(sl(), 0.95);
}

#[tokio::test]
async fn an_unknown_stop_loss_is_not_called_tighter() {
    let s = setup(Trading { stops_shown_as: Some(f64::NAN), ..Trading::default() }).await;
    let foreign = s.sim.foreign_position("EURUSD", false, 0.02).to_string();
    s.sim.drop_connections();
    let stream = s.app.open_stream();
    portfolio(&stream, "unknown stops", |p| p.positions.iter().any(|p| p.unknown.sl && p.unknown.tp)).await;
    let both = Modify { tp: Change::Set(1.6), ..tighten(0.6) };
    for change in [tighten(0.6), both.clone()] {
        let refused = s.app.modify(&s.a, &USER, &foreign, change).await.unwrap_err();
        assert_eq!((refused.code, s.sim.trades().len()), (ErrorCode::Unconfirmed, 0));
    }
    s.app.modify(&s.a, &USER, &foreign, Modify { only_tighter: false, ..both }).await.unwrap();
    assert_eq!(s.sim.trades().len(), 1);
}

/// In autumn the server's clock goes back by an hour while we are logged in.
#[tokio::test]
async fn orders_go_on_after_summer_time() {
    let sim = Server::start(config(Trading::default())).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let options = Options { clock_settle: Duration::from_secs(2), ..Options::default() };
    let (app, a) = start_with(&sim, dir.path(), options).await;
    let clock = async |offset| {
        while app.state().clock_offset != Some(offset) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let clock = async |offset| {
        tokio::time::timeout(Duration::from_secs(20), clock(offset)).await.expect("the clock is measured")
    };
    clock(7200).await;
    assert_eq!(app.place_order(&a, &USER, buy("summer", 0.01)).await.unwrap().status, OrderStatus::Filled);

    sim.set_clock(3600);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(app.quote(&a, "EURUSD").await.unwrap().stale, "no hasty change");
    clock(3600).await;
    assert!(!app.quote(&a, "EURUSD").await.unwrap().stale);
    assert_eq!(app.place_order(&a, &USER, buy("winter", 0.01)).await.unwrap().status, OrderStatus::Filled);

    sim.set_clock(7200);
    clock(7200).await;
    assert_eq!(app.place_order(&a, &USER, buy("spring", 0.01)).await.unwrap().status, OrderStatus::Filled);
}

/// Rules of the user, as simple as they can be.
#[derive(Default)]
struct Rules {
    app: std::sync::Mutex<Option<App>>,
    locked: AtomicBool,
    slow: AtomicBool,
    /// Holds an order back until it is logged out.
    until_gone: AtomicBool,
    asked: AtomicUsize,
}

const MOST_LOTS: f64 = 0.03;

#[async_trait]
impl Gate for Rules {
    async fn check(&self, a: &str, _: &Actor, order: &OrderRequest) -> Result<(), ApiError> {
        self.asked.fetch_add(1, SeqCst);
        let app = self.app.lock().unwrap().clone().unwrap();
        if self.slow.load(SeqCst) {
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
        while self.until_gone.load(SeqCst) && app.positions(a).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let open: f64 = app.positions(a).await.unwrap_or_default().iter().map(|p| p.volume).sum();
        if self.locked.load(SeqCst) || open + order.volume > MOST_LOTS + 1e-9 {
            return Err(ApiError::new(ErrorCode::RuleBroken, "test"));
        }
        Ok(())
    }
}

async fn with_rules() -> (Setup, Arc<Rules>) {
    let s = setup(Trading::default()).await;
    let rules = Arc::new(Rules::default());
    *rules.app.lock().unwrap() = Some(s.app.clone());
    s.app.set_gate(rules.clone());
    (s, rules)
}

#[tokio::test]
async fn a_broken_rule_stops_only_new_orders() {
    let (s, rules) = with_rules().await;
    let ticket = s.place(buy("1", 0.01)).await.ticket.unwrap();
    let limit = |id: &str| OrderRequest { kind: OrderKind::Limit, price: Some(1.0), ..buy(id, 0.01) };
    let waiting = s.place(limit("2")).await.ticket.unwrap();
    rules.locked.store(true, SeqCst);
    let (sent, asked) = (s.sim.trades().len(), rules.asked.load(SeqCst));
    let ai = Actor::Ai { client: "test".into() };
    for order in [buy("3", 0.01), limit("4")] {
        assert_eq!(s.refused(order.clone()).await, ErrorCode::RuleBroken);
        assert_eq!(s.app.place_order(&s.a, &ai, order).await.unwrap_err().code, ErrorCode::RuleBroken);
    }
    assert_eq!(rules.asked.load(SeqCst), asked + 4);
    // The same one again tells what became of it, without asking.
    assert_eq!(s.place(buy("1", 0.01)).await.ticket.as_ref(), Some(&ticket));
    assert_eq!((s.sim.trades().len(), rules.asked.load(SeqCst)), (sent, asked + 4));

    let sl = Modify { price: None, sl: Change::Set(1.0), tp: Change::Keep, only_tighter: false };
    assert_eq!(s.app.modify(&s.a, &USER, &ticket, sl).await.unwrap().status, OrderStatus::Placed);
    assert_eq!(s.app.cancel(&s.a, &USER, &waiting).await.unwrap().status, OrderStatus::Placed);
    assert_eq!(s.app.close(&s.a, &USER, &ticket, None).await.unwrap().status, OrderStatus::Filled);
    // The id of what was refused is still free.
    rules.locked.store(false, SeqCst);
    assert_eq!(s.place(buy("3", 0.01)).await.status, OrderStatus::Filled);
}

/// Each of them would keep the rule alone.
#[tokio::test]
async fn two_orders_at_once_do_not_pass_a_limit_together() {
    let (s, _rules) = with_rules().await;
    let place = |id: &str| s.app.place_order(&s.a, &USER, buy(id, 0.02));
    let (one, two) = tokio::join!(place("1"), place("2"));
    let refused = [one, two].into_iter().filter_map(Result::err).map(|e| e.code).collect::<Vec<_>>();
    assert_eq!(refused, [ErrorCode::RuleBroken]);
    assert_eq!(s.sim.trades().len(), 1);
}

#[tokio::test]
async fn rules_that_do_not_answer_stop_an_order() {
    let (s, rules) = with_rules().await;
    rules.slow.store(true, SeqCst);
    let start = std::time::Instant::now();
    assert_eq!(s.refused(buy("1", 0.01)).await, ErrorCode::RulesUnknown);
    assert!((0.9..2.0).contains(&start.elapsed().as_secs_f64()), "{:?}", start.elapsed());
    rules.slow.store(false, SeqCst);
    assert_eq!(s.place(buy("1", 0.01)).await.status, OrderStatus::Filled);
}

#[tokio::test]
async fn nothing_is_sent_after_a_logout_during_the_check() {
    let (s, rules) = with_rules().await;
    rules.until_gone.store(true, SeqCst);
    let (order, ()) = tokio::join!(s.app.place_order(&s.a, &USER, buy("1", 0.01)), async {
        while rules.asked.load(SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        s.app.logout();
    });
    let code = order.unwrap_err().code;
    assert!(matches!(code, ErrorCode::NotSent | ErrorCode::NotConnected), "{code:?}");
    assert!(s.sim.trades().is_empty());
}
