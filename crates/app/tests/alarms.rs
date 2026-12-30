//! Quotes that only alarms need, from a simulated broker.

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use http_body_util::BodyExt;
use lumenview::{EnvHint, Server};
use lumenview_core::{App, Options, Simulator, Stream};
use mt5_sim::{Config, Server as Broker};
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};
use tower::ServiceExt;

const BROKER: &str = "Simulation-Demo";
const HOST: &str = "127.0.0.1:4321";
/// Not in the watchlist and in no chart.
const RARE: &str = "TEST001";
const OTHER: &str = "TEST002";

struct Page {
    router: Router,
    cookie: String,
}

impl Page {
    async fn ask(&self, name: &str, body: Value) -> (u16, Value) {
        let request = Request::post(format!("/api/{name}"))
            .header(header::HOST, HOST)
            .header(header::ORIGIN, format!("http://{HOST}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, &self.cookie)
            .body(Body::from(body.to_string()));
        let r = self.router.clone().oneshot(request.unwrap()).await.unwrap();
        let status = r.status().as_u16();
        if let Some(cookie) = r.headers().get(header::SET_COOKIE) {
            return (status, json!(cookie.to_str().unwrap().split(';').next()));
        }
        (status, serde_json::from_slice(&r.into_body().collect().await.unwrap().to_bytes()).unwrap_or_default())
    }

    async fn ok(&self, name: &str, body: Value) {
        let (status, answer) = self.ask(name, body).await;
        assert!((200..300).contains(&status), "{name}: {status} {answer}");
    }

    async fn login(&self) {
        self.ok("login", json!({"server": BROKER, "login": 1000, "password": "simulation"})).await;
    }

    async fn watch(&self, symbols: &[&str]) {
        self.ok("watch", json!({ "symbols": symbols })).await;
    }
}

/// Waits for a quote, with this bid if there is one.
async fn hears(stream: &Stream, symbol: &str, bid: Option<f64>) {
    let found = async {
        while !stream.next().await.quotes.iter().any(|q| &*q.symbol == symbol && bid.is_none_or(|b| q.bid == b)) {}
    };
    timeout(Duration::from_secs(20), found).await.unwrap_or_else(|_| panic!("no quote of {symbol} {bid:?}"));
}

/// Other quotes arrive for a while, but none of this symbol.
async fn misses(stream: &Stream, symbol: &str) {
    let mut others = 0;
    let _ = timeout(Duration::from_secs(1), async {
        loop {
            let quotes = stream.next().await.quotes;
            assert!(quotes.iter().all(|q| &*q.symbol != symbol), "{symbol} still comes");
            others += quotes.len();
        }
    })
    .await;
    assert!(others > 0, "nothing arrived at all");
}

#[tokio::test]
async fn alarms_keep_their_quotes_until_the_user_logs_out() {
    let broker = Broker::start(Config { tick_every: Duration::from_millis(50), ..Config::demo(1000, "simulation") })
        .await
        .unwrap();
    let simulator = Some(Simulator { server: BROKER.into(), address: broker.addr() });
    let app = App::new(Options { simulator, ..Options::default() }).unwrap();
    let env = EnvHint { server: None, open_permissions: false, problem: false };
    let server = Server::new(app.clone(), HOST.parse().unwrap(), env, None);
    let code = server.start_url().split_once("#start=").unwrap().1.to_owned();
    let mut page = Page { router: server.router(), cookie: String::new() };
    page.cookie = page.ask("session", json!({ "code": code })).await.1.as_str().unwrap().to_owned();
    let (_, refused) = page.ask("login", json!({"server": BROKER, "login": 1000, "password": "simulation"})).await;
    if let Some(sha256) = refused["certificate"]["sha256"].as_str() {
        app.trust(BROKER, sha256).unwrap();
        page.login().await;
    }

    misses(&app.open_stream(), RARE).await;
    page.watch(&[RARE]).await;
    let stream = app.open_stream();
    hears(&stream, RARE, None).await;

    // A price that only the new connection can tell.
    let logins = broker.logins();
    broker.refuse(true);
    broker.drop_connections();
    broker.set_price(RARE, 42.0, 42.5);
    broker.refuse(false);
    hears(&stream, RARE, Some(42.0)).await;
    assert!(broker.logins() > logins);

    // The next login knows nothing of the old list, and its end changes nothing there.
    page.ok("logout", json!({})).await;
    page.login().await;
    misses(&app.open_stream(), RARE).await;
    page.watch(&[OTHER]).await;
    let stream = app.open_stream();
    hears(&stream, OTHER, None).await;
    misses(&stream, RARE).await;

    // A new list takes the place of the one before.
    page.watch(&[RARE]).await;
    broker.set_price(RARE, 43.0, 43.5);
    hears(&stream, RARE, Some(43.0)).await;
    page.watch(&[]).await;
    // What was still on its way.
    sleep(Duration::from_millis(300)).await;
    stream.next().await;
    broker.set_price(RARE, 44.0, 44.5);
    misses(&stream, RARE).await;
}
