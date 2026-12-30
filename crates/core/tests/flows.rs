//! One order after the other through everything that can happen to it, on a
//! server that behaves as measured at a broker, as far as that is known.

use std::time::{Duration, Instant};

use lumenview_api::{Actor, Change, Core, ErrorCode, Modify, OrderKind, OrderRequest, OrderResult, OrderStatus, Side};
use lumenview_core::{App, Error, Options, Phase, Portfolio, Simulator, Stream};
use mt5_sim::wire::TradeRequest;
use mt5_sim::{Config, Garbled, LoginMode, Open, Server, Trading, action, kind, stops, units};
use tempfile::TempDir;
use tokio::time::sleep;

const E: &str = "EURUSD";
const KEEP: Modify = Modify { price: None, sl: Change::Keep, tp: Change::Keep, only_tighter: false };

struct Setup {
    app: App,
    sim: Server,
    a: String,
    stream: Stream,
    _dir: TempDir,
}

async fn setup() -> Setup {
    let (app, sim, a, dir) = logged_in().await;
    let stream = app.open_stream();
    Setup { app, sim, a, stream, _dir: dir }
}

/// Without a window or anybody else who asks.
async fn logged_in() -> (App, Server, String, TempDir) {
    let config = Config { tick_every: Duration::from_millis(50), ..Config::like_broker(1000, "simulation") };
    let sim = Server::start(config).await.unwrap();
    sim.set_price(E, 1.1, 1.10001);
    let dir = tempfile::tempdir().unwrap();
    let simulator = Some(Simulator { server: "Sim-Demo".into(), address: sim.addr() });
    let app = App::new(Options { config_dir: Some(dir.path().into()), simulator, ..Options::default() }).unwrap();
    let login = || app.login("Sim-Demo", 1000, String::from("simulation").into());
    if let Err(Error::Certificate(c)) = login().await {
        app.trust("Sim-Demo", &c.sha256).unwrap();
        login().await.unwrap();
    }
    let a = app.accounts().await.unwrap()[0].account_id.clone();
    (app, sim, a, dir)
}

fn order(id: &str, side: Side, kind: OrderKind, price: Option<f64>) -> OrderRequest {
    OrderRequest {
        client_order_id: id.into(),
        symbol: E.into(),
        side,
        kind,
        volume: 0.03,
        price,
        stop_limit_price: None,
        sl: None,
        tp: None,
        max_deviation_points: None,
        comment: None,
    }
}

fn market(id: &str, side: Side) -> OrderRequest {
    order(id, side, OrderKind::Market, None)
}

impl Setup {
    async fn place(&self, order: OrderRequest, status: OrderStatus) -> String {
        let r = self.app.place_order(&self.a, &Actor::User, order).await.unwrap();
        assert_eq!(r.status, status, "{r:?}");
        r.ticket.unwrap()
    }

    async fn modify(&self, ticket: &str, change: Modify) -> OrderResult {
        self.app.modify(&self.a, &Actor::User, ticket, change).await.unwrap()
    }

    async fn close(&self, ticket: &str, lots: Option<f64>) -> OrderResult {
        self.app.close(&self.a, &Actor::User, ticket, lots).await.unwrap()
    }

    /// Waits until the interface is shown this and it is certain.
    async fn shows(&self, what: &str, ok: impl Fn(&Portfolio) -> bool) -> Portfolio {
        let found = async {
            loop {
                if let Some(p) = self.stream.next().await.portfolio
                    && p.problem.is_none()
                    && p.checking.is_empty()
                    && ok(&p)
                {
                    return p;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(20), found).await.unwrap_or_else(|_| panic!("never shown: {what}"))
    }

    fn position(&self, ticket: &str) -> Option<Open> {
        self.sim.open().0.into_iter().find(|p| p.ticket.to_string() == ticket)
    }
}

fn held<'a>(p: &'a Portfolio, ticket: &str) -> Option<&'a lumenview_api::Position> {
    p.positions.iter().map(|h| &h.position).find(|p| p.ticket == ticket)
}

