use std::fs;
use std::path::Path;
use std::time::Duration;

use lumenview_api::{self as api, Core, ErrorCode};
use lumenview_core::Timeframe;
use lumenview_core::{App, Batch, CertificateNotice, EnvLogin, Error, Options, Phase, Simulator, Stream};
use mt5_sim::wire::DealRecord;
use mt5_sim::{Config, Server, units};

const SERVER: &str = "Simulation-Demo";
const LOGIN: u64 = 987_654_321;
const PASSWORD: &str = "geheim-im-test";

struct Setup {
    app: App,
    sim: Server,
    dir: tempfile::TempDir,
}

fn app(sim: &Server, dir: &Path) -> App {
    App::new(Options {
        config_dir: Some(dir.into()),
        simulator: Some(Simulator { server: SERVER.into(), address: sim.addr() }),
        sync_interval: Duration::from_millis(200),
        ..Options::default()
    })
    .unwrap()
}

async fn setup() -> Setup {
    let config = Config { tick_every: Duration::from_millis(50), ..Config::demo(LOGIN, PASSWORD) };
    let sim = Server::start(config).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    Setup { app: app(&sim, dir.path()), sim, dir }
}

async fn try_login(app: &App, password: &str) -> Result<(), Error> {
    app.login(SERVER, LOGIN, password.to_owned().into()).await
}

async fn unconfirmed(app: &App) -> CertificateNotice {
    match try_login(app, PASSWORD).await {
        Err(Error::Certificate(c)) => *c,
        other => panic!("{other:?}"),
    }
}

async fn login(app: &App) {
    let cert = unconfirmed(app).await;
    app.trust(SERVER, &cert.sha256).unwrap();
    try_login(app, PASSWORD).await.unwrap();
}

async fn wait_for(stream: &Stream, what: &str, mut ok: impl FnMut(&Batch) -> bool) {
    let found = async { while !ok(&stream.next().await) {} };
    tokio::time::timeout(Duration::from_secs(30), found).await.unwrap_or_else(|_| panic!("no {what}"));
}

fn phase(b: &Batch, phase: Phase) -> bool {
    b.state.as_ref().is_some_and(|s| s.phase == phase)
}

#[tokio::test]
async fn certificates_must_be_confirmed() {
    let Setup { app, sim, dir: _dir } = setup().await;
    let first = unconfirmed(&app).await;
    assert_eq!((first.changed, first.sha256.len(), &first.address), (false, 64, &sim.addr()));
    assert!(app.trust(SERVER, &"0".repeat(64)).is_err(), "was not shown");
    assert!(app.trust(SERVER, &first.sha256).is_err(), "a wrong answer ends the question");
    let again = unconfirmed(&app).await;
    app.trust(SERVER, &again.sha256).unwrap();
    assert_eq!(sim.logins(), 0, "the password was sent before the confirmation");
    try_login(&app, PASSWORD).await.unwrap();

    // The certificate changes while connected: reconnecting must stop.
    let stream = app.open_stream();
    sim.new_certificate();
    sim.drop_connections();
    wait_for(&stream, "failure", |b| phase(b, Phase::Failed) && b.state.as_ref().unwrap().error == Some("certificate"))
        .await;
    app.logout();
    assert!(unconfirmed(&app).await.changed);
    assert_eq!(sim.logins(), 1);
}

#[tokio::test]
async fn a_wrong_password_is_tried_once() {
    let Setup { app, sim, dir: _dir } = setup().await;
    login(&app).await;
    assert_eq!(try_login(&app, PASSWORD).await.unwrap_err().code(), "busy");
    app.logout();
    assert_eq!(try_login(&app, "falsch").await.unwrap_err().code(), "auth");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(sim.logins(), 2);
    assert_eq!((app.state().phase, app.state().error), (Phase::LoggedOut, Some("auth")));
}

