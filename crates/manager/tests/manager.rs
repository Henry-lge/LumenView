//! Plans against the simulator, with what goes wrong in reality.

use std::path::Path;
use std::time::Duration;

use lumenview_api::{Actor, Core, ErrorCode, OrderKind, OrderRequest, Side};
use lumenview_core::{App, Error, Options, Simulator};
use lumenview_manager::{BreakEven, Goal, Manager, Paused, Plan, Problem, Progress, Rules, Trail};
use mt5_sim::{Config, Open, Server, Trading, stops};
use tempfile::TempDir;
use tokio::time::{Instant, sleep};

const SERVER: &str = "Simulation-Demo";

struct Setup {
    app: App,
    sim: Server,
    dir: TempDir,
    a: String,
    manager: Manager,
}

async fn start(sim: &Server, dir: &Path) -> (App, String, Manager) {
    let simulator = Some(Simulator { server: SERVER.into(), address: sim.addr() });
    let options = Options { config_dir: Some(dir.into()), simulator, ..Options::default() };
    let app = loop {
        match App::new(options.clone()) {
            Err(Error::Running) => sleep(Duration::from_millis(50)).await,
            app => break app.unwrap(),
        }
    };
    let manager = Manager::start(&app, Some(dir)).unwrap();
    let login = || app.login(SERVER, 1000, String::from("simulation").into());
    if let Err(Error::Certificate(c)) = login().await {
        app.trust(SERVER, &c.sha256).unwrap();
        login().await.unwrap();
    }
    let a = app.accounts().await.unwrap()[0].account_id.clone();
    (app, a, manager)
}

async fn setup() -> Setup {
    with(Config { tick_every: Duration::from_millis(50), ..Config::demo(1000, "simulation") }).await
}

async fn with(config: Config) -> Setup {
    let sim = Server::start(config).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    sim.set_price("EURUSD", 1.1, 1.1001);
    let (app, a, manager) = start(&sim, dir.path()).await;
    Setup { app, sim, dir, a, manager }
}

/// Waits until something holds, and tells what was there instead.
async fn until<T: std::fmt::Debug>(what: &str, get: impl Fn() -> T, ok: impl Fn(&T) -> bool) -> T {
    let start = Instant::now();
    loop {
        let now = get();
        if ok(&now) {
            return now;
        }
        assert!(start.elapsed() < Duration::from_secs(40), "{what}: {now:?}");
        sleep(Duration::from_millis(50)).await;
    }
}

impl Setup {
    async fn order(&self, id: &str, kind: OrderKind, price: Option<f64>, volume: f64, sl: Option<f64>) -> String {
        let order = OrderRequest {
            client_order_id: id.into(),
            symbol: "EURUSD".into(),
            side: Side::Buy,
            kind,
            volume,
            price,
            stop_limit_price: None,
            sl,
            tp: Some(1.2),
            max_deviation_points: None,
            comment: None,
        };
        self.app.place_order(&self.a, &Actor::User, order).await.unwrap().ticket.unwrap()
    }

    /// The manager needs a moment to hear of a new position.
    async fn set(&self, ticket: &str, rules: Rules) {
        let start = Instant::now();
        while let Err(e) = self.manager.set(&self.a, ticket, rules.clone()).await {
            assert!(start.elapsed() < Duration::from_secs(10), "{e:?}");
            sleep(Duration::from_millis(50)).await;
        }
    }

    fn position(&self, ticket: &str) -> Option<Open> {
        self.sim.open().0.into_iter().find(|p| p.ticket.to_string() == ticket)
    }

    async fn stop_at(&self, ticket: &str, sl: f64) {
        until("stop loss", || self.position(ticket).map(|p| p.sl), |now| now.is_some_and(|x| (x - sl).abs() < 1e-9))
            .await;
    }

    async fn plan(&self, what: &str, ok: impl Fn(&Plan) -> bool) -> Plan {
        let view = self.manager.view();
        until(what, || view.borrow().plans.first().cloned(), |p| p.as_ref().is_some_and(&ok)).await.unwrap()
    }
}

fn trail(distance: f64) -> Rules {
    Rules { trail: Some(Trail { distance, from: 0.0, step: 0.0 }), ..Rules::default() }
}