#[tokio::test]
async fn pending_orders_are_placed_changed_reached_and_deleted() {
    let s = setup().await;
    for (n, side) in [Side::Buy, Side::Sell].into_iter().enumerate() {
        let way = if side == Side::Buy { 1.0 } else { -1.0 };
        let at = |pips: f64| ((1.1 + way * pips * 1e-4) * 1e5).round() / 1e5;
        for (kind, price, new, reached) in [
            (OrderKind::Limit, -20.0, -10.0, -11.0),
            (OrderKind::Stop, 20.0, 10.0, 11.0),
            (OrderKind::StopLimit, 20.0, 10.0, 11.0),
        ] {
            s.sim.set_price(E, 1.1, 1.10001);
            let id = format!("{n}-{kind:?}");
            let mut new_order = order(&id, side, kind, Some(at(price)));
            let entry = if kind == OrderKind::StopLimit { 5.0 } else { price };
            new_order.stop_limit_price = (kind == OrderKind::StopLimit).then(|| at(entry));
            (new_order.sl, new_order.tp) = (Some(at(entry - 30.0)), Some(at(entry + 30.0)));
            let deleted = s
                .place(OrderRequest { client_order_id: format!("{id}-x"), ..new_order.clone() }, OrderStatus::Placed)
                .await;
            let ticket = s.place(new_order, OrderStatus::Placed).await;
            s.shows("both orders", |p| p.orders.len() == 2).await;
            s.app.cancel(&s.a, &Actor::User, &deleted).await.unwrap();
            s.shows("one deleted", |p| p.orders.len() == 1 && p.orders[0].order.ticket == ticket).await;

            let done = s.modify(&ticket, Modify { price: Some(at(new)), ..KEEP }).await;
            assert_eq!(done.status, OrderStatus::Placed, "{done:?}");
            let sl = at(entry - 30.0);
            s.shows("the new price", |p| p.orders[0].order.price == at(new) && p.orders[0].order.sl == Some(sl)).await;

            let bid = if side == Side::Buy { at(reached) - 1e-5 } else { at(reached) };
            s.sim.set_price(E, (bid * 1e5).round() / 1e5, (bid * 1e5 + 1.0).round() / 1e5);
            if kind == OrderKind::StopLimit {
                // It waits as a limit order from now on.
                let is_limit = |p: &Portfolio| {
                    p.orders.iter().any(|o| o.order.kind == OrderKind::Limit && o.order.price == at(5.0))
                };
                s.shows("a limit order", is_limit).await;
                s.sim.set_price(E, at(4.0), (at(4.0) * 1e5 + 1.0).round() / 1e5);
            }
            let p = s.shows("the position", |p| p.orders.is_empty() && held(p, &ticket).is_some()).await;
            let p = held(&p, &ticket).unwrap();
            assert_eq!((p.side, p.volume, p.sl, p.tp), (side, 0.03, Some(sl), Some(at(entry + 30.0))));
            assert_eq!(s.close(&ticket, None).await.status, OrderStatus::Filled);
            s.shows("nothing", |p| p.positions.is_empty() && p.orders.is_empty()).await;
        }
    }
}

#[tokio::test]
async fn stops_are_set_moved_removed_and_reached() {
    let s = setup().await;
    for (n, side) in [Side::Buy, Side::Sell].into_iter().enumerate() {
        let way = if side == Side::Buy { 1.0 } else { -1.0 };
        let at = |pips: f64| ((1.1 + way * pips * 1e-4) * 1e5).round() / 1e5;
        for (m, hit) in [-12.0, 12.0].into_iter().enumerate() {
            s.sim.set_price(E, 1.1, 1.10001);
            // Another one of the same side stays as it is.
            let other = s.place(market(&format!("{n}{m}-other"), side), OrderStatus::Filled).await;
            let ticket = s.place(market(&format!("{n}{m}"), side), OrderStatus::Filled).await;
            let set = |sl, tp| Modify { price: None, sl, tp, only_tighter: false };
            for (change, sl, tp) in [
                (set(Change::Set(at(-20.0)), Change::Keep), Some(at(-20.0)), None),
                (set(Change::Keep, Change::Set(at(20.0))), Some(at(-20.0)), Some(at(20.0))),
                (set(Change::Clear, Change::Keep), None, Some(at(20.0))),
                (set(Change::Set(at(-10.0)), Change::Set(at(10.0))), Some(at(-10.0)), Some(at(10.0))),
            ] {
                assert_eq!(s.modify(&ticket, change).await.status, OrderStatus::Placed);
                s.shows("the stops", |p| {
                    held(p, &ticket).is_some_and(|p| (p.sl, p.tp) == (sl, tp))
                        && held(p, &other).is_some_and(|p| (p.sl, p.tp) == (None, None))
                })
                .await;
            }
            // The wrong side is refused by the server, and nothing changes.
            let wrong = s.modify(&ticket, set(Change::Set(at(5.0)), Change::Keep)).await;
            assert_eq!((wrong.status, wrong.retcode), (OrderStatus::Rejected, Some(10_016)));

            s.sim.set_price(E, at(hit), (at(hit) * 1e5 + 1.0).round() / 1e5);
            s.shows("only the other one", |p| p.positions.len() == 1 && held(p, &other).is_some()).await;
            s.close(&other, None).await;
            s.shows("nothing", |p| p.positions.is_empty()).await;
        }
    }
}

