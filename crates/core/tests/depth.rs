//! Order books of several windows and of an AI, with a simulated broker.

use std::time::{Duration, Instant};

use lumenview_api::{Core, Depth, DepthState, ErrorCode};
use lumenview_core::Timeframe;
use lumenview_core::{App, Error, Options, Phase, Simulator, Stream};
use mt5_sim::{Config, DepthList, DepthMode, Server};

const SERVER: &str = "Simulation-Demo";

async fn login(app: &App) -> String {
    let attempt = async || app.login(SERVER, 1000, "simulation".to_owned().into()).await;
    match attempt().await {
        Err(Error::Certificate(c)) => {
            app.trust(SERVER, &c.sha256).unwrap();
            attempt().await.unwrap();
        }
        done => done.unwrap(),
    }
    app.accounts().await.unwrap()[0].account_id.clone()
}

/// Books do not rest here, so the list of the server is what somebody looks at.
async fn setup(risk: Duration) -> (App, Server, String) {
    setup_with(risk, Duration::ZERO, Config::demo(1000, "simulation")).await
}

async fn setup_with(risk: Duration, depth_rest: Duration, config: Config) -> (App, Server, String) {
    let tick_every = Duration::from_millis(50);
    let sim = Server::start(Config { tick_every, ..config }).await.unwrap();
    let simulator = Some(Simulator { server: SERVER.into(), address: sim.addr() });
    // Without it every new list shows in the books that stay.
    let keep_depth = None;
    let options = Options { simulator, depth_risk: Some(risk), depth_rest, keep_depth, ..Options::default() };
    let app = App::new(options).unwrap();
    let account = login(&app).await;
    (app, sim, account)
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| (*s).to_owned()).collect()
}

