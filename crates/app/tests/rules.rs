//! The rules of an account at a simulated broker.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lumenview::calendar::Calendar;
use lumenview::rules::{RuleBook, View};
use lumenview_api::{Actor, Core, ErrorCode, OrderKind, OrderRequest, OrderStatus, Side};
use lumenview_core::{App, Error, Options, Simulator};
use lumenview_prop::*;
use mt5_sim::{Config, Garbled, Server as Broker, Trading};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};

const BROKER: &str = "Simulation-Demo";
const USER: Actor = Actor::User;

struct Setup {
    app: App,
    book: RuleBook,
    broker: Broker,
    dir: TempDir,
    a: String,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

async fn start(broker: &Broker, dir: &Path) -> (App, RuleBook, String) {
    let simulator = Some(Simulator { server: BROKER.into(), address: broker.addr() });
    let options = Options { config_dir: Some(dir.into()), simulator, ..Options::default() };
    let mut app = App::new(options.clone());
    while let Err(Error::Running) = app {
        sleep(Duration::from_millis(50)).await;
        app = App::new(options.clone());
    }
    let app = app.unwrap();
    let book = RuleBook::start(&app);
    let login = || app.login(BROKER, 1000, String::from("simulation").into());
    if let Err(Error::Certificate(c)) = login().await {
        app.trust(BROKER, &c.sha256).unwrap();
        login().await.unwrap();
    }
    let a = app.accounts().await.unwrap()[0].account_id.clone();
    (app, book, a)
}

async fn setup() -> Setup {
    setup_with(Config::demo(1000, "simulation")).await
}

async fn setup_with(config: Config) -> Setup {
    let config = Config { tick_every: Duration::from_millis(50), ..config };
    let broker = Broker::start(config).await.unwrap();
    broker.set_price("EURUSD", 1.1, 1.1001);
    let dir = tempfile::tempdir().unwrap();
    let (app, book, a) = start(&broker, dir.path()).await;
    let s = Setup { app, book, broker, dir, a };
    s.view("the login", |v| v.account_id.is_some()).await;
    s
}

async fn restart(s: Setup) -> Setup {
    let Setup { app, book, broker, dir, .. } = s;
    app.logout();
    drop((app, book));
    let (app, book, a) = start(&broker, dir.path()).await;
    Setup { app, book, broker, dir, a }
}

fn order(id: &str, volume: f64, sl: Option<f64>) -> OrderRequest {
    OrderRequest {
        client_order_id: id.into(),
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

impl Setup {
    async fn balance(&self) -> f64 {
        self.app.account(&self.a).await.unwrap().balance.unwrap()
    }

    /// No rule but those of the test.
    async fn profile(&self) -> Profile {
        Profile {
            name: "Test".into(),
            start_balance: self.balance().await,
            since: now(),
            reset: Reset { minutes: 0, zone: Zone::Utc },
            daily: None,
            max: None,
            target: None,
            trading_days: None,
            gain_days: None,
            best_day: None,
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

    async fn view(&self, what: &str, ok: impl Fn(&View) -> bool) -> View {
        let mut view = self.book.view();
        let found = timeout(Duration::from_secs(25), view.wait_for(|v| ok(v))).await.map(|v| v.unwrap().clone());
        found.unwrap_or_else(|_| panic!("never {what}: {:?}", self.book.view().borrow()))
    }

    async fn refused(&self, order: OrderRequest) -> ErrorCode {
        self.app.place_order(&self.a, &USER, order).await.unwrap_err().code
    }

    async fn filled(&self, order: OrderRequest) -> String {
        let done = self.app.place_order(&self.a, &USER, order).await.unwrap();
        assert_eq!(done.status, OrderStatus::Filled, "{done:?}");
        done.ticket.unwrap()
    }
}

fn money(value: f64) -> Amount {
    Amount { value, percent: false }
}

#[tokio::test]
async fn lots_and_missing_stops() {
    let s = setup().await;
    // Without rules nothing is checked.
    let first = s.filled(order("0", 0.01, None)).await;
    s.app.close(&s.a, &USER, &first, None).await.unwrap();

    let lots = Lots { per_order: Some(0.03), per_symbol: None, total: Some(0.04) };
    s.book.set(&s.a, Profile { lots, ..s.profile().await }).unwrap();
    s.view("a status", |v| v.status.is_some()).await;
    assert_eq!(s.refused(order("1", 0.04, None)).await, ErrorCode::RuleBroken);
    s.filled(order("2", 0.03, None)).await;
    // Right after the first one, before the list has settled.
    assert_eq!(s.refused(order("3", 0.02, None)).await, ErrorCode::RuleBroken);
    s.filled(order("4", 0.01, None)).await;
    assert_eq!(s.broker.trades().len(), 4);

    // A limit for losses alone asks for no stop loss, only the rule of its own does.
    let daily = Some(Daily { limit: money(50.0), base: Base::Balance });
    s.book.set(&s.a, Profile { daily, ..s.profile().await }).unwrap();
    s.view("a status", |v| v.status.as_ref().is_some_and(|s| s.daily.is_some())).await;
    s.filled(order("free", 0.01, None)).await;
    s.book.set(&s.a, Profile { daily, require_stop: true, ..s.profile().await }).unwrap();
    s.view("a status", |v| v.status.as_ref().is_some_and(|s| s.daily.is_some())).await;
    assert_eq!(s.refused(order("5", 0.01, None)).await, ErrorCode::RuleBroken);
    // 100 pips with 0.1 lots are 100, more than is left.
    assert_eq!(s.refused(order("6", 0.1, Some(1.09))).await, ErrorCode::RuleBroken);
    s.filled(order("6", 0.01, Some(1.095))).await;
    let verdict = s.book.preview(&s.a, &order("7", 0.1, Some(1.09))).await.unwrap().unwrap();
    assert!(verdict.refused && verdict.unlimited && verdict.problems == [Problem::DailyLoss], "{verdict:?}");
    let log = s.book.read(&s.a).log;
    let refused = |e: &&Event| matches!(&e.what, What::Refused { problems, .. } if !problems.is_empty());
    assert_eq!(log.iter().filter(refused).count(), 4, "{log:?}");
}

#[tokio::test]
async fn a_broken_limit_locks_until_it_is_over() {
    let s = setup().await;
    let daily = Some(Daily { limit: money(20.0), base: Base::Higher });
    let strict = Profile { daily, ..s.profile().await };
    s.book.set(&s.a, strict.clone()).unwrap();
    let v = s.view("the limit", |v| v.status.as_ref().is_some_and(|s| s.daily.is_some())).await;
    assert_eq!(v.status.unwrap().daily.unwrap().level, Level::Fine);
    let ticket = s.filled(order("1", 0.1, Some(1.0981))).await;
    // More than 17 of 20 are gone, the spread included, then all of them.
    s.broker.set_price("EURUSD", 1.0982, 1.0983);
    s.view("a warning", |v| {
        v.noted.is_some() && v.status.as_ref().is_some_and(|s| s.daily.as_ref().unwrap().level != Level::Fine)
    })
    .await;
    s.broker.set_price("EURUSD", 1.09, 1.0901);
    let v = s.view("a lock", |v| v.status.as_ref().is_some_and(|s| s.locked.is_some())).await;
    let status = v.status.unwrap();
    assert_eq!((status.locked, status.locked_until), (Some(Limit::Daily), Some(status.next_reset)));
    // The stop loss was reached, and its loss is in the balance.
    let start = strict.start_balance;
    let gone = |v: &View| v.status.as_ref().is_some_and(|s| s.equity == Some(s.balance) && s.balance < start - 80.0);
    let status = s.view("the loss", gone).await.status.unwrap();
    assert_eq!((status.locked, status.mismatch), (Some(Limit::Daily), None));

    let sent = s.broker.trades().len();
    assert_eq!(s.refused(order("2", 0.01, Some(1.08))).await, ErrorCode::RuleBroken);
    // Looser rules, none at all or impatience change nothing.
    let loose = Profile { daily: Some(Daily { limit: money(5000.0), base: Base::Higher }), ..strict };
    s.book.set(&s.a, loose.clone()).unwrap();
    assert_eq!(s.book.remove(&s.a).unwrap_err().code, ErrorCode::RuleBroken);
    assert_eq!(s.book.lift(&s.a).unwrap_err().code, ErrorCode::RuleBroken);
    s.book.set(&s.a, Profile { lock: false, daily: None, ..loose }).unwrap();
    assert_eq!(s.refused(order("2", 0.01, Some(1.08))).await, ErrorCode::RuleBroken);

    let s = restart(s).await;
    assert_eq!(s.refused(order("2", 0.01, Some(1.08))).await, ErrorCode::RuleBroken);
    s.view("a status", |v| v.status.is_some()).await;
    assert!(s.book.all()[0].status.is_some());
    assert_eq!(s.book.all()[0].locked, Some(Limit::Daily));
    assert_eq!(s.broker.trades().len(), sent);
    // What is open can always be ended.
    if s.app.positions(&s.a).await.unwrap().iter().any(|p| p.ticket == ticket) {
        s.app.close(&s.a, &USER, &ticket, None).await.unwrap();
    }
    s.book.restart(&s.a, s.balance().await).unwrap();
    s.filled(order("2", 0.01, Some(1.08))).await;
}

/// What the server does not tell is no 0: a lock stays, and without a lock
/// nothing new is sent either.
#[tokio::test]
async fn an_invalid_balance_opens_no_lock() {
    let s = setup().await;
    let daily = Some(Daily { limit: money(20.0), base: Base::Higher });
    s.book.set(&s.a, Profile { daily, ..s.profile().await }).unwrap();
    s.view("the limit", |v| v.status.as_ref().is_some_and(|s| s.daily.is_some())).await;
    let unknown = async |s: &Setup| {
        s.app.reconnect().unwrap();
        let doubted = async {
            while s.app.accounts().await.unwrap()[0].balance.is_some() || s.app.standing(&s.a).is_some() {
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(Duration::from_secs(20), doubted).await.expect("the balance is still taken for valid");
    };
    s.broker.garble(Some(Garbled::Balance));
    unknown(&s).await;
    assert!(s.book.read(&s.a).status.is_none_or(|x| x.locked.is_none()));
    assert_eq!(s.refused(order("0", 0.01, Some(1.08))).await, ErrorCode::Unconfirmed);
    s.broker.garble(None);
    s.app.reconnect().unwrap();
    let again = async {
        while s.book.preview(&s.a, &order("0", 0.01, Some(1.08))).await.is_err() {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(Duration::from_secs(20), again).await.expect("the balance is back");

    // The position of another program loses, so no stop loss is reached.
    let ticket = s.filled(order("1", 0.01, Some(1.0981))).await;
    s.broker.foreign_position("EURUSD", false, 0.5);
    s.broker.set_price("EURUSD", 1.099, 1.0991);
    s.view("a lock", |v| v.status.as_ref().is_some_and(|s| s.locked.is_some())).await;
    let sent = s.broker.trades().len();
    for what in [Garbled::Balance, Garbled::Swap] {
        s.broker.garble(Some(what));
        s.app.reconnect().unwrap();
        // Longer than the rules bear with a short gap.
        sleep(Duration::from_secs(5)).await;
        assert!(s.app.standing(&s.a).is_none_or(|x| x.equity.is_none()), "{what:?}");
        assert_eq!(s.book.all()[0].locked, Some(Limit::Daily), "{what:?}");
        let code = s.refused(order("2", 0.01, Some(1.08))).await;
        assert!(matches!(code, ErrorCode::Unconfirmed | ErrorCode::RuleBroken | ErrorCode::RulesUnknown), "{code:?}");
        assert_eq!(s.broker.trades().len(), sent, "{what:?}");
    }
    s.app.close(&s.a, &USER, &ticket, None).await.unwrap();
}

#[tokio::test]
async fn a_damaged_file_opens_nothing() {
    let s = setup().await;
    s.book.set(&s.a, s.profile().await).unwrap();
    s.app.remember_account("Other-Demo", 2000).unwrap();
    let known = s.app.known_accounts().into_iter().map(|k| k.id);
    let other = known.into_iter().find(|id| *id != s.a).unwrap();
    // Nobody knows this one but the file.
    let named = "0123456789abcdef0123456789abcdef";
    let damaged = format!("{{\"{named}\": {{");
    let path = s.dir.path().join("rules.json");
    let s = {
        let Setup { app, book, broker, dir, .. } = s;
        app.logout();
        drop((app, book));
        std::fs::write(&path, &damaged).unwrap();
        let (app, book, a) = start(&broker, dir.path()).await;
        Setup { app, book, broker, dir, a }
    };
    assert!(s.book.read(&s.a).unreadable);
    assert_eq!(s.refused(order("1", 0.01, None)).await, ErrorCode::RulesUnknown);
    assert_eq!(std::fs::read(&path).unwrap(), damaged.as_bytes(), "it is kept as it is");
    s.view("the login", |v| v.account_id.is_some()).await;
    s.book.remove(&s.a).unwrap();
    s.filled(order("1", 0.01, None)).await;
    assert_eq!(std::fs::read(s.dir.path().join("rules.damaged.json")).unwrap(), damaged.as_bytes());
    // What is decided for one account is not decided for the others.
    let s = restart(s).await;
    let lost = |a: &str| s.book.read(a).unreadable;
    assert_eq!((lost(&s.a), lost(&other), lost(named)), (false, true, true));
    let unknown = s.book.preview(&other, &order("2", 0.01, None)).await.unwrap_err();
    assert_eq!(unknown.code, ErrorCode::RulesUnknown);
    s.book.remove(&other).unwrap();
    assert!(!lost(&other) && lost(named));
}

/// After a new connection the old prices of open positions tell nothing.
#[tokio::test]
async fn old_prices_do_not_count() {
    let s = setup_with(Config { quiet: Duration::from_secs(4), ..Config::demo(1000, "simulation") }).await;
    let daily = Some(Daily { limit: money(50.0), base: Base::Balance });
    s.book.set(&s.a, Profile { daily, ..s.profile().await }).unwrap();
    let small = |id| order(id, 0.01, Some(1.095));
    let known = async || {
        while s.book.preview(&s.a, &small("0")).await.is_err() {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(Duration::from_secs(20), known()).await.unwrap();
    s.filled(small("1")).await;
    s.broker.drop_connections();
    let old = async {
        while s.app.standing(&s.a).is_none_or(|x| x.fresh || x.portfolio.positions.is_empty()) {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(20), old).await.expect("the position is there before its price");
    assert_eq!(s.book.preview(&s.a, &small("2")).await.unwrap_err().code, ErrorCode::RulesUnknown);
    timeout(Duration::from_secs(20), known()).await.unwrap();
    s.filled(small("2")).await;
}

/// Without a calendar a rule about news cannot be kept.
#[tokio::test]
async fn what_is_not_known_is_not_allowed() {
    let s = setup().await;
    s.book.set_calendar(Calendar::open(None, Some("http://127.0.0.1:9/".into())));
    let profile = Profile { news: Some(5), ..s.profile().await };
    s.book.set(&s.a, profile.clone()).unwrap();
    assert_eq!(s.refused(order("1", 0.01, None)).await, ErrorCode::RulesUnknown);
    // Only shown, not enforced.
    s.book.set(&s.a, Profile { lock: false, ..profile }).unwrap();
    s.filled(order("1", 0.01, None)).await;

    let bad = Profile { start_balance: 0.0, ..s.profile().await };
    assert_eq!(s.book.set(&s.a, bad).unwrap_err().code, ErrorCode::InvalidArgument);
    assert_eq!(s.book.set("other", s.profile().await).unwrap_err().code, ErrorCode::NotFound);
}

/// An answer that is late must not make the balance look wrong.
#[tokio::test]
async fn trades_do_not_look_like_deposits() {
    let s = setup().await;
    let max = Some(Max { limit: money(1000.0), follows: Follows::Equity, stops_at_start: false });
    s.book.set(&s.a, Profile { max, ..s.profile().await }).unwrap();
    s.view("a status", |v| v.status.is_some()).await;
    s.broker.set_trading(Trading { late: Duration::from_millis(200), ..Trading::default() });
    let ticket = s.filled(order("1", 0.1, Some(1.05))).await;
    s.broker.set_price("EURUSD", 1.105, 1.1051);
    s.app.close(&s.a, &USER, &ticket, None).await.unwrap();
    let won = |v: &View| {
        v.status.as_ref().is_some_and(|x| {
            x.equity == Some(x.balance)
                && x.max.as_ref().unwrap().from > 1.0 + x.max.as_ref().unwrap().floor
                && x.balance > 0.0
        })
    };
    s.view("the new high", won).await;
    let status = s.book.read(&s.a).status.unwrap();
    assert_eq!((status.mismatch, status.locked), (None, None));
    let max = status.max.unwrap();
    assert!(!max.approximate && max.from >= status.balance - 0.01, "{max:?}");
}