#[tokio::test]
async fn quotes_chart_and_reconnect() {
    let Setup { app, sim, dir } = setup().await;
    let stream = app.open_stream();
    login(&app).await;
    wait_for(&stream, "quote", |b| {
        b.quotes.iter().any(|q| &*q.symbol == "GBPUSD" && q.bid > 0.0 && q.ask > q.bid && q.digits == 5)
    })
    .await;

    let bars = app.history("#AAPL.US", Timeframe::M1, 0, 300).await.unwrap();
    assert_eq!(bars.len(), 300);
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
    assert!(bars[299].time - now > 2 * 3600 - 120, "the newest candle follows the server's clock");

    assert!(stream.show_chart("nope", Timeframe::M1, false).is_err());
    stream.show_chart("#AAPL.US", Timeframe::M1, false).unwrap();
    let chart = |b: &Batch| b.chart.as_ref().is_some_and(|c| &*c.symbol == "#AAPL.US" && c.timeframe == "M1");
    wait_for(&stream, "candles", chart).await;
    wait_for(&stream, "clock", |_| app.state().clock_offset == Some(7200)).await;

    sim.refuse(true);
    sim.drop_connections();
    wait_for(&stream, "outage", |b| phase(b, Phase::Reconnecting)).await;
    sim.refuse(false);
    wait_for(&stream, "return", |b| phase(b, Phase::Online)).await;
    wait_for(&stream, "candles after the return", chart).await;

    app.set_watchlist(vec!["XAUUSD".into(), "TEST001".into()]).unwrap();
    for bad in [vec!["does not exist".into()], vec!["XAUUSD".into(); 2]] {
        assert_eq!(app.set_watchlist(bad).unwrap_err().code(), "input");
    }
    let all = serde_json::json!({"lists": [{"name": "a"}]});
    app.set_watchlists(vec!["XAUUSD".into(), "TEST001".into()], Some(all.clone())).unwrap();
    assert!(app.set_watchlists(vec!["does not exist".into()], Some(serde_json::Value::Null)).is_err());
    app.set_watchlist(vec!["TEST001".into(), "XAUUSD".into()]).unwrap();
    assert_eq!(app.watchlists().unwrap(), Some(all));
    wait_for(&stream, "new symbol", |b| b.quotes.iter().any(|q| &*q.symbol == "TEST001")).await;
    wait_for(&stream, "chart next to a new watchlist", chart).await;
    assert!(sim.trades().is_empty());

    let raw = fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(raw.contains("TEST001") && !raw.contains(PASSWORD) && !raw.contains(&LOGIN.to_string()));
}

#[tokio::test]
async fn background_streams_get_only_their_chart() {
    let Setup { app, sim: _sim, dir: _dir } = setup().await;
    login(&app).await;
    let (shown, background) = (app.open_stream(), app.open_stream());
    shown.show_chart("EURUSD", Timeframe::H1, false).unwrap();
    background.show_chart("XAUUSD", Timeframe::M5, true).unwrap();
    assert_eq!((app.settings().symbol.as_str(), app.settings().timeframe.as_str()), ("EURUSD", "H1"));
    for _ in 0..5 {
        let b = background.next().await;
        assert!(b.state.is_none() && b.quotes.is_empty() && &*b.chart.unwrap().symbol == "XAUUSD");
    }
    // One stream ending does not stop another with the same chart.
    let same = app.open_stream();
    same.show_chart("EURUSD", Timeframe::H1, false).unwrap();
    drop(shown);
    wait_for(&same, "candles", |b| b.chart.is_some()).await;
    wait_for(&same, "more candles", |b| b.chart.is_some()).await;
}

fn env(password: &str) -> EnvLogin {
    EnvLogin {
        server: Some(SERVER.into()),
        login: Some(LOGIN),
        password: Some(password.to_owned().into()),
        open_permissions: false,
    }
}

#[tokio::test]
async fn env_login_asks_once_for_a_certificate() {
    let Setup { app: first, sim, dir } = setup().await;
    let stream = first.open_stream();
    first.login_from_env(env(PASSWORD));
    wait_for(&stream, "question", |b| b.state.as_ref().is_some_and(|s| s.certificate.is_some())).await;
    let state = first.state();
    assert_eq!((state.phase, state.error, state.from_env), (Phase::LoggedOut, Some("certificate"), true));
    let shown = serde_json::to_string(&state).unwrap();
    assert!(!shown.contains(PASSWORD) && !shown.contains(&LOGIN.to_string()));
    assert_eq!(sim.logins(), 0);
    first.trust(SERVER, &state.certificate.unwrap().sha256).unwrap();
    first.resume_env_login().await.unwrap();
    assert_eq!((first.state().phase, first.state().from_env), (Phase::Online, true));
    assert!(first.state().certificate.is_none());

    // After logging out nothing is left to log in with.
    first.logout();
    assert!(first.resume_env_login().await.is_err());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((first.state().phase, first.state().from_env, sim.logins()), (Phase::LoggedOut, false, 1));

    // The next start does not ask again.
    drop((first, stream));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let second = app(&sim, dir.path());
    let stream = second.open_stream();
    second.login_from_env(env(PASSWORD));
    wait_for(&stream, "login", |b| phase(b, Phase::Online)).await;
}