/// Waits for an order book on a stream. No other symbols may come.
async fn hears(stream: &Stream, own: &[&str], symbol: &str, state: DepthState) -> Depth {
    let found = async {
        loop {
            for d in stream.next().await.depth {
                assert!(own.contains(&d.symbol.as_str()), "{} is not shown here", d.symbol);
                if d.symbol == symbol && d.state == state {
                    return d;
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), found).await.unwrap_or_else(|_| panic!("{symbol} not {state:?}"))
}

async fn until(what: &str, check: impl AsyncFn() -> bool) {
    let start = Instant::now();
    while !check().await {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn every_window_has_its_own() {
    let (app, sim, a) = setup(Duration::from_secs(35)).await;
    let (eur, gbp) = (sim.symbol_id("EURUSD"), sim.symbol_id("GBPUSD"));
    let (one, two) = (app.open_stream(), app.open_stream());
    one.show_depth(&names(&["EURUSD"]));
    let d = hears(&one, &["EURUSD"], "EURUSD", DepthState::Live).await;
    assert!(d.bids[0].price < d.asks[0].price && d.time.is_some() && d.received_at.is_some());
    assert_eq!(app.depth(&a, "EURUSD").await.unwrap().state, DepthState::Live);

    // The same one for another window: it hears of it at once, and the server is not asked again.
    two.show_depth(&names(&["EURUSD"]));
    hears(&two, &["EURUSD"], "EURUSD", DepthState::Live).await;
    let watch = app.watch_depth(&a, &names(&["EURUSD"])).await.unwrap();
    assert_eq!(app.depth(&a, "EURUSD").await.unwrap().state, DepthState::Live);
    let past = app.depth_history(&a, "EURUSD", 0).await.unwrap().moments;
    assert!(!past.is_empty() && past.iter().all(|m| m.known), "{past:?}");
    assert_eq!(sim.depth_asked(), [vec![eur]]);

    two.show_depth(&names(&["GBPUSD", "nonsense"]));
    hears(&two, &["GBPUSD"], "GBPUSD", DepthState::Live).await;
    hears(&one, &["EURUSD"], "EURUSD", DepthState::Live).await;
    assert_eq!(sim.depth_asked(), [vec![eur], vec![eur, gbp]]);

    // Too many change nothing.
    two.show_depth(&names(&["EURUSD", "USDJPY", "AUDUSD", "XAUUSD", "US500"]));
    assert_eq!(app.depth(&a, "USDJPY").await.unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(app.depth(&a, "GBPUSD").await.unwrap().state, DepthState::Live);

    // One window ends. The other one does not notice.
    drop(one);
    drop(watch);
    until("one symbol", async || sim.depth_asked().len() == 3).await;
    assert_eq!(sim.depth_asked()[2], [gbp]);
    hears(&two, &["GBPUSD"], "GBPUSD", DepthState::Live).await;
    for read in [app.depth(&a, "EURUSD").await.err(), app.depth_history(&a, "EURUSD", 0).await.err()] {
        assert_eq!(read.unwrap().code, ErrorCode::NotFound);
    }
    assert_eq!(app.depth(&a, "nonsense").await.unwrap_err().code, ErrorCode::UnknownSymbol);
    two.show_depth(&[]);
    until("no symbol", async || sim.depth_asked().last().unwrap().is_empty()).await;
}

#[tokio::test]
async fn a_background_window_has_none() {
    let (app, sim, a) = setup(Duration::from_secs(35)).await;
    let stream = app.open_stream();
    stream.show_depth(&names(&["EURUSD"]));
    hears(&stream, &["EURUSD"], "EURUSD", DepthState::Live).await;
    stream.show_chart("EURUSD", Timeframe::M1, true).unwrap();
    assert_eq!(app.depth(&a, "EURUSD").await.unwrap_err().code, ErrorCode::NotFound);
    stream.show_depth(&names(&["GBPUSD"]));
    assert_eq!(app.depth(&a, "GBPUSD").await.unwrap_err().code, ErrorCode::NotFound);
    until("the end", async || sim.depth_asked().len() == 2).await;
}

#[tokio::test]
async fn a_break_is_a_gap_and_another_login_goes_on() {
    let (app, sim, a) = setup(Duration::from_millis(20)).await;
    let stream = app.open_stream();
    stream.show_depth(&names(&["EURUSD", "TEST001"]));
    hears(&stream, &["EURUSD", "TEST001"], "TEST001", DepthState::Waiting).await;
    until("a book", async || app.depth(&a, "EURUSD").await.unwrap().state == DepthState::Live).await;
    // Of one second only the last state is kept.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    sim.refuse(true);
    sim.drop_connections();
    let d = hears(&stream, &["EURUSD", "TEST001"], "EURUSD", DepthState::Unknown).await;
    assert_eq!((d.bids.len(), d.asks.len(), d.time, d.received_at), (0, 0, None, None));
    sim.refuse(false);
    hears(&stream, &["EURUSD", "TEST001"], "EURUSD", DepthState::Live).await;
    let past = app.depth_history(&a, "EURUSD", 0).await.unwrap().moments;
    assert_eq!(past.iter().filter(|m| !m.known).count(), 1, "{past:?}");
    assert!(past.windows(2).all(|w| w[0].at <= w[1].at && w[0].time <= w[1].time), "{past:?}");
    assert_eq!(app.depth(&a, "TEST001").await.unwrap().state, DepthState::Waiting);

    app.logout();
    assert_eq!(app.depth(&a, "EURUSD").await.unwrap_err().code, ErrorCode::NotConnected);
    let a = login(&app).await;
    until("a book", async || app.depth(&a, "EURUSD").await.unwrap().state == DepthState::Live).await;
    assert!(app.depth_history(&a, "EURUSD", 0).await.unwrap().moments.iter().all(|m| m.known), "a new past");
}

#[tokio::test]
async fn a_refusal_is_told_and_everything_else_goes_on() {
    let (app, sim, a) = setup(Duration::from_secs(35)).await;
    sim.set_depth(DepthMode::HangUp);
    let stream = app.open_stream();
    stream.show_depth(&names(&["EURUSD"]));
    hears(&stream, &["EURUSD"], "EURUSD", DepthState::Refused).await;
    until("the connection", async || app.state().phase == Phase::Online).await;
    until("a price", async || app.quote(&a, "EURUSD").await.is_ok_and(|q| !q.stale)).await;
    app.positions(&a).await.unwrap();
    assert_eq!((sim.depth_asked().len(), sim.logins()), (1, 2));
    assert!(app.depth_history(&a, "EURUSD", 0).await.unwrap().moments.is_empty());
}

/// One window keeps a book, the other one goes back and forth. The server only
/// tells whole books from time to time, so every new list costs a while.
#[tokio::test]
async fn a_look_back_and_forth_disturbs_the_others_once() {
    let every = Duration::from_secs(2);
    let config = Config { depth_check: every, depth_list: DepthList::GoesOn, ..Config::demo(1000, "simulation") };
    let (app, sim, a) = setup_with(Duration::from_secs(35), Duration::from_secs(600), config).await;
    let id = |name| sim.symbol_id(name);
    let (one, two) = (app.open_stream(), app.open_stream());
    one.show_depth(&names(&["EURUSD"]));
    hears(&one, &["EURUSD"], "EURUSD", DepthState::Live).await;
    let state = async |name: &str| app.depth(&a, name).await.unwrap().state;

    two.show_depth(&names(&["GBPUSD"]));
    until("the new list", async || sim.depth_asked().len() == 2).await;
    // Nobody knows whether the server went on without a gap.
    assert_ne!(state("EURUSD").await, DepthState::Live);
    let began = Instant::now();
    until("both books", async || {
        state("EURUSD").await == DepthState::Live && state("GBPUSD").await == DepthState::Live
    })
    .await;
    assert!(began.elapsed() < every * 3 / 2, "{:?}", began.elapsed());

    // Quickly off and on again: the books stay as they are.
    for _ in 0..5 {
        two.show_depth(&[]);
        assert_eq!(app.depth(&a, "GBPUSD").await.unwrap_err().code, ErrorCode::NotFound, "nobody looks at it");
        two.show_depth(&names(&["GBPUSD"]));
        assert_eq!((state("EURUSD").await, state("GBPUSD").await), (DepthState::Live, DepthState::Live));
    }
    assert_eq!(sim.depth_asked().len(), 2);

    // Two switches in a row, back to the first symbol.
    two.show_depth(&names(&["USDJPY"]));
    two.show_depth(&names(&["GBPUSD"]));
    until("the third list", async || sim.depth_asked().len() == 3).await;
    assert_eq!(sim.depth_asked()[2], [id("EURUSD"), id("GBPUSD"), id("USDJPY")]);
    let began = Instant::now();
    until("both books", async || {
        state("EURUSD").await == DepthState::Live && state("GBPUSD").await == DepthState::Live
    })
    .await;
    assert!(began.elapsed() < every * 3 / 2, "{:?}", began.elapsed());
    tokio::time::sleep(every).await;
    assert_eq!(sim.depth_asked().len(), 3);
}

/// Without a readable whole book nothing is shown as certain, however many
/// changes come.
#[tokio::test]
async fn a_whole_book_that_nobody_can_read_leaves_it_unknown() {
    let every = Duration::from_secs(2);
    let config = Config { depth_check: every, ..Config::demo(1000, "simulation") };
    let (app, sim, a) = setup_with(Duration::from_secs(35), Duration::ZERO, config).await;
    let _watch = app.watch_depth(&a, &names(&["EURUSD"])).await.unwrap();
    let state = async || app.depth(&a, "EURUSD").await.unwrap().state;
    until("a book", async || state().await == DepthState::Live).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    sim.say_depth(vec![1; 30]);
    until("doubt", async || state().await == DepthState::Unknown).await;
    let began = Instant::now();
    until("the next whole book", async || state().await == DepthState::Live).await;
    let took = began.elapsed();
    assert!(took > Duration::from_millis(1200) && took < every * 3 / 2, "{took:?}");
}

/// See [`Options::keep_depth`].
#[tokio::test]
async fn with_the_option_a_book_is_shown_on_while_the_list_changes() {
    for (list, right) in [(DepthList::GoesOn, true), (DepthList::Loses, false)] {
        let config = Config {
            depth_check: Duration::from_secs(2),
            depth_list: list,
            tick_every: Duration::from_millis(50),
            ..Config::demo(1000, "simulation")
        };
        let sim = Server::start(config).await.unwrap();
        sim.set_price("EURUSD", 1.1, 1.1001);
        let simulator = Some(Simulator { server: SERVER.into(), address: sim.addr() });
        let app = App::new(Options { simulator, ..Options::default() }).unwrap();
        let a = login(&app).await;
        let _one = app.watch_depth(&a, &names(&["EURUSD"])).await.unwrap();
        let look = async || app.depth(&a, "EURUSD").await.unwrap();
        until("the book", async || look().await.state == DepthState::Live).await;
        let _two = app.watch_depth(&a, &names(&["GBPUSD"])).await.unwrap();
        let start = Instant::now();
        let mut always = true;
        while start.elapsed() < Duration::from_secs(5) {
            always &= look().await.state == DepthState::Live;
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(sim.depth_asked().len(), 2);
        // What was left out is only found with the next whole book.
        assert_eq!(always && look().await.corrected == 0, right, "{list:?}");
        // From then on no book of such a server is shown without a whole one.
        let _three = app.watch_depth(&a, &names(&["USDJPY"])).await.unwrap();
        assert_eq!(look().await.state == DepthState::Live, right, "{list:?}");
        until("the next whole book", async || look().await.state == DepthState::Live).await;
    }
}

/// The server goes on, but whole books come too rarely.
#[tokio::test]
async fn without_a_whole_book_it_is_shown_for_a_while_only() {
    let config = Config {
        depth_check: Duration::from_secs(3),
        depth_list: DepthList::GoesOn,
        tick_every: Duration::from_millis(50),
        ..Config::demo(1000, "simulation")
    };
    let sim = Server::start(config).await.unwrap();
    let simulator = Some(Simulator { server: SERVER.into(), address: sim.addr() });
    let keep_depth = Some(Duration::from_millis(600));
    let app = App::new(Options { simulator, keep_depth, ..Options::default() }).unwrap();
    let a = login(&app).await;
    let stream = app.open_stream();
    stream.show_depth(&names(&["EURUSD"]));
    hears(&stream, &["EURUSD"], "EURUSD", DepthState::Live).await;
    let _two = app.watch_depth(&a, &names(&["GBPUSD"])).await.unwrap();
    let start = Instant::now();
    assert_eq!(app.depth(&a, "EURUSD").await.unwrap().state, DepthState::Live);
    let d = hears(&stream, &["EURUSD"], "EURUSD", DepthState::Unknown).await;
    assert!(start.elapsed() >= Duration::from_millis(500) && d.bids.is_empty() && d.time.is_none(), "{d:?}");
    hears(&stream, &["EURUSD"], "EURUSD", DepthState::Live).await;
    let past = app.depth_history(&a, "EURUSD", 0).await.unwrap().moments;
    assert_eq!(past.iter().filter(|m| !m.known).count(), 1, "{past:?}");
}

/// Taking a book out of the list would make the others unknown, without anybody
/// having done anything.
#[tokio::test]
async fn a_book_that_rests_does_not_leave_by_itself() {
    let config = Config {
        depth_check: Duration::from_secs(2),
        depth_list: DepthList::GoesOn,
        ..Config::demo(1000, "simulation")
    };
    let (app, sim, a) = setup_with(Duration::from_secs(35), Duration::from_millis(300), config).await;
    let _one = app.watch_depth(&a, &names(&["EURUSD"])).await.unwrap();
    let two = app.watch_depth(&a, &names(&["GBPUSD"])).await.unwrap();
    let live = async || app.depth(&a, "EURUSD").await.unwrap().state == DepthState::Live;
    until("the book", live).await;
    let lists = sim.depth_asked().len();
    drop(two);
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1500) {
        assert!(live().await);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(sim.depth_asked().len(), lists);
    let _three = app.watch_depth(&a, &names(&["USDJPY"])).await.unwrap();
    until("the next list", async || sim.depth_asked().len() > lists).await;
    assert_eq!(sim.depth_asked().last().unwrap(), &[sim.symbol_id("EURUSD"), sim.symbol_id("USDJPY")]);
}
