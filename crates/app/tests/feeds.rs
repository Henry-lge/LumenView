//! The calls for data sources, with an invented Capital.com on this computer.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use lumenview::{EnvHint, Server};
use lumenview_core::{App, Options, Simulator};
use serde_json::{Value, json};
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:4321";
const SECRETS: [&str; 3] = ["someone@example.com", "the-key", "pass-of-the-key"];

type Seen = Arc<Mutex<Vec<String>>>;

async fn capital(seen: Seen, request: Request<Body>) -> Response {
    let line = format!("{} {}", request.method(), request.uri());
    seen.lock().unwrap().push(line.clone());
    match line.as_str() {
        "POST /api/v1/session" => {
            let body = to_bytes(request.into_body(), 1000).await.unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            if body["password"] != SECRETS[2] {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            ([("CST", "c"), ("X-SECURITY-TOKEN", "x")], "{}").into_response()
        }
        "GET /api/v1/markets?epics=EURUSD" => {
            r#"{"markets":[{"epic":"EURUSD","instrumentName":"EUR/USD","bid":1.06835}]}"#.into_response()
        }
        l if l.starts_with("GET /api/v1/clientsentiment") => r#"{"clientSentiments":[
            {"marketId":"EURUSD","longPositionPercentage":27,"shortPositionPercentage":73}]}"#
            .into_response(),
        _ => "{}".into_response(),
    }
}

struct Page {
    router: Router,
    cookie: String,
}

impl Page {
    /// The answer as text, too, to look for secrets.
    async fn ask(&self, name: &str, body: Value) -> (u16, Value, String) {
        let request = Request::post(format!("/api/{name}"))
            .header(header::HOST, HOST)
            .header(header::ORIGIN, format!("http://{HOST}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, &self.cookie)
            .body(Body::from(body.to_string()));
        let r = self.router.clone().oneshot(request.unwrap()).await.unwrap();
        let status = r.status().as_u16();
        if let Some(cookie) = r.headers().get(header::SET_COOKIE) {
            return (status, json!(cookie.to_str().unwrap().split(';').next()), String::new());
        }
        let text = String::from_utf8(to_bytes(r.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
        (status, serde_json::from_str(&text).unwrap_or_default(), text)
    }

    /// No answer may ever hold what was entered.
    async fn say(&self, name: &str, body: Value) -> (u16, Value) {
        let (status, value, text) = self.ask(name, body).await;
        for secret in SECRETS {
            assert!(!text.contains(secret), "{name}: {text}");
        }
        (status, value)
    }
}

async fn open() -> (Page, Seen) {
    let seen = Seen::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let s = seen.clone();
    let router = Router::new().fallback(move |r| capital(s.clone(), r));
    tokio::spawn(async move { axum::serve(listener, router).await });
    // Nobody logs in, so its address does not matter.
    let simulator = Some(Simulator { server: "Simulation-Demo".into(), address: "127.0.0.1:9".into() });
    let app = App::new(Options { simulator, ..Options::default() }).unwrap();
    let env = EnvHint { server: None, open_permissions: false, problem: false };
    // The simulation stays away from the key store even if it is told to use it.
    let server = Server::new(app, HOST.parse().unwrap(), env, None).with_key_store().capital_at(port);
    let code = server.start_url().split_once("#start=").unwrap().1.to_owned();
    let mut page = Page { router: server.router(), cookie: String::new() };
    page.cookie = page.ask("session", json!({ "code": code })).await.1.as_str().unwrap().to_owned();
    (page, seen)
}

fn access(password: &str) -> Value {
    json!({ "login": SECRETS[0], "key": format!(" {}\n", SECRETS[1]), "password": password })
}

#[tokio::test]
async fn an_access_is_tested_used_and_removed() {
    let (page, seen) = open().await;
    let (_, state) = page.say("feeds/state", json!({})).await;
    assert_eq!((&state["capital"]["state"], &state["mt5"]["volume"]), (&json!("off"), &json!("ticks")));

    let wrong = page.say("feeds/capital/connect", access("wrong")).await;
    assert_eq!(wrong, (422, json!({ "code": "rejected" })));

    let symbols = json!(["EURUSD", "XAUUSD", "AAPL"]);
    let tried = json!({ "access": access(SECRETS[2]), "symbols": symbols });
    let (status, checked) = page.say("feeds/capital/test", tried).await;
    assert_eq!(
        (status, &checked["price"], &checked["reading"]["shares"][0]["long"]),
        (200, &json!(1.06835), &json!(27.0))
    );
    assert_eq!(page.say("feeds/state", json!({})).await.1["capital"]["state"], "off", "a test keeps nothing");

    assert_eq!(page.say("feeds/capital/connect", access(SECRETS[2])).await, (200, json!("system")));
    let (_, state) = page.say("feeds/state", json!({})).await;
    assert_eq!(
        (&state["capital"]["state"], &state["capital"]["account"]),
        (&json!("ready"), &json!("so…@example.com"))
    );

    let (_, got) = page.say("feeds/sentiment", json!({ "symbols": symbols })).await;
    assert_eq!((&got["shares"][0]["symbol"], &got["shares"][0]["short"]), (&json!("EURUSD"), &json!(73.0)));
    assert_eq!((&got["missing"], &got["unknown"]), (&json!(["XAUUSD"]), &json!(["AAPL"])));
    assert!(got["at"].as_i64().unwrap() > 1_700_000_000_000);

    assert_eq!(page.say("feeds/capital/remove", json!({})).await, (200, Value::Null));
    assert_eq!(page.say("feeds/sentiment", json!({ "symbols": symbols })).await, (422, json!({ "code": "rejected" })));
    let allowed =
        ["POST /api/v1/session", "DELETE /api/v1/session", "GET /api/v1/markets?", "GET /api/v1/clientsentiment?"];
    for line in seen.lock().unwrap().iter() {
        assert!(allowed.iter().any(|a| line.starts_with(a)), "{line}");
    }
}

#[tokio::test]
async fn an_ai_hears_why_it_gets_nothing() {
    let (page, _) = open().await;
    page.say("feeds/capital/connect", access(SECRETS[2])).await;
    let (_, told, text) = page.ask("feeds/ai", json!({})).await;
    assert_eq!((&told["capital"]["state"], &told["capital"]["withheld"]), (&json!("ready"), &json!(true)));
    assert!(!text.contains("example.com") && !text.contains("account"), "{text}");
}

#[tokio::test]
async fn too_many_symbols_are_refused() {
    let (page, seen) = open().await;
    let many: Vec<_> = (0..201).map(|i| format!("S{i}")).collect();
    assert_eq!(page.say("feeds/sentiment", json!({ "symbols": many })).await.0, 422);
    assert!(seen.lock().unwrap().is_empty());
}
