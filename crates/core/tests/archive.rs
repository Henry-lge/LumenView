//! What stays on this computer of prices and candles.

use std::path::Path;
use std::time::Duration;

use lumenview_api::{Core, ErrorCode, Missed, Timeframe};
use lumenview_core::{App, Error, Options, Simulator};
use mt5_sim::{Config, Server};
use tokio::time::{sleep, timeout};

const SERVER: &str = "Simulation-Demo";
const ALL: (i64, i64) = (0, i64::MAX);

async fn broker() -> Server {
    Server::start(Config { tick_every: Duration::from_millis(50), busy: true, ..Config::demo(1000, "geheim") })
        .await
        .unwrap()
}

async fn open(sim: &Server, dir: &Path) -> (App, String) {
    let simulator = Some(Simulator { server: SERVER.into(), address: sim.addr() });
    let clock_settle = Duration::from_secs(2);
    let app =
        App::new(Options { config_dir: Some(dir.into()), simulator, clock_settle, ..Options::default() }).unwrap();
    let login = || app.login(SERVER, 1000, "geheim".to_owned().into());
    if let Err(Error::Certificate(c)) = login().await {
        app.trust(SERVER, &c.sha256).unwrap();
        login().await.unwrap();
    }
    let id = app.accounts().await.unwrap()[0].account_id.clone();
    (app, id)
}

