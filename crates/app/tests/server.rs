use axum::Router;
use axum::body::Body;
use axum::http::{Request, Response, header};
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use lumenview::{EnvHint, Server};
use lumenview_core::{App, Options};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:4321";
const ORIGIN: &str = "http://127.0.0.1:4321";

struct Setup {
    router: Router,
    code: String,
}

fn setup(host: &str) -> Setup {
    let env = EnvHint { server: Some("Broker-Demo".into()), open_permissions: true, problem: false };
    let server = Server::new(App::new(Options::default()).unwrap(), host.parse().unwrap(), env, None);
    let code = server.start_url().split_once("#start=").unwrap().1.to_owned();
    Setup { router: server.router(), code }
}

async fn send(router: &Router, path: &str, body: String, headers: &[(header::HeaderName, &str)]) -> Response<Body> {
    let mut request = Request::post(path);
    for (name, value) in headers {
        request = request.header(name, *value);
    }
    router.clone().oneshot(request.body(Body::from(body)).unwrap()).await.unwrap()
}

/// Uses the start link and returns the cookie.
async fn open(s: &Setup, host: &str) -> String {
    let headers =
        [(header::HOST, host), (header::ORIGIN, &format!("http://{host}")), (header::CONTENT_TYPE, "application/json")];
    let r = send(&s.router, "/api/session", format!(r#"{{"code":"{}"}}"#, s.code), &headers).await;
    assert_eq!(r.status(), 204);
    let cookie = r.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.ends_with("; Path=/; HttpOnly; SameSite=Strict"));
    cookie.split(';').next().unwrap().to_owned()
}

async fn ask(s: &Setup, cookie: &str, path: &str, body: String) -> (u16, serde_json::Value) {
    let headers = [
        (header::HOST, HOST),
        (header::ORIGIN, ORIGIN),
        (header::CONTENT_TYPE, "application/json"),
        (header::COOKIE, cookie),
    ];
    let r = send(&s.router, path, body, &headers).await;
    let status = r.status().as_u16();
    let body = r.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap_or_default())
}

#[tokio::test]
async fn foreign_requests_are_refused() {
    let s = setup(HOST);
    let cookie = &open(&s, HOST).await;
    let own = [
        (header::HOST, HOST),
        (header::ORIGIN, ORIGIN),
        (header::CONTENT_TYPE, "application/json"),
        (header::COOKIE, cookie),
    ];
    let cases: [(&str, usize, Option<&str>, u16); 9] = [
        ("own page", 0, Some(HOST), 200),
        ("other origin", 1, Some("https://evil.example"), 403),
        ("other port", 1, Some("http://127.0.0.1:1"), 403),
        ("no origin", 1, None, 403),
        ("rebound host", 0, Some("evil.example"), 403),
        ("localhost name", 0, Some("localhost:4321"), 403),
        ("no cookie", 3, None, 401),
        ("wrong cookie", 3, Some("lumenview_4321=x"), 401),
        ("form post", 2, Some("text/plain"), 415),
    ];
    for (name, change, to, want) in cases {
        let mut headers = own.to_vec();
        match to {
            Some(value) => headers[change].1 = value,
            None => drop(headers.remove(change)),
        }
        let r = send(&s.router, "/api/state", "{}".into(), &headers).await;
        assert_eq!(r.status(), want, "{name}");
        assert_eq!(r.headers()["x-frame-options"], "DENY", "{name}");
        let policy = r.headers()["content-security-policy"].to_str().unwrap();
        assert!(policy.contains("script-src 'self' 'wasm-unsafe-eval';") && policy.starts_with("default-src 'none'"));
    }
    // The page itself needs the right host, too.
    let page = Request::get("/").header(header::HOST, "evil.example").body(Body::empty()).unwrap();
    assert_eq!(s.router.clone().oneshot(page).await.unwrap().status(), 403);
}