fn goals(all: &[(f64, f64)]) -> Vec<Goal> {
    all.iter().map(|(price, percent)| Goal { price: *price, percent: *percent }).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_follows_and_keeps_the_take_profit() {
    let s = setup().await;
    let t = s.order("1", OrderKind::Market, None, 0.1, Some(1.09)).await;
    s.set(&t, trail(0.001)).await;
    // The opening price is the ask, so the position begins with a loss.
    s.sim.set_price("EURUSD", 1.102, 1.1021);
    s.stop_at(&t, 1.101).await;
    s.sim.set_price("EURUSD", 1.1015, 1.1016);
    sleep(Duration::from_secs(1)).await;
    s.sim.set_price("EURUSD", 1.103, 1.1031);
    s.stop_at(&t, 1.102).await;
    assert_eq!(s.position(&t).unwrap().tp, 1.2);
    // The market takes it out, and the plan ends with it.
    s.sim.set_price("EURUSD", 1.1, 1.1001);
    until("closed", || s.position(&t), Option::is_none).await;
    let view = s.manager.view();
    until("no plan", || view.borrow().plans.len(), |n| *n == 0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_come_at_most_every_ten_seconds() {
    let s = setup().await;
    let t = s.order("1", OrderKind::Market, None, 0.1, None).await;
    s.set(&t, trail(0.001)).await;
    let before = s.sim.trades().len();
    let begin = Instant::now();
    let mut bid = 1.102;
    while begin.elapsed() < Duration::from_secs(8) {
        bid += 0.0001;
        s.sim.set_price("EURUSD", bid, bid + 0.0001);
        sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(s.sim.trades().len() - before, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn parts_close_once_and_break_even_follows() {
    parts_close(setup().await).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn parts_close_on_a_real_account() {
    parts_close(with(Config { account_kind: 0, ..Config::like_broker(1000, "simulation") }).await).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn parts_close_as_measured_at_a_broker() {
    parts_close(with(Config::like_broker(1000, "simulation")).await).await;
}

async fn parts_close(s: Setup) {
    let t = s.order("1", OrderKind::Market, None, 0.1, Some(1.09)).await;
    let rules = Rules {
        break_even: Some(BreakEven { at: None, after_target: true, plus: 0.0001 }),
        targets: goals(&[(1.102, 50.0), (1.104, 30.0)]),
        ..Rules::default()
    };
    s.set(&t, rules).await;
    // With slippage the entry is not the price asked for.
    let stop = s.position(&t).unwrap().price + 0.0001;
    s.sim.set_price("EURUSD", 1.1025, 1.1026);
    until("half", || s.position(&t).unwrap().lots, |l| (l - 0.05).abs() < 1e-9).await;
    s.plan("noted", |p| p.progress[0] == Progress::Done { lots: 0.05 }).await;
    s.stop_at(&t, stop).await;
    s.sim.set_price("EURUSD", 1.1045, 1.1046);
    until("rest", || s.position(&t).unwrap().lots, |l| (l - 0.02).abs() < 1e-9).await;
    sleep(Duration::from_secs(12)).await;
    let rest = s.position(&t).unwrap();
    assert!((rest.lots - 0.02).abs() < 1e-9);
    assert!((rest.sl - stop).abs() < 1e-9 && rest.tp == 1.2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rest_with_another_ticket_is_left_alone() {
    let s = setup().await;
    s.sim.set_trading(Trading { part_gets_new_ticket: true, ..Trading::default() });
    let t = s.order("1", OrderKind::Market, None, 0.1, Some(1.09)).await;
    s.set(&t, Rules { targets: goals(&[(1.102, 50.0), (1.104, 30.0)]), ..Rules::default() }).await;
    s.sim.set_price("EURUSD", 1.1045, 1.1046);
    until("half", || s.position(&t), Option::is_none).await;
    let sent = s.sim.trades().len();
    sleep(Duration::from_secs(12)).await;
    let rest = s.sim.open().0;
    assert_eq!((rest.len(), rest[0].sl, s.sim.trades().len()), (1, 1.09, sent));
    assert!((rest[0].lots - 0.05).abs() < 1e-9);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_with_a_lost_answer_is_not_closed_again() {
    let s = setup().await;
    let t = s.order("1", OrderKind::Market, None, 0.1, Some(1.09)).await;
    s.set(&t, Rules { targets: goals(&[(1.102, 30.0), (1.15, 30.0)]), ..Rules::default() }).await;
    s.sim.set_trading(Trading { drop_on_trade: true, ..Trading::default() });
    s.sim.set_price("EURUSD", 1.1025, 1.1026);
    until("part", || s.position(&t).unwrap().lots, |l| (l - 0.07).abs() < 1e-9).await;
    s.sim.set_trading(Trading::default());
    // The volume tells that it was executed.
    let plan = s.plan("settled", |p| p.progress[0] == Progress::Done { lots: 0.03 } && p.paused.is_none()).await;
    assert_eq!(plan.progress[1], Progress::Waiting);
    sleep(Duration::from_secs(12)).await;
    assert!((s.position(&t).unwrap().lots - 0.07).abs() < 1e-9);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_that_got_lost_waits_for_the_user() {
    let s = setup().await;
    let t = s.order("1", OrderKind::Market, None, 0.1, Some(1.09)).await;
    s.set(&t, Rules { targets: goals(&[(1.102, 30.0)]), ..Rules::default() }).await;
    s.sim.set_trading(Trading { lose_orders: true, ..Trading::default() });
    s.sim.set_price("EURUSD", 1.1025, 1.1026);
    s.plan("paused", |p| p.paused == Some(Paused::Unclear)).await;
    s.sim.set_trading(Trading::default());
    sleep(Duration::from_secs(12)).await;
    assert!((s.position(&t).unwrap().lots - 0.1).abs() < 1e-9, "nothing goes out by itself");
    // The core still looks for it. A yes now would count for later, unseen.
    assert_eq!(s.manager.resume(&s.a, &t).unwrap_err().code, ErrorCode::NotSent);
    let start = Instant::now();
    while s.manager.resume(&s.a, &t).is_err() {
        assert!(start.elapsed() < Duration::from_secs(60));
        sleep(Duration::from_millis(100)).await;
    }
    until("part", || s.position(&t).unwrap().lots, |l| (l - 0.07).abs() < 1e-9).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_else_who_moves_the_stop_pauses_the_plan() {
    let s = setup().await;
    let t = s.order("1", OrderKind::Market, None, 0.1, Some(1.09)).await;
    s.set(&t, trail(0.005)).await;
    s.sim.foreign_order(&stops("EURUSD", t.parse().unwrap(), 1.0985, 1.2));
    s.plan("paused", |p| p.paused == Some(Paused::Changed)).await;
    s.sim.set_price("EURUSD", 1.11, 1.1101);
    sleep(Duration::from_secs(2)).await;
    assert_eq!(s.position(&t).unwrap().sl, 1.0985);
    s.manager.resume(&s.a, &t).unwrap();
    s.stop_at(&t, 1.105).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn plans_survive_a_restart_and_wait_for_their_order() {
    let s = setup().await;
    let t = s.order("1", OrderKind::Limit, Some(1.095), 0.1, Some(1.09)).await;
    s.set(
        &t,
        Rules { break_even: Some(BreakEven { at: Some(0.002), after_target: false, plus: 0.0 }), ..Rules::default() },
    )
    .await;
    let Setup { app, sim, dir, manager, .. } = s;
    app.logout();
    drop((manager, app));
    let (app, a, manager) = start(&sim, dir.path()).await;
    let s = Setup { app, sim, dir, a, manager };
    s.plan("back", |p| p.volume.is_none() && p.paused.is_none()).await;
    s.sim.set_price("EURUSD", 1.0949, 1.095);
    until("filled", || s.position(&t), Option::is_some).await;
    s.plan("position", |p| p.volume == Some(0.1)).await;
    s.sim.set_price("EURUSD", 1.0975, 1.0976);
    let open = s.position(&t).unwrap().price;
    s.stop_at(&t, open).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broker_that_refuses_ends_it() {
    let s = setup().await;
    let t = s.order("1", OrderKind::Market, None, 0.1, Some(1.09)).await;
    s.set(&t, trail(0.001)).await;
    s.sim.set_trading(Trading { refuse: Some(10_016), ..Trading::default() });
    s.sim.set_price("EURUSD", 1.102, 1.1021);
    s.plan("paused", |p| p.paused == Some(Paused::Refused { retcode: Some(10_016) })).await;
    s.manager.remove(&s.a, &t).unwrap();
    assert!(s.manager.view().borrow().plans.is_empty());
    let missing = s.manager.set(&s.a, "1", trail(0.001)).await.unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_symbol_without_an_answer_holds_up_no_other() {
    let s = setup().await;
    s.sim.set_price("GBPUSD", 1.3, 1.3001);
    let t = s.order("1", OrderKind::Market, None, 0.1, Some(1.09)).await;
    let other = s.sim.foreign_position("GBPUSD", true, 0.1).to_string();
    s.set(&t, trail(0.001)).await;
    s.set(&other, trail(0.001)).await;
    let Setup { app, sim, dir, manager, .. } = s;
    app.logout();
    drop((manager, app));
    // After a restart the details have to be asked for again.
    sim.set_trading(Trading { no_details: Some("GBPUSD".into()), ..Trading::default() });
    let (app, a, manager) = start(&sim, dir.path()).await;
    let s = Setup { app, sim, dir, a, manager };
    until("both", || s.manager.view().borrow().plans.len(), |n| *n == 2).await;
    sleep(Duration::from_secs(3)).await;
    s.sim.set_price("EURUSD", 1.102, 1.1021);
    let begin = Instant::now();
    s.stop_at(&t, 1.101).await;
    assert!(begin.elapsed() < Duration::from_secs(3), "{:?}", begin.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_file_and_a_part_under_way_are_told_after_a_restart() {
    let s = setup().await;
    let t = s.order("1", OrderKind::Market, None, 0.1, Some(1.09)).await;
    s.set(&t, Rules { targets: goals(&[(1.102, 30.0)]), ..Rules::default() }).await;
    let Setup { app, sim, dir, a, manager } = s;
    app.logout();
    drop((manager, app));
    let path = dir.path().join("plans.json");
    let mut plans: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    plans[&a][0]["progress"][0] = serde_json::json!({"is": "sending", "before": 0.1, "lots": 0.03});
    std::fs::write(&path, plans.to_string()).unwrap();
    let (app, a, manager) = start(&sim, dir.path()).await;
    let s = Setup { app, sim, dir, a, manager };
    s.plan("asks", |p| p.paused == Some(Paused::Unclear)).await;
    assert_eq!(s.manager.view().borrow().problem, None);

    let Setup { app, sim, dir, manager, .. } = s;
    app.logout();
    drop((manager, app));
    std::fs::write(&path, "{").unwrap();
    let (_app, _, manager) = start(&sim, dir.path()).await;
    until("told", || manager.view().borrow().problem, |p| *p == Some(Problem::Damaged)).await;
}