#[tokio::test]
async fn parts_of_several_positions_beside_foreign_ones() {
    let s = setup().await;
    let foreign = s.sim.foreign_position(E, true, 0.05).to_string();
    let long = s.place(market("long", Side::Buy), OrderStatus::Filled).await;
    let short = s.place(market("short", Side::Sell), OrderStatus::Filled).await;
    let second = s.place(market("second", Side::Buy), OrderStatus::Filled).await;
    let volumes = |p: &Portfolio| {
        [&foreign, &long, &short, &second].map(|t| held(p, t).map_or(0, |p| (p.volume * 100.0).round() as u32))
    };
    s.shows("four", |p| volumes(p) == [5, 3, 3, 3]).await;
    s.close(&long, Some(0.01)).await;
    s.shows("a part closed", |p| volumes(p) == [5, 2, 3, 3]).await;
    let more = s.app.close(&s.a, &Actor::User, &long, Some(0.03)).await.unwrap_err();
    assert_eq!(more.code, ErrorCode::InvalidArgument);
    s.close(&short, None).await;
    s.shows("the short one closed", |p| volumes(p) == [5, 2, 0, 3]).await;
    s.app.reconnect().unwrap();
    sleep(Duration::from_millis(500)).await;
    s.close(&long, Some(0.02)).await;
    s.shows("after a new login", |p| volumes(p) == [5, 0, 0, 3]).await;
}

/// Somebody trades on the phone while an order is prepared here or on its way.
#[tokio::test]
async fn the_phone_meanwhile() {
    let s = setup().await;
    let ticket = s.place(market("1", Side::Buy), OrderStatus::Filled).await;
    let number: u64 = ticket.parse().unwrap();
    s.sim.foreign_order(&stops(E, number, 1.09, 0.0));
    s.shows("the stop of the phone", |p| held(p, &ticket).is_some_and(|p| p.sl == Some(1.09))).await;
    let tp = Modify { tp: Change::Set(1.12), ..KEEP };
    s.modify(&ticket, tp).await;
    assert_eq!(s.position(&ticket).map(|p| (p.sl, p.tp)), Some((1.09, 1.12)));

    // At any moment of a change: either it does not leave, or it does not undo
    // what the phone did before it was sent.
    for after in [0, 20, 60, 100, 140, 200] {
        let sl = 1.09 + f64::from(after) * 1e-5 + 1e-4;
        let sl = (sl * 1e5).round() / 1e5;
        let new = 1.12 + f64::from(after) * 1e-5 + 1e-4;
        let (app, a, t) = (s.app.clone(), s.a.clone(), ticket.clone());
        let change = Modify { tp: Change::Set((new * 1e5).round() / 1e5), ..KEEP };
        let task = tokio::spawn(async move { app.modify(&a, &Actor::User, &t, change).await });
        sleep(Duration::from_millis(after as u64)).await;
        s.sim.foreign_order(&stops(E, number, sl, 1.12));
        let _ = task.await.unwrap();
        let real = s.position(&ticket).unwrap();
        s.shows("what is there", |p| held(p, &ticket).is_some_and(|p| p.sl == Some(real.sl) && p.tp == Some(real.tp)))
            .await;
    }

    // Closed on the phone while closing here: nothing new is opened.
    let (app, a, t) = (s.app.clone(), s.a.clone(), ticket.clone());
    let task = tokio::spawn(async move { app.close(&a, &Actor::User, &t, None).await });
    s.sim.foreign_order(&TradeRequest {
        action: action::MARKET,
        symbol: E.into(),
        volume: units(0.03),
        kind: kind::SELL,
        filling: 1,
        price: 1.0,
        position: number,
        ..TradeRequest::default()
    });
    let done = task.await.unwrap();
    assert!(!matches!(&done, Ok(r) if r.status == OrderStatus::Filled), "{done:?}");
    s.shows("nothing", |p| p.positions.is_empty()).await;
    assert!(s.sim.open().0.is_empty());
}