#[tokio::test]
async fn the_start_code_works_once() {
    let s = setup(HOST);
    let headers = [(header::HOST, HOST), (header::ORIGIN, ORIGIN), (header::CONTENT_TYPE, "application/json")];
    let wrong = send(&s.router, "/api/session", r#"{"code":""}"#.into(), &headers).await;
    assert_eq!(wrong.status(), 401);
    open(&s, HOST).await;
    for code in [s.code.as_str(), ""] {
        let again = send(&s.router, "/api/session", format!(r#"{{"code":"{code}"}}"#), &headers).await;
        assert_eq!(again.status(), 401);
    }
}

#[tokio::test]
async fn calls() {
    let s = setup(HOST);
    let cookie = &open(&s, HOST).await;
    let (status, v) = ask(&s, cookie, "/api/state", "{}".into()).await;
    assert_eq!((status, &v["state"]["phase"]), (200, &"loggedOut".into()));
    assert_eq!(v["env"], serde_json::json!({"server": "Broker-Demo", "openPermissions": true, "problem": false}));
    assert_eq!(v["state"]["clockOffset"], serde_json::Value::Null);

    assert_eq!(ask(&s, cookie, "/api/state", "{".into()).await.0, 400);
    assert_eq!(ask(&s, cookie, "/api/symbols", "{}".into()).await, (422, serde_json::json!({"code": "loggedOut"})));
    let watch = |n: usize| serde_json::json!({ "symbols": vec!["EURUSD"; n] }).to_string();
    assert_eq!(ask(&s, cookie, "/api/watch", watch(1)).await, (422, serde_json::json!({"code": "notConnected"})));
    assert_eq!(ask(&s, cookie, "/api/watch", watch(51)).await, (422, serde_json::json!({"code": "input"})));
    let empty = r#"{"server":"","login":1,"password":"x"}"#;
    assert_eq!(ask(&s, cookie, "/api/login", empty.into()).await, (422, serde_json::json!({"code": "input"})));
    assert_eq!(ask(&s, cookie, "/api/login/env", "{}".into()).await.0, 422);
    assert_eq!(ask(&s, cookie, "/api/accounts", "{}".into()).await, (200, serde_json::json!([])));
    assert_eq!(ask(&s, cookie, "/api/login/known", r#"{"id":"x","password":"y"}"#.into()).await.0, 422);
    let big = format!(r#"{{"query":"{}"}}"#, "x".repeat(70_000));
    assert_eq!(ask(&s, cookie, "/api/search", big).await.0, 413);
}

#[tokio::test]
async fn analysis_needs_an_account() {
    let s = setup(HOST);
    let cookie = &open(&s, HOST).await;
    for path in ["/api/analysis", "/api/analysis/overlays"] {
        let ask = |body: &str| ask(&s, cookie, path, body.into());
        let refused = (422, serde_json::json!({"code": "notConnected"}));
        assert_eq!(ask(r#"{"symbol":"EURUSD","timeframe":"H1"}"#).await, refused);
        assert_eq!(ask(r#"{"symbol":"EURUSD","timeframe":"H9"}"#).await.0, 400);
    }
    let study = |body: &str| ask(&s, cookie, "/api/analysis/study", body.into());
    assert_eq!(study(r#"{"tool":"exposure"}"#).await, (422, serde_json::json!({"code": "notConnected"})));
    assert_eq!(study(r#"{"tool":"nothing"}"#).await.0, 400);
    for path in ["/api/analysis/events", "/api/analysis/eventLog"] {
        let refused = (422, serde_json::json!({"code": "notConnected"}));
        assert_eq!(ask(&s, cookie, path, r#"{"symbol":"EURUSD","days":7}"#.into()).await, refused);
        assert_eq!(ask(&s, cookie, path, r#"{"symbol":"EURUSD"}"#.into()).await.0, 400);
    }
}

#[tokio::test]
async fn settings_of_the_interface_are_kept_as_they_are() {
    let s = setup(HOST);
    let cookie = &open(&s, HOST).await;
    for (name, limit) in
        [("pine", 1 << 20), ("layouts", 4 << 20), ("analysis", (64 << 10) - 64), ("appearance", (64 << 10) - 64)]
    {
        let path = &format!("/api/settings/{name}");
        let value = serde_json::json!({"list": [{"name": "Ä", "source": "x".repeat(limit - 100)}]});
        let body = serde_json::json!({ "value": value }).to_string();
        assert_eq!(ask(&s, cookie, path, body).await.0, 200);
        assert_eq!(ask(&s, cookie, "/api/state", "{}".into()).await.1["settings"][name], value);
        let too_big = serde_json::json!({ "value": "x".repeat(limit + 100) }).to_string();
        assert_eq!(ask(&s, cookie, path, too_big).await.0, 413);
        assert_eq!(ask(&s, cookie, path, r#"{"value":null}"#.into()).await.0, 200);
        assert!(ask(&s, cookie, "/api/state", "{}".into()).await.1["settings"].get(name).is_none());
    }
}

#[tokio::test]
async fn orders_ask_until_the_user_says_otherwise() {
    let s = setup(HOST);
    let cookie = &open(&s, HOST).await;
    let path = "/api/settings/confirmation";
    let now =
        async || ask(&s, cookie, "/api/state", "{}".into()).await.1["settings"].get("confirmFreeAccounts").cloned();
    let say = async |body: &str| ask(&s, cookie, path, body.into()).await.0;
    assert_eq!(now().await, None);
    assert_eq!(say(r#"{"accountId":"demo","without":true}"#).await, 200);
    assert_eq!(now().await, Some(serde_json::json!(["demo"])));
    // Never for all accounts at once.
    let long = format!(r#"{{"accountId":"{}","without":true}}"#, "x".repeat(101));
    for body in [r#"{"without":true}"#, r#"{"accountId":"","without":true}"#, r#"{"accountId":"a","without":1}"#, &long]
    {
        assert_eq!(say(body).await, 400, "{body}");
    }
    assert_eq!(say(r#"{"accountId":"real","without":false}"#).await, 200);
    assert_eq!(now().await, Some(serde_json::json!(["demo"])));
    assert_eq!(say(r#"{"accountId":"demo","without":false}"#).await, 200);
    assert_eq!(now().await, None);
}

#[tokio::test]
async fn trade_calls_need_an_account_and_exact_names() {
    let s = setup(HOST);
    let cookie = &open(&s, HOST).await;
    let order = r#"{"clientOrderId":"1","symbol":"EURUSD","side":"buy","kind":"market","volume":0.01"#;
    let place = format!(r#"{{"accountId":"x","order":{order}}}}}"#);
    let offline = (422, serde_json::json!({"code": "notConnected"}));
    assert_eq!(ask(&s, cookie, "/api/trade/place", place).await, offline);
    let misspelt = format!(r#"{{"accountId":"x","order":{order},"stopLoss":1}}}}"#);
    assert_eq!(ask(&s, cookie, "/api/trade/place", misspelt).await.0, 400);
    for name in ["cancel", "close"] {
        let body = r#"{"accountId":"x","ticket":"1"}"#;
        assert_eq!(ask(&s, cookie, &format!("/api/trade/{name}"), body.into()).await.0, 422, "{name}");
        // A misspelt volume must not close everything.
        let body = r#"{"accountId":"x","ticket":"1","lots":0.01}"#;
        assert_eq!(ask(&s, cookie, &format!("/api/trade/{name}"), body.into()).await.0, 400, "{name}");
    }
    assert_eq!(ask(&s, cookie, "/api/trade/closeAll", "{}".into()).await.0, 404);
}

#[tokio::test]
async fn events_need_origin_and_cookie() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let s = setup(&host);
    let cookie = open(&s, &host).await;
    let router = s.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await });
    let dial = async |origin: &str, cookie: &str| {
        let mut request = format!("ws://{host}/api/events").into_client_request().unwrap();
        request.headers_mut().insert(header::ORIGIN, origin.parse().unwrap());
        request.headers_mut().insert(header::COOKIE, cookie.parse().unwrap());
        tokio_tungstenite::connect_async(request).await.map(|(socket, _)| socket)
    };
    let origin = format!("http://{host}");
    assert!(dial("https://evil.example", &cookie).await.is_err());
    assert!(dial(&origin, "lumenview_1=x").await.is_err());
    let mut socket = dial(&origin, &cookie).await.unwrap();
    let Message::Text(first) = socket.next().await.unwrap().unwrap() else { panic!("no text") };
    let first: serde_json::Value = serde_json::from_str(&first).unwrap();
    assert_eq!(first["state"]["phase"], "loggedOut");
    // Unknown charts are ignored, nonsense ends the connection.
    socket.send(Message::text(r#"{"symbol":"EURUSD","timeframe":"M1"}"#)).await.unwrap();
    socket.send(Message::text("nonsense")).await.unwrap();
    while let Some(Ok(m)) = socket.next().await {
        assert!(m.is_close() || m.is_text());
    }
}