async fn count(app: &App, a: &str, symbol: &str, least: usize) {
    let enough = async {
        while app.ticks(a, symbol, ALL.0, ALL.1, 100_000).await.unwrap().ticks.len() < least {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(Duration::from_secs(30), enough).await.expect("no ticks");
}

#[tokio::test]
async fn ticks_outlive_the_program_and_nobody_has_to_look() {
    let (sim, dir) = (broker().await, tempfile::tempdir().unwrap());
    let (app, a) = open(&sim, dir.path()).await;
    count(&app, &a, "EURUSD", 5).await;
    let before = app.ticks(&a, "EURUSD", ALL.0, ALL.1, 100_000).await.unwrap().ticks;
    assert_eq!(before[0].gap, Some(Missed::Closed));
    assert!(before[1..].iter().all(|t| t.gap.is_none()));
    assert!(before.iter().all(|t| t.last.is_none() && t.volume.is_none() && t.ask > t.bid));
    assert!(before.is_sorted_by_key(|t| t.at));

    sim.drop_connections();
    count(&app, &a, "EURUSD", before.len() + 20).await;
    app.logout();
    drop(app);
    // Its tasks take a moment to end.
    sleep(Duration::from_millis(300)).await;

    let (app, a) = open(&sim, dir.path()).await;
    let old = app.ticks(&a, "EURUSD", ALL.0, ALL.1, 100_000).await.unwrap().ticks.len();
    count(&app, &a, "EURUSD", old + 5).await;
    let all = app.ticks(&a, "EURUSD", ALL.0, ALL.1, 100_000).await.unwrap().ticks;
    assert_eq!(all[..before.len()], before);
    let gaps: Vec<Missed> = all.iter().filter_map(|t| t.gap).collect();
    assert_eq!(gaps, [Missed::Closed, Missed::Connection, Missed::Closed]);
    assert_eq!(app.ticks(&a, "NOPE", 0, 1, 1).await.unwrap_err().code, ErrorCode::UnknownSymbol);

    // The clock was measured meanwhile.
    let held = app.archive().overview().unwrap().holdings;
    let moment = app.archive().clock(&held[0].source).at_utc(all.last().unwrap().at).unwrap();
    assert!(app.archive().clock(&held[0].source).summer().is_some());
    assert!((moment.broker - all.last().unwrap().time).abs() < 5000);
}

/// In autumn the server's clock goes back by an hour while the program runs.
#[tokio::test]
async fn the_archive_hears_of_the_end_of_summer_time() {
    const HOUR: i64 = 3_600_000;
    let (sim, dir) = (broker().await, tempfile::tempdir().unwrap());
    let (app, a) = open(&sim, dir.path()).await;
    count(&app, &a, "EURUSD", 5).await;
    let source = app.archive().overview().unwrap().holdings[0].source.clone();
    let told = async |ahead: i64| {
        while app.archive().clock(&source).latest(0) != Some(ahead) {
            sleep(Duration::from_millis(20)).await;
        }
    };
    let told = async |ahead| timeout(Duration::from_secs(20), told(ahead)).await.expect("the archive is not told");
    told(2 * HOUR).await;

    sim.set_clock(3600);
    told(HOUR).await;
    let ticks = app.ticks(&a, "EURUSD", ALL.0, ALL.1, 100_000).await.unwrap().ticks;
    count(&app, &a, "EURUSD", ticks.len() + 5).await;
    let ticks = app.ticks(&a, "EURUSD", ALL.0, ALL.1, 100_000).await.unwrap().ticks;
    let ahead = |t: &lumenview_api::Tick| ((t.time - t.at) as f64 / HOUR as f64).round() as i64;
    let first = ticks.iter().position(|t| ahead(t) == 1).expect("recorded again");
    assert!(ticks[..first].iter().all(|t| ahead(t) == 2) && ticks[first..].iter().all(|t| ahead(t) == 1));
    let gaps: Vec<_> = ticks.iter().enumerate().filter_map(|(i, t)| Some((i, t.gap?))).collect();
    assert_eq!(gaps, [(0, Missed::Closed), (first, Missed::Connection)]);

    // It goes on at once in spring.
    sim.set_clock(7200);
    told(2 * HOUR).await;
}

#[tokio::test]
async fn candles_are_kept_without_the_running_one() {
    let (sim, dir) = (broker().await, tempfile::tempdir().unwrap());
    let (app, a) = open(&sim, dir.path()).await;
    // Until then nobody knows which candle still runs.
    count(&app, &a, "EURUSD", 1).await;
    let got = app.candles(&a, "GBPUSD", Timeframe::M15, None, 300).await.unwrap();
    let source = app.archive().overview().unwrap().holdings[0].source.clone();
    let last = got.last().unwrap().time;
    let kept = app.archive().candles(&source, "GBPUSD", Timeframe::M15, got[0].time, last - 900_000).unwrap();
    assert!(!got.last().unwrap().closed && kept.missing.is_empty());
    let expected: Vec<_> = got.iter().filter(|k| k.time < last - 900_000).cloned().collect();
    assert_eq!(kept.candles, expected);
    let running = app.archive().candles(&source, "GBPUSD", Timeframe::M15, last, last + 1).unwrap();
    assert!(running.candles.is_empty() && running.missing == [(last, last + 1)]);
}

#[tokio::test]
async fn a_symbol_can_be_recorded_alone_or_not_at_all() {
    let (sim, dir) = (broker().await, tempfile::tempdir().unwrap());
    let (app, a) = open(&sim, dir.path()).await;
    count(&app, &a, "EURUSD", 1).await;
    app.set_watchlist(vec!["EURUSD".into()]).unwrap();
    app.record_symbol("EURUSD", Some(false)).await.unwrap();
    app.record_symbol("#AAPL.US", Some(true)).await.unwrap();
    assert!(app.record_symbol("NOPE", Some(true)).await.is_err());
    count(&app, &a, "#AAPL.US", 3).await;
    let still = app.ticks(&a, "EURUSD", ALL.0, ALL.1, 100_000).await.unwrap().ticks.len();
    sleep(Duration::from_millis(500)).await;
    assert_eq!(app.ticks(&a, "EURUSD", ALL.0, ALL.1, 100_000).await.unwrap().ticks.len(), still);

    let all = app.records().await.unwrap();
    let of = |name: &str| all.symbols.iter().find(|r| r.symbol == name).unwrap();
    assert_eq!((of("EURUSD").recording, of("EURUSD").choice), (false, Some(false)));
    assert_eq!((of("#AAPL.US").recording, of("#AAPL.US").choice), (true, Some(true)));
    let clock = all.clock.unwrap();
    assert_eq!((clock.offset_minutes, clock.certain), (120, true));
}

#[tokio::test]
async fn missing_candles_are_fetched_in_steps() {
    let (sim, dir) = (broker().await, tempfile::tempdir().unwrap());
    let (app, a) = open(&sim, dir.path()).await;
    count(&app, &a, "EURUSD", 1).await;
    let newest = app.candles(&a, "EURUSD", Timeframe::M5, None, 1).await.unwrap()[0].time;
    let from = newest - 90 * 86_400_000;
    let missing = app.candle_gaps("EURUSD", Timeframe::M5, from, newest - 600_000).await.unwrap();
    assert!(!missing.is_empty());
    let mut left = i64::MAX;
    while left > 0 {
        let now = app.refill("EURUSD", Timeframe::M5, from).await.unwrap().left;
        assert!(now < left);
        left = now;
    }
    let source = app.archive().overview().unwrap().holdings[0].source.clone();
    let kept = app.archive().candles(&source, "EURUSD", Timeframe::M5, from, newest - 600_000).unwrap();
    assert!(kept.missing.is_empty());
    let told = app.candles(&a, "EURUSD", Timeframe::M5, Some(newest - 600_000), 5000).await.unwrap();
    assert!(told.len() > 1000 && kept.candles.ends_with(&told));
}