#[tokio::test]
async fn every_refusal_tells_why_and_changes_nothing() {
    let s = setup().await;
    let ticket = s.place(market("own", Side::Buy), OrderStatus::Filled).await;
    let limit = s.place(order("limit", Side::Buy, OrderKind::Limit, Some(1.09)), OrderStatus::Placed).await;
    let before = s.sim.open();
    for (code, word) in [
        (10_004, "price"),
        (10_006, "refused"),
        (10_017, "disabled"),
        (10_018, "closed"),
        (10_019, "money"),
        (10_020, "price"),
        (10_021, "no price"),
    ] {
        s.sim.set_trading(Trading { refuse: Some(code), ..Trading::default() });
        let id = |k: &str| format!("{k}-{code}");
        let user = &Actor::User;
        let new = s.app.place_order(&s.a, user, market(&id("m"), Side::Buy)).await;
        let again = s.app.place_order(&s.a, user, market(&id("m"), Side::Buy)).await;
        assert_eq!(new, again);
        for r in [
            new,
            s.app.place_order(&s.a, user, order(&id("l"), Side::Sell, OrderKind::Limit, Some(1.12))).await,
            s.app.modify(&s.a, user, &ticket, Modify { sl: Change::Set(1.09), ..KEEP }).await,
            s.app.modify(&s.a, user, &limit, Modify { price: Some(1.08), ..KEEP }).await,
            s.app.close(&s.a, user, &ticket, None).await,
            s.app.cancel(&s.a, user, &limit).await,
        ] {
            let r = r.unwrap();
            assert_eq!((r.status, r.retcode), (OrderStatus::Rejected, Some(code)), "{r:?}");
            assert!(r.message.contains(word), "{r:?}");
        }
        assert_eq!(s.sim.open(), before);
    }
}

/// The connection breaks before, while and after an order is sent. In the end
/// the interface knows whether there is a position, and there is one at most.
#[tokio::test]
async fn a_break_at_any_moment_makes_at_most_one_position() {
    let s = setup().await;
    let mut positions = 0;
    for after in [0, 15, 40, 70, 110, 160, 230] {
        let id = format!("cut-{after}");
        let (app, a, new) = (s.app.clone(), s.a.clone(), market(&id, Side::Buy));
        let sent = s.sim.trades().len();
        let task = tokio::spawn(async move { app.place_order(&a, &Actor::User, new).await });
        sleep(Duration::from_millis(after)).await;
        s.sim.drop_connections();
        let first = task.await.unwrap();
        // Hitting the button again with the same order.
        let limit = Instant::now() + Duration::from_secs(20);
        while Instant::now() < limit {
            let again = s.app.place_order(&s.a, &Actor::User, market(&id, Side::Buy)).await;
            if matches!(&again, Ok(r) if r.status == OrderStatus::Filled) {
                break;
            }
            assert!(!matches!(&again, Ok(r) if r.status == OrderStatus::Rejected), "{first:?} {again:?}");
            sleep(Duration::from_millis(300)).await;
        }
        if s.sim.trades().len() == sent {
            // It got lost on the way. The program cannot know that, so it goes on
            // saying so and never sends it again.
            assert!(matches!(&first, Ok(r) if r.status == OrderStatus::Unknown), "{after} ms: {first:?}");
            s.shows("an unclear order", |p| p.positions.len() == positions && p.unclear.len() == 1).await;
            s.app.dismiss(&s.a, &id).unwrap();
        } else {
            assert_eq!(s.sim.trades().len(), sent + 1, "{after} ms: {first:?}");
            positions += 1;
        }
        s.shows("a clear state", |p| p.positions.len() == positions && p.unclear.is_empty()).await;
    }
}

