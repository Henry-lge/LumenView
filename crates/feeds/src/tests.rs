//! Against an invented Capital.com on this computer, never the real one, and
//! never with the key store of the system.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use lumenview_api::{Side, Timeframe};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::binance::Binance;
use crate::capital::{Address, Client, Credentials, market_of};
use crate::{
    Event, Failure, Hub, Id, Kept, Labeled, Locked, Memory, Reason, Rights, Secret, Source, State as At, Vault,
    Withheld,
};

const PASSWORD: &str = "pass-of-the-key";

#[derive(Default)]
struct Fake {
    /// Method, path and query of each request.
    seen: Mutex<Vec<String>>,
    sessions: Mutex<u32>,
    /// Answers with this status from now on.
    broken: Mutex<Option<u16>>,
    redirect: Mutex<bool>,
}

impl Fake {
    async fn start() -> (Arc<Self>, Address) {
        let fake = Arc::new(Self::default());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = Address::this_computer(listener.local_addr().unwrap().port());
        let router = Router::new().fallback(answer).with_state(fake.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (fake, address)
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    fn logins(&self) -> usize {
        self.seen().iter().filter(|s| s.starts_with("POST")).count()
    }
}

async fn answer(State(fake): State<Arc<Fake>>, request: Request<Body>) -> Response {
    let line = format!("{} {}", request.method(), request.uri());
    fake.seen.lock().unwrap().push(line.clone());
    if *fake.redirect.lock().unwrap() {
        return Redirect::temporary("/api/v1/positions").into_response();
    }
    if let Some(status) = *fake.broken.lock().unwrap() {
        return StatusCode::from_u16(status).unwrap().into_response();
    }
    let headers = request.headers().clone();
    let header = |name: &str| headers.get(name).map(|v| v.to_str().unwrap().to_owned());
    if line == "POST /api/v1/session" {
        let key = header("X-CAP-API-KEY");
        let body = to_bytes(request.into_body(), 1000).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        if key.as_deref() != Some("the-key") || body["password"] != PASSWORD || body["identifier"] != "me" {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let mut sessions = fake.sessions.lock().unwrap();
        *sessions += 1;
        let headers = [("CST", format!("c{sessions}")), ("X-SECURITY-TOKEN", "x".to_owned())];
        return (headers, "{\"accountType\":\"CFD\"}").into_response();
    }
    let session = format!("c{}", fake.sessions.lock().unwrap());
    if header("CST") != Some(session) || header("X-SECURITY-TOKEN").as_deref() != Some("x") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match line.as_str() {
        "DELETE /api/v1/session" => "{\"status\":\"SUCCESS\"}".into_response(),
        "GET /api/v1/markets?searchTerm=euro%20%26" => {
            r#"{"markets":[{"epic":"EURUSD","instrumentName":"EUR/USD"},{"epic":"../positions","instrumentName":"?"}]}"#
                .into_response()
        }
        "GET /api/v1/markets?epics=EURUSD" => {
            r#"{"markets":[{"epic":"EURUSD","instrumentName":"EUR/USD","bid":1.06835,"offer":1.06842}]}"#
                .into_response()
        }
        // One it does not know spoils the whole request.
        l if l.contains("clientsentiment") && l.contains("ETHUSD") => StatusCode::NOT_FOUND.into_response(),
        // One without numbers and one that makes no sense.
        l if l.starts_with("GET /api/v1/clientsentiment?marketIds=") => r#"{"clientSentiments":[
            {"marketId":"EURUSD","longPositionPercentage":61.5,"shortPositionPercentage":38.5},
            {"marketId":"GOLD","longPositionPercentage":null,"shortPositionPercentage":null},
            {"marketId":"US100","longPositionPercentage":0,"shortPositionPercentage":0}]}"#
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

fn access(password: &str) -> Credentials {
    let secret = |s: &str| Secret::new(s.into());
    Credentials { login: secret("me"), key: secret("the-key"), password: secret(password) }
}

fn ids(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn only_these_requests_exist() {
    let (fake, address) = Fake::start().await;
    let client = Client::new(address, access(PASSWORD));
    let found = client.search(" euro &").await.unwrap();
    assert_eq!(found.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["EURUSD"]);
    let got = client.sentiment(&ids(&["EURUSD", "GOLD", "US100"])).await.unwrap();
    assert_eq!(client.price("EURUSD").await, Ok(1.06835));
    assert_eq!(got.len(), 1, "what is not known is missing, never 0");
    assert_eq!((got[0].long, got[0].short), (61.5, 38.5));
    client.close().await;
    assert_eq!(client.sentiment(&ids(&["EURUSD"])).await, Err(Failure::Rejected));
    assert_eq!(
        fake.seen(),
        [
            "POST /api/v1/session",
            "GET /api/v1/markets?searchTerm=euro%20%26",
            "GET /api/v1/clientsentiment?marketIds=EURUSD,GOLD,US100",
            "GET /api/v1/markets?epics=EURUSD",
            "DELETE /api/v1/session",
        ]
    );
}

#[tokio::test]
async fn an_id_cannot_lead_elsewhere() {
    let (fake, address) = Fake::start().await;
    let client = Client::new(address, access(PASSWORD));
    for bad in ["../positions", "..", "", "A/B", "A?x=1", "A&x=1", "A#", "A%2F", "A B", "ä"] {
        assert_eq!(client.sentiment(&ids(&["EURUSD", bad])).await, Err(Failure::UnknownInstrument), "{bad}");
    }
    assert_eq!(fake.seen(), [""; 0], "refused before a connection exists");
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let (fake, address) = Fake::start().await;
    *fake.redirect.lock().unwrap() = true;
    assert!(Client::new(address, access(PASSWORD)).open().await.is_err());
    assert_eq!(fake.seen(), ["POST /api/v1/session"]);
}

#[tokio::test]
async fn a_wrong_password_is_sent_once() {
    let (fake, address) = Fake::start().await;
    let client = Client::new(address, access("wrong"));
    for _ in 0..3 {
        assert_eq!(client.sentiment(&ids(&["EURUSD"])).await, Err(Failure::Rejected));
    }
    assert_eq!(fake.logins(), 1);
}

#[tokio::test]
async fn a_session_that_ended_is_renewed_once() {
    let (fake, address) = Fake::start().await;
    let client = Client::new(address, access(PASSWORD));
    client.open().await.unwrap();
    *fake.sessions.lock().unwrap() += 1;
    assert_eq!(client.sentiment(&ids(&["EURUSD"])).await.unwrap().len(), 1);
    assert_eq!(fake.logins(), 2);
}

#[tokio::test]
async fn failures_are_told_apart() {
    let (fake, address) = Fake::start().await;
    let client = Client::new(address, access(PASSWORD));
    client.open().await.unwrap();
    for (status, failure) in [(429, Failure::Limited), (503, Failure::Unreachable), (400, Failure::Unexpected)] {
        *fake.broken.lock().unwrap() = Some(status);
        assert_eq!(client.sentiment(&ids(&["EURUSD"])).await, Err(failure), "{status}");
    }
    let nobody = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        listener.local_addr().unwrap().port()
    };
    let client = Client::new(Address::this_computer(nobody), access(PASSWORD));
    assert_eq!(client.open().await, Err(Failure::Unreachable));
}

#[tokio::test]
async fn one_unknown_market_does_not_hide_the_others() {
    let (_fake, address) = Fake::start().await;
    let client = Client::new(address, access(PASSWORD));
    let got = client.sentiment(&ids(&["ETHUSD", "EURUSD", "GOLD"])).await.unwrap();
    assert!(got.iter().any(|s| s.instrument == "EURUSD"));
    assert!(client.sentiment(&ids(&["ETHUSD"])).await.unwrap().is_empty());
}

#[test]
fn only_certain_symbols_get_a_market() {
    for (symbol, market) in [
        ("EURUSD", Some("EURUSD")),
        ("EURUSD.a", Some("EURUSD")),
        ("EURUSDm", Some("EURUSD")),
        ("eurusd", Some("EURUSD")),
        ("XAUUSD", Some("GOLD")),
        ("GER40.cash", Some("DE40")),
        ("NAS100", Some("US100")),
        ("SpotCrude", Some("OIL_CRUDE")),
        ("AAPL.US", None),
        ("USDUSD", None),
        ("XAUEUR", None),
        ("ÄÖÜ", None),
        ("", None),
    ] {
        assert_eq!(market_of(symbol).as_deref(), market, "{symbol}");
    }
}

#[tokio::test]
async fn an_access_is_kept_used_and_removed() {
    let (fake, address) = Fake::start().await;
    let vault = Arc::new(Memory::default());
    let hub = Hub::new(vault.clone(), address.clone());
    assert_eq!(hub.status().state, At::Off);

    let checked = hub.test(Some(access(PASSWORD)), &ids(&["XAUUSD", "EURUSD.a", "AAPL"])).await.unwrap();
    assert_eq!(checked.price, Some(1.06835));
    assert_eq!(checked.reading.shares[0].symbol, "EURUSD.a");
    assert_eq!((checked.reading.missing, checked.reading.unknown), (ids(&["XAUUSD"]), ids(&["AAPL"])));
    assert!(vault.read(Id::Capital).unwrap().is_none(), "a test keeps nothing");
    assert_eq!(hub.connect(access("wrong")).await, Err(Failure::Rejected));
    assert!(vault.read(Id::Capital).unwrap().is_none());
    assert_eq!(hub.status().state, At::Off);

    assert_eq!(hub.connect(access(PASSWORD)).await, Ok(Kept::System));
    let again = Hub::new(vault.clone(), address);
    again.restore().await.unwrap();
    assert_eq!((again.status().account.as_deref(), again.status().since), (Some("m…"), hub.status().since));
    let got = again.sentiment(&ids(&["EURUSD"])).await.unwrap();
    assert_eq!(got.for_user().shares[0].sentiment.long, 61.5);
    assert_eq!(got.for_ai(), Err(Withheld(Id::Capital)));
    assert_eq!(got.for_disk(), Err(Withheld(Id::Capital)));
    assert_eq!(again.status().state, At::Ready);

    let before = fake.seen().len();
    assert_eq!(again.sentiment(&ids(&["EURUSD"])).await.unwrap(), got, "another window gets the same");
    assert_eq!(fake.seen().len(), before);
    again.turn(false).await.unwrap();
    assert_eq!(again.sentiment(&ids(&["GBPUSD"])).await, Err(Failure::Unsupported));
    assert_eq!(fake.seen().len(), before, "one that is off asks nothing");
    let third = Hub::new(vault.clone(), Address::this_computer(9));
    third.restore().await.unwrap();
    assert!(!third.status().sentiment);

    again.remove().await.unwrap();
    assert!(vault.read(Id::Capital).unwrap().is_none());
    assert_eq!(again.status().state, At::Off);
    let before = fake.seen().len();
    assert!(again.sentiment(&ids(&["EURUSD"])).await.is_err());
    assert_eq!(fake.seen().len(), before);
}

struct Broken;

impl Vault for Broken {
    fn read(&self, _: Id) -> Result<Option<Secret>, Locked> {
        Err(Locked)
    }
    fn write(&self, _: Id, _: &Secret) -> Result<(), Locked> {
        Err(Locked)
    }
    fn remove(&self, _: Id) -> Result<(), Locked> {
        Err(Locked)
    }
}

#[tokio::test]
async fn without_a_store_it_lasts_until_the_end() {
    let (_fake, address) = Fake::start().await;
    let hub = Hub::new(Arc::new(Broken), address);
    assert_eq!(hub.restore().await, Err(Locked));
    assert_eq!(hub.connect(access(PASSWORD)).await, Ok(Kept::UntilExit));
    assert!(hub.sentiment(&ids(&["EURUSD"])).await.is_ok());
    assert_eq!(hub.remove().await, Err(Locked), "the user has to know that it may still be there");
    assert_eq!(hub.status().state, At::Off);
}

#[test]
fn nothing_secret_is_printed() {
    let text = format!("{:?}", access(PASSWORD));
    for secret in [PASSWORD, "the-key", "me\""] {
        assert!(!text.contains(secret), "{text}");
    }
}

#[test]
fn what_is_made_of_it_keeps_the_label() {
    let closed = Rights { keep: false, ai: false, credit: None };
    let level = Labeled::new(vec![1.0, 3.0], Id::Capital, closed, 5).map(|v| v.iter().sum::<f64>());
    assert_eq!((level.source(), level.at(), *level.for_user()), (Id::Capital, 5, 4.0));
    assert!(level.for_ai().is_err() && level.for_disk().is_err());
    let open = Labeled::new(1, Id::Mt5, Rights { keep: true, ai: true, credit: None }, 5);
    assert!(open.for_ai().is_ok() && open.for_disk().is_ok());
}

/// Nothing that trades may know a price from elsewhere.
#[test]
fn trading_does_not_know_this_crate() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for name in ["api", "core", "lv-mt5", "manager", "guard", "prop"] {
        let Ok(manifest) = std::fs::read_to_string(crates.join(name).join("Cargo.toml")) else {
            // It is not merged yet.
            assert_eq!(name, "prop");
            continue;
        };
        assert!(!manifest.contains("feeds"), "{name}");
    }
    let own = std::fs::read_to_string(crates.join("feeds/Cargo.toml")).unwrap();
    let used: Vec<_> = own.lines().filter(|l| l.starts_with("lumenview-") || l.contains("path =")).collect();
    assert_eq!(used, ["lumenview-api.workspace = true"]);
}

/// Sends what a test puts into `lines`, and hands out a snapshot that ends at `snapshot`.
struct Exchange {
    lines: Mutex<Option<mpsc::Receiver<String>>>,
    snapshot: AtomicU64,
    status: Mutex<Option<u16>>,
    asked: AtomicU64,
}

async fn exchange(snapshot: u64) -> (Arc<Exchange>, mpsc::Sender<String>, Binance) {
    let (send, lines) = mpsc::channel(100);
    let new = Exchange {
        lines: Mutex::new(Some(lines)),
        snapshot: AtomicU64::new(snapshot),
        status: Mutex::default(),
        asked: AtomicU64::new(0),
    };
    let state = Arc::new(new);
    let stream = |State(s): State<Arc<Exchange>>, up: WebSocketUpgrade| async move {
        let lines = s.lines.lock().unwrap().take();
        up.on_upgrade(async move |mut socket| {
            let Some(mut lines) = lines else { return };
            while let Some(line) = lines.recv().await {
                if socket.send(Message::Text(line.into())).await.is_err() {
                    return;
                }
            }
        })
    };
    let rest = |State(s): State<Arc<Exchange>>, request: Request<Body>| async move {
        s.asked.fetch_add(1, Ordering::SeqCst);
        if let Some(status) = *s.status.lock().unwrap() {
            return (StatusCode::from_u16(status).unwrap(), [("Retry-After", "60")]).into_response();
        }
        match request.uri().path() {
            "/api/v3/depth" => {
                let last = s.snapshot.load(Ordering::SeqCst);
                format!(r#"{{"lastUpdateId":{last},"bids":[["100.0","1"],["99.5","2"]],"asks":[["100.5","3"]]}}"#)
                    .into_response()
            }
            "/api/v3/klines" => {
                assert_eq!(request.uri().query(), Some("symbol=BTCUSDT&interval=1h&limit=2&endTime=7199999"));
                r#"[[3600000,"1.0","3.0","0.5","2.0","12.5",7199999,"0",7,"8.0","0","0"]]"#.into_response()
            }
            "/api/v3/exchangeInfo" => r#"{"symbols":[
                {"symbol":"WBTCUSDT","baseAsset":"WBTC","quoteAsset":"USDT"},
                {"symbol":"BTCUSDT","baseAsset":"BTC","quoteAsset":"USDT"},
                {"symbol":"ETHUSDT","baseAsset":"ETH","quoteAsset":"USDT"}]}"#
                .into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    };
    let router = Router::new().route("/stream", get(stream)).fallback(rest).with_state(state.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (state, send, Binance::this_computer(port))
}

fn change(first: u64, last: u64, bid: &str, size: &str) -> String {
    format!(
        r#"{{"stream":"x","data":{{"e":"depthUpdate","E":5,"s":"BTCUSDT","U":{first},"u":{last},"b":[["{bid}","{size}"]],"a":[]}}}}"#
    )
}

fn trade(id: u64, maker: bool) -> String {
    format!(
        r#"{{"stream":"x","data":{{"e":"aggTrade","E":9,"s":"BTCUSDT","a":{id},"p":"100.5","q":"0.25","f":1,"l":1,"T":8,"m":{maker},"M":true}}}}"#
    )
}

async fn next(events: &mut mpsc::Receiver<Event>) -> Event {
    timeout(Duration::from_secs(10), events.recv()).await.expect("in time").expect("still open")
}

fn best_bid(event: Event) -> (f64, f64) {
    let Event::Book { bids, .. } = event else { panic!("{event:?}") };
    (bids[0].price, bids[0].size)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_book_follows_the_changes_and_starts_again_after_a_gap() {
    let (state, send, binance) = exchange(10).await;
    let mut events = binance.watch("BTCUSDT").unwrap();
    // The first is older than the snapshot, the second overlaps it.
    send.send(change(5, 8, "101.0", "9")).await.unwrap();
    assert_eq!(best_bid(next(&mut events).await), (100.0, 1.0));
    send.send(change(9, 11, "100.2", "4")).await.unwrap();
    assert_eq!(best_bid(next(&mut events).await), (100.2, 4.0));
    send.send(change(12, 12, "100.2", "0.000")).await.unwrap();
    assert_eq!(best_bid(next(&mut events).await), (100.0, 1.0));

    state.snapshot.store(20, Ordering::SeqCst);
    send.send(change(15, 21, "100.4", "7")).await.unwrap();
    assert_eq!(next(&mut events).await, Event::Gap(Reason::Missed));
    assert_eq!(best_bid(next(&mut events).await), (100.4, 7.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn trades_tell_who_caused_them() {
    let (_state, send, binance) = exchange(10).await;
    let mut events = binance.watch("BTCUSDT").unwrap();
    for line in [trade(1, true), trade(2, false), trade(2, false), "nonsense".into(), trade(4, false)] {
        send.send(line).await.unwrap();
    }
    let mut sides = vec![];
    for _ in 0..4 {
        match next(&mut events).await {
            Event::Trade { time: 8, price: 100.5, size: 0.25, aggressor, .. } => sides.push(Some(aggressor)),
            Event::Gap(Reason::Missed) => sides.push(None),
            other => panic!("{other:?}"),
        }
    }
    // A buyer who waited in the book was hit by a seller.
    assert_eq!(sides, [Some(Side::Sell), Some(Side::Buy), None, Some(Side::Buy)]);
    drop(send);
    assert_eq!(next(&mut events).await, Event::Gap(Reason::Connection));
}

#[tokio::test(flavor = "multi_thread")]
async fn candles_and_symbols_of_crypto() {
    let (state, _send, binance) = exchange(10).await;
    let bars = binance.bars("BTCUSDT", Timeframe::H1, Some(7_200_000), 2).await.unwrap();
    assert_eq!((bars.len(), bars[0].time, bars[0].volume, bars[0].closed), (1, 3_600_000, Some(12.5), true));
    let found = binance.search("btc/usd").await.unwrap();
    assert_eq!(found.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["BTCUSDT", "WBTCUSDT"]);
    for bad in ["btcusdt", "BTC&limit=1", "../x", ""] {
        assert_eq!(binance.bars(bad, Timeframe::H1, None, 1).await, Err(Failure::UnknownInstrument));
        assert!(binance.watch(bad).is_err());
    }
    // It asks for a pause, so nothing more is sent.
    *state.status.lock().unwrap() = Some(429);
    let asked = state.asked.load(Ordering::SeqCst);
    for _ in 0..3 {
        assert_eq!(binance.bars("BTCUSDT", Timeframe::H1, None, 1).await, Err(Failure::Limited));
    }
    assert_eq!(state.asked.load(Ordering::SeqCst), asked + 1);
}

/// A key store that waits until the user unlocks it.
#[derive(Default)]
struct Slow {
    open: AtomicBool,
    removed: AtomicBool,
    inner: Memory,
}

impl Slow {
    fn wait(&self) {
        while !self.open.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Vault for Arc<Slow> {
    fn read(&self, id: Id) -> Result<Option<Secret>, Locked> {
        self.wait();
        self.inner.read(id)
    }
    fn write(&self, id: Id, secret: &Secret) -> Result<(), Locked> {
        self.wait();
        self.inner.write(id, secret)
    }
    fn remove(&self, id: Id) -> Result<(), Locked> {
        self.wait();
        let done = self.inner.remove(id);
        self.removed.store(true, Ordering::Relaxed);
        done
    }
}

#[tokio::test]
async fn a_store_that_answers_late_keeps_nothing_against_the_word() {
    let (_fake, address) = Fake::start().await;
    let slow = Arc::new(Slow::default());
    let hub = Hub::new(Arc::new(slow.clone()), address);
    assert_eq!(hub.connect(access(PASSWORD)).await, Ok(Kept::UntilExit));
    slow.open.store(true, Ordering::Relaxed);
    while !slow.removed.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(slow.inner.read(Id::Capital).unwrap().is_none());
    assert_eq!(hub.connect(access(PASSWORD)).await, Ok(Kept::System));
    assert!(slow.inner.read(Id::Capital).unwrap().is_some());
}