#[tokio::test]
async fn env_login_fails_once() {
    let Setup { app, sim, dir: _dir } = setup().await;
    let cert = unconfirmed(&app).await;
    app.trust(SERVER, &cert.sha256).unwrap();
    let stream = app.open_stream();
    app.login_from_env(env("falsch"));
    wait_for(&stream, "refusal", |b| b.state.as_ref().is_some_and(|s| s.error == Some("auth"))).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!((app.state().phase, app.state().from_env, sim.logins()), (Phase::LoggedOut, true, 1));
    assert!(app.resume_env_login().await.is_err());
    // Missing values: no attempt at all.
    app.login_from_env(EnvLogin { password: None, ..env("") });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(sim.logins(), 1);
}

#[tokio::test]
async fn cancelling_the_certificate_forgets_the_env_login() {
    let Setup { app, sim, dir: _dir } = setup().await;
    let stream = app.open_stream();
    app.login_from_env(env(PASSWORD));
    wait_for(&stream, "question", |b| b.state.as_ref().is_some_and(|s| s.certificate.is_some())).await;
    app.logout();
    assert!(app.state().certificate.is_none() && !app.state().from_env);
    assert!(app.resume_env_login().await.is_err());
    assert_eq!(sim.logins(), 0);
}

#[tokio::test]
async fn shared_interface() {
    let Setup { app, sim, dir } = setup().await;
    assert!(app.accounts().await.unwrap().is_empty());
    login(&app).await;
    let info = app.accounts().await.unwrap().remove(0);
    let a = info.account_id.as_str();
    assert!(info.simulation && info.balance == Some(10_000.0) && !a.contains(&LOGIN.to_string()));
    assert_eq!(app.connection(a).await.unwrap(), api::ConnectionState::Connected);
    assert_eq!(app.connection("other").await.unwrap(), api::ConnectionState::Disconnected);
    assert_eq!(app.account(a).await.unwrap().currency, "EUR");
    assert_eq!(app.quote(a, "nope").await.unwrap_err().code, ErrorCode::UnknownSymbol);
    assert_eq!(app.quote(a, "TEST042").await.unwrap_err().code, ErrorCode::NoQuote);

    let mut events = app.events(a).unwrap();
    let quotes = [app.watch(a, &["TEST042".into()]).await.unwrap(), app.watch(a, &["TEST042".into()]).await.unwrap()];
    let candles = app.watch_candles(a, "TEST043", api::Timeframe::M1).await.unwrap();
    let mut next = async |what: &str, ok: &dyn Fn(&api::Event) -> bool| {
        let found = async {
            loop {
                let e = events.recv().await.unwrap();
                if ok(&e) {
                    return e;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(30), found).await.unwrap_or_else(|_| panic!("no {what}"))
    };
    let of = |name: &'static str| move |e: &api::Event| matches!(e, api::Event::Quote(q) if q.symbol == name);
    next("quote", &of("TEST042")).await;
    next("candle", &|e| matches!(e, api::Event::Candle { symbol, .. } if symbol == "TEST043")).await;
    let q = app.quote(a, "TEST042").await.unwrap();
    assert!(q.bid > 0.0 && q.ask > q.bid && !q.stale && q.time > 1_700_000_000_000);
    let info = Core::symbols(&app, a).await.unwrap().into_iter().find(|s| s.name == "TEST042").unwrap();
    assert_eq!((info.digits, info.contract_size, info.volume_min), (2, Some(1.0), Some(0.01)));

    // The subscription ends with the last watcher.
    let [one, two] = quotes;
    drop(one);
    next("quote for the other watcher", &of("TEST042")).await;
    drop((two, candles));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let received = app.quote(a, "TEST042").await.unwrap().received_at;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(app.quote(a, "TEST042").await.unwrap().received_at, received);

    let newest = app.candles(a, "EURUSD", api::Timeframe::H1, None, 10).await.unwrap();
    assert_eq!(newest.iter().filter(|c| !c.closed).count(), 1);
    let older = app.candles(a, "EURUSD", api::Timeframe::H1, Some(newest[5].time), 3).await.unwrap();
    assert_eq!(
        older.iter().map(|c| c.time).collect::<Vec<_>>(),
        newest[2..5].iter().map(|c| c.time).collect::<Vec<_>>()
    );
    assert!(older.iter().all(|c| c.closed));
    let including = app.candles(a, "EURUSD", api::Timeframe::H1, Some(newest[5].time + 1), 1).await.unwrap();
    assert_eq!(including[0].time, newest[5].time);
    assert!(app.candles(a, "EURUSD", api::Timeframe::H1, Some(0), 1).await.unwrap().is_empty());
    assert!(app.positions(a).await.unwrap().is_empty() && app.deals(a, 0, 1000).await.unwrap().is_empty());

    // The id stays, the access ends.
    let id = a.to_owned();
    app.logout();
    assert_eq!(app.account(&id).await.unwrap_err().code, ErrorCode::NotConnected);
    drop(app);
    // Its tasks take a moment to end.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let restarted = crate::app(&sim, dir.path());
    try_login(&restarted, PASSWORD).await.unwrap();
    assert_eq!(restarted.accounts().await.unwrap()[0].account_id, id);
}

#[tokio::test]
async fn deals_of_a_close_by_keep_order_and_position() {
    let deal = |ticket, order, position, kind, entry, profit| DealRecord {
        ticket,
        order,
        position,
        symbol: if kind < 2 { "EURUSD".into() } else { "".into() },
        kind,
        entry,
        volume: units(0.01),
        price: 1.05,
        profit,
        commission: -0.03,
        swap: 0.0,
        time: 1_700_000_000 + ticket as u32,
        magic: 0,
        comment: "".into(),
    };
    let deals = vec![
        deal(1, 0, 0, 2, 0, 10_000.0), // a deposit
        deal(2, 11, 11, 0, 0, 0.0),
        deal(3, 12, 12, 1, 0, 0.0),
        // Two opposite positions close each other: one order, one result.
        deal(4, 13, 11, 1, 3, -2.5),
        deal(5, 13, 12, 0, 3, 0.0),
    ];
    let sim = Server::start(Config { deals, ..Config::demo(LOGIN, PASSWORD) }).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let app = app(&sim, dir.path());
    login(&app).await;
    let a = app.accounts().await.unwrap()[0].account_id.clone();
    let got = app.deals(&a, 1_700_000_000_000, 1_700_000_100_000).await.unwrap();
    let got: Vec<_> = got.iter().map(|d| (&*d.order, &*d.position, d.side, d.entry, d.profit)).collect();
    use api::{DealEntry::*, Side::*};
    assert_eq!(
        got,
        [
            ("11", "11", Buy, In, 0.0),
            ("12", "12", Sell, In, 0.0),
            ("13", "11", Sell, Out, -2.5),
            ("13", "12", Buy, Out, 0.0),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_known_account_only_needs_its_password() {
    let s = setup().await;
    login(&s.app).await;
    assert_eq!(s.app.known_accounts(), [], "nothing is kept unasked");
    s.app.remember_account(SERVER, LOGIN).unwrap();
    s.app.remember_account(SERVER, LOGIN).unwrap();
    let own = s.app.accounts().await.unwrap()[0].account_id.clone();
    s.app.logout();
    drop(s.app);
    // Its tasks take a moment to end.
    tokio::time::sleep(Duration::from_millis(200)).await;

    let app = app(&s.sim, s.dir.path());
    let known = app.known_accounts();
    assert_eq!(known.len(), 1);
    assert_eq!((&*known[0].id, &*known[0].server, &*known[0].ending), (&*own, SERVER, "4321"));
    let file = fs::read_to_string(s.dir.path().join("settings.json")).unwrap();
    assert!(!file.contains(PASSWORD));
    assert!(app.login_known(&own, String::from("falsch").into()).await.is_err());
    app.login_known(&own, PASSWORD.to_owned().into()).await.unwrap();
    // Exactly one session: another login waits for the logout.
    assert!(matches!(app.login_known(&own, PASSWORD.to_owned().into()).await, Err(Error::Busy)));
    app.forget_account(&own).unwrap();
    assert_eq!(app.known_accounts(), []);
    assert!(!fs::read_to_string(s.dir.path().join("settings.json")).unwrap().contains(&LOGIN.to_string()));
}

#[tokio::test]
async fn without_connection_parameters_it_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let connection = Some(dir.path().join("connection.conf"));
    let app = App::new(Options { connection, ..Options::default() }).unwrap();
    assert_eq!(app.search("Broker").await.unwrap_err().code(), "setup");
    assert_eq!(try_login(&app, PASSWORD).await.unwrap_err().code(), "setup");
    let state = app.state();
    assert_eq!((state.phase, state.error), (Phase::LoggedOut, Some("setup")));
}