/// An amount that is not a number is never taken for a 0. What needs it is not
/// certain, and nothing new is opened. Everything can still be closed.
#[tokio::test]
async fn without_a_valid_balance_nothing_new_is_opened_but_all_can_be_closed() {
    let s = setup().await;
    let ticket = s.place(market("one", Side::Buy), OrderStatus::Filled).await;
    let resting = s.place(order("rest", Side::Buy, OrderKind::Limit, Some(1.09)), OrderStatus::Placed).await;
    let before = s.shows("both", |p| p.positions.len() == 1 && p.orders.len() == 1).await.balance;
    assert!(s.app.standing(&s.a).is_some());

    s.sim.garble(Some(Garbled::Balance));
    s.app.reconnect().unwrap();
    let warned = async {
        loop {
            if let Some(p) = s.stream.next().await.portfolio
                && p.problem.is_some()
            {
                return p;
            }
        }
    };
    let p = tokio::time::timeout(Duration::from_secs(20), warned).await.expect("no warning");
    assert_eq!((p.balance, p.positions.len()), (before, 1), "the last known state stays, marked");
    assert!(s.app.standing(&s.a).is_none(), "the rules of the account must not trust it");
    let info = s.app.accounts().await.unwrap().remove(0);
    assert_eq!((info.balance, info.equity, info.free_margin), (None, None, None));

    let sent = s.sim.trades().len();
    let e = s.app.place_order(&s.a, &Actor::User, market("two", Side::Buy)).await.unwrap_err();
    assert_eq!((e.code, s.sim.trades().len()), (ErrorCode::Unconfirmed, sent), "{e:?}");
    s.app.cancel(&s.a, &Actor::User, &resting).await.unwrap();
    assert_eq!(s.close(&ticket, None).await.status, OrderStatus::Filled);
    let (positions, orders) = s.sim.open();
    assert!(positions.is_empty() && orders.is_empty());

    s.sim.garble(None);
    s.shows("a valid balance again", |p| p.positions.is_empty()).await;
    s.place(market("three", Side::Buy), OrderStatus::Filled).await;
}

#[tokio::test]
async fn a_balance_that_was_never_valid_is_not_shown_as_0() {
    let s = setup().await;
    s.app.logout();
    s.sim.garble(Some(Garbled::Balance));
    s.app.login("Sim-Demo", 1000, String::from("simulation").into()).await.unwrap();
    let shown = async { while s.stream.next().await.portfolio.is_none() {} };
    assert!(tokio::time::timeout(Duration::from_secs(3), shown).await.is_err());
    assert_eq!(s.app.accounts().await.unwrap()[0].balance, None);
    let e = s.app.place_order(&s.a, &Actor::User, market("one", Side::Buy)).await.unwrap_err();
    assert_eq!((e.code, s.sim.trades().len()), (ErrorCode::Unconfirmed, 0), "{e:?}");
}

#[tokio::test]
async fn a_position_without_a_valid_swap_has_no_certain_result() {
    let s = setup().await;
    let _watch = s.app.watch(&s.a, &[E.into()]).await.unwrap();
    let ticket = s.place(market("one", Side::Buy), OrderStatus::Filled).await;
    s.shows("its value", |p| p.positions.iter().any(|h| h.unit_value.is_some())).await;
    assert!(s.app.accounts().await.unwrap()[0].equity.is_some());

    s.sim.garble(Some(Garbled::Swap));
    s.app.reconnect().unwrap();
    let p = s.shows("no swap", |p| p.positions.iter().any(|h| h.position.swap.is_none())).await;
    assert_eq!(p.positions[0].unit_value, None);
    assert_eq!(s.app.accounts().await.unwrap()[0].equity, None);
    assert!(s.app.standing(&s.a).is_none_or(|s| s.equity.is_none()));
    assert_eq!(s.close(&ticket, None).await.status, OrderStatus::Filled);
}

#[tokio::test]
async fn deals_with_an_invalid_profit_are_an_error_and_not_a_0() {
    let s = setup().await;
    let ticket = s.place(market("one", Side::Buy), OrderStatus::Filled).await;
    s.close(&ticket, None).await;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let deals = async || s.app.deals(&s.a, now - 86_400_000, now + 86_400_000).await;
    assert!(!deals().await.unwrap().is_empty());
    s.sim.garble(Some(Garbled::Deals));
    let e = deals().await.unwrap_err();
    assert_eq!(e.code, ErrorCode::Protocol);
    assert!(e.message.contains("no valid profit for deal") && e.message.contains(E), "{e:?}");
}

/// Nobody can read a message, so stops could have changed. Without any window
/// the program still clears it up, with one new login.
#[tokio::test]
async fn doubts_end_without_anybody_asking() {
    let (app, sim, a, _dir) = logged_in().await;
    let done = app.place_order(&a, &Actor::User, market("one", Side::Buy)).await.unwrap();
    assert_eq!(done.status, OrderStatus::Filled);
    let certain = async |wanted: bool| {
        // Only looks at what the program knows already.
        while app.standing(&a).is_some() != wanted {
            sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), certain(true)).await.expect("certain after the order");
    let logins = sim.logins();
    sim.say_noise();
    tokio::time::timeout(Duration::from_secs(5), certain(false)).await.expect("a message was lost");
    tokio::time::timeout(Duration::from_secs(40), certain(true)).await.expect("nobody cleared it up");
    assert_eq!((sim.logins(), sim.open().0.len()), (logins + 1, 1));
}

/// A refusal is final: the program stops and says so.
#[tokio::test]
async fn a_refused_new_login_is_not_repeated() {
    let (app, sim, ..) = logged_in().await;
    let logins = sim.logins();
    sim.set_login(LoginMode::Refuse);
    sim.drop_connections();
    let failed = async {
        while app.state().phase != Phase::Failed {
            sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), failed).await.expect("the refusal is not shown");
    sleep(Duration::from_secs(4)).await;
    assert_eq!(sim.logins(), logins + 1);
}

/// Only the prices come late. The server is asked nothing for it.
#[tokio::test]
async fn a_late_price_makes_the_results_known_at_once_also_without_a_window() {
    // The profit is in yen, and the account in euros, so it takes two rates.
    for (symbol, window) in [(E, true), (E, false), ("USDJPY", false)] {
        let quiet = Duration::from_secs(4);
        let tick_every = Duration::from_millis(50);
        let sim = Server::start(Config { quiet, tick_every, ..Config::demo(1000, "simulation") }).await.unwrap();
        sim.foreign_position(symbol, false, 0.02);
        let simulator = Some(Simulator { server: "Sim-Demo".into(), address: sim.addr() });
        let app = App::new(Options { simulator, ..Options::default() }).unwrap();
        let login = || app.login("Sim-Demo", 1000, String::from("simulation").into());
        if let Err(Error::Certificate(c)) = login().await {
            app.trust("Sim-Demo", &c.sha256).unwrap();
            login().await.unwrap();
        }
        let a = app.accounts().await.unwrap()[0].account_id.clone();
        let stream = window.then(|| app.open_stream());
        let value = || app.standing(&a).and_then(|s| s.portfolio.positions.first()?.unit_value);
        let start = Instant::now();
        while app.quote(&a, symbol).await.is_err() {
            // Until then nothing is made up.
            assert_eq!((value(), app.standing(&a).and_then(|s| s.equity)), (None, None));
            assert!(start.elapsed() < Duration::from_secs(20));
            sleep(Duration::from_millis(10)).await;
        }
        let priced = Instant::now();
        while value().is_none() || app.standing(&a).is_none_or(|s| s.equity.is_none()) {
            assert!(priced.elapsed() < Duration::from_millis(500), "{symbol} {window}: {:?}", app.standing(&a));
            sleep(Duration::from_millis(10)).await;
        }
        if let Some(stream) = stream {
            let shown = async {
                while !stream.next().await.portfolio.is_some_and(|p| p.positions.iter().any(|h| h.unit_value.is_some()))
                {
                }
            };
            tokio::time::timeout(Duration::from_secs(1), shown).await.expect("the window hears of it");
        }
    }
}
