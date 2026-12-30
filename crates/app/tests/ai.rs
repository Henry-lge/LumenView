//! An AI and the interface at the same program, with a simulated broker.

use std::time::Duration;

use axum::http::header;
use futures_util::{SinkExt, StreamExt};
use lumenview::{EnvHint, Server, ai::Ai};
use lumenview_api::Core;
use lumenview_core::{App, Options, Simulator};
use mt5_sim::{Config, Server as Broker, Trading};
use rmcp::model::{CallToolRequestParams, ClientConfig};
use rmcp::service::RunningService;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

const BROKER: &str = "Simulation-Demo";

struct Setup {
    host: String,
    cookie: String,
    ai: RunningService<RoleClient, ClientConfig>,
    mcp: String,
    token: String,
    app: App,
    broker: Broker,
}

/// One request as the page sends it, with `auth` as one more header.
async fn post(host: &str, path: &str, auth: &str, body: &str) -> (u16, String) {
    let mut socket = TcpStream::connect(host).await.unwrap();
    let length = body.len();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nContent-Type: application/json\r\n\
         {auth}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    );
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    socket.read_to_string(&mut answer).await.unwrap();
    (answer[9..12].parse().unwrap(), answer)
}

async fn setup() -> Setup {
    with(Config::demo(1000, "simulation")).await
}

async fn with(config: Config) -> Setup {
    // For the client of this test alone.
    let _ = (*lumenview_sources::crypto_provider()).clone().install_default();
    let config = Config { tick_every: Duration::from_millis(50), ..config };
    let broker = Broker::start(config).await.unwrap();
    let simulator = Some(Simulator { server: BROKER.into(), address: broker.addr() });
    let app = App::new(Options { simulator, ..Options::default() }).unwrap();
    let ai = Ai::start(&app, Default::default()).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let env = EnvHint { server: None, open_permissions: false, problem: false };
    let server = Server::new(app.clone(), addr, env, Some(ai));
    let code = server.start_url().split_once("#start=").unwrap().1.to_owned();
    let router = server.router();
    tokio::spawn(async move { axum::serve(listener, router).await });

    let host = addr.to_string();
    let (_, answer) = post(&host, "/api/session", "X: x", &json!({ "code": code }).to_string()).await;
    let cookie =
        answer.lines().find_map(|l| l.strip_prefix("set-cookie: ")).unwrap().split(';').next().unwrap().to_owned();
    let mut s = Asker { host: &host, cookie: &cookie };
    s.login(&app).await;
    let view = s.ask("ai/state", json!({})).await;
    let (mcp, token) = (view["url"].as_str().unwrap().to_owned(), view["token"].as_str().unwrap().to_owned());
    let config = StreamableHttpClientTransportConfig::with_uri(mcp.clone()).auth_header(&token);
    let ai = ClientConfig::default().serve(StreamableHttpClientTransport::from_config(config)).await.unwrap();
    Setup { host, cookie, ai, mcp, token, app, broker }
}

struct Asker<'a> {
    host: &'a str,
    cookie: &'a str,
}

impl Asker<'_> {
    async fn raw(&self, name: &str, body: Value) -> (u16, Value) {
        let auth = format!("Cookie: {}", self.cookie);
        let (status, answer) = post(self.host, &format!("/api/{name}"), &auth, &body.to_string()).await;
        (status, serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap_or_default())
    }
    async fn ask(&self, name: &str, body: Value) -> Value {
        let (status, value) = self.raw(name, body).await;
        assert_eq!(status, 200, "{name}: {value}");
        value
    }
    async fn login(&mut self, app: &App) {
        let login = json!({"server": BROKER, "login": 1000, "password": "simulation"});
        let (status, value) = self.raw("login", login.clone()).await;
        if status != 200 {
            app.trust(BROKER, value["certificate"]["sha256"].as_str().unwrap()).unwrap();
            self.ask("login", login).await;
        }
    }
}

impl Setup {
    fn user(&self) -> Asker<'_> {
        Asker { host: &self.host, cookie: &self.cookie }
    }
    async fn tool(&self, name: &'static str, args: Value) -> Value {
        let params = CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
        let r = self.ai.call_tool(params).await.unwrap();
        r.structured_content.clone().unwrap_or_else(|| panic!("{name}: {r:?}"))
    }
    async fn allow(&self) -> String {
        let a = self.user().ask("ai/state", json!({})).await["accountId"].as_str().unwrap().to_owned();
        let mut policy = self.user().ask("ai/state", json!({})).await["status"]["policy"].clone();
        policy["enabled"] = json!(true);
        policy["symbols"] = json!(["EURUSD"]);
        policy["maxOpen"] = json!(3);
        policy["maxVolume"] = json!(0.01);
        self.user().ask("ai/policy", json!({"accountId": a, "policy": policy})).await;
        a
    }
    async fn order(&self, id: &str) -> Value {
        let bid = self.tool("get_quote", json!({"symbol": "EURUSD"})).await["quote"]["bid"].as_f64().unwrap();
        let sl = ((bid - 0.005) * 1e5).round() / 1e5;
        let order =
            json!({"clientOrderId": id, "symbol": "EURUSD", "side": "buy", "kind": "market", "volume": 0.01, "sl": sl});
        self.tool("place_order", order).await
    }
}

#[tokio::test]
async fn trades_only_while_the_user_allows_it() {
    let s = setup().await;
    assert_eq!(s.order("1").await["error"]["code"], "tradingDisabled");
    let a = s.allow().await;
    let next = s.tool("wait_for_events", json!({"seconds": 1, "kinds": []})).await["next"].clone();
    let placed = s.order("2").await;
    assert_eq!(placed["result"]["status"], "filled", "{placed}");
    let ticket = placed["result"]["ticket"].as_str().unwrap();
    let events = s.tool("wait_for_events", json!({"after": next, "seconds": 5})).await;
    assert!(!events["events"].as_array().unwrap().is_empty(), "{events}");
    assert!(s.app.positions(&a).await.unwrap().iter().any(|p| p.ticket == ticket));

    // The emergency stop works at once, and also without a window.
    s.user().ask("ai/stop", json!({})).await;
    assert_eq!(s.order("3").await["error"]["code"], "tradingDisabled");
    assert_eq!(s.tool("close_position", json!({"ticket": ticket})).await["error"]["code"], "tradingDisabled");
    s.user().ask("ai/resume", json!({})).await;
    // The permission does not come back by itself, but its limits are kept.
    assert_eq!(s.order("4").await["error"]["code"], "tradingDisabled");
    let status = s.user().ask("ai/state", json!({})).await["status"].clone();
    assert_eq!((&status["stopped"], &status["policy"]["enabled"]), (&json!(false), &json!(false)));
    assert_eq!(status["policy"]["maxOpen"], 3);
    s.allow().await;
    let placed = s.order("4").await;
    assert_eq!(placed["result"]["status"], "filled", "{placed}");

    // A new connection keeps the permission, a new login does not.
    s.user().ask("reconnect", json!({})).await;
    assert_eq!(s.user().ask("ai/state", json!({})).await["status"]["policy"]["enabled"], true);
    s.user().ask("logout", json!({})).await;
    assert_eq!(s.user().ask("ai/state", json!({})).await["accountId"], Value::Null);
    let (status, refused) = s.user().raw("ai/policy", json!({"accountId": a, "policy": policy()})).await;
    assert_eq!((status, &refused["code"]), (422, &json!("notFound")));
    // Also with an account from the list, which has the same id.
    s.app.remember_account(BROKER, 1000).unwrap();
    assert_eq!(s.user().ask("accounts", json!({})).await[0]["id"], a);
    s.user().ask("login/known", json!({"id": a, "password": "simulation"})).await;
    let view = s.user().ask("ai/state", json!({})).await;
    assert_eq!(view["accountId"], a);
    assert_eq!(view["status"]["policy"]["enabled"], false);
    assert_eq!(view["status"]["policy"]["maxOpen"], 3);
    assert_eq!(s.order("5").await["error"]["code"], "tradingDisabled");
}

type Window = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

/// The first message that fits, and all before it.
async fn wait_for(window: &mut Window, fits: impl Fn(&Value) -> bool) -> (Value, Vec<Value>) {
    let mut before = Vec::new();
    let found = async {
        loop {
            let Message::Text(text) = window.next().await.unwrap().unwrap() else { continue };
            let news: Value = serde_json::from_str(&text).unwrap();
            if fits(&news) {
                return news;
            }
            before.push(news);
        }
    };
    (timeout(Duration::from_secs(20), found).await.expect("it comes"), before)
}

fn live(news: &Value, symbol: &str) -> bool {
    news["depth"].as_array().is_some_and(|all| all.iter().any(|d| d["symbol"] == symbol && d["state"] == "live"))
}

#[tokio::test]
async fn order_books_belong_to_each_connection_and_to_the_ai() {
    let s = setup().await;
    let dial = async || {
        let mut request = format!("ws://{}/api/events", s.host).into_client_request().unwrap();
        request.headers_mut().insert(header::ORIGIN, format!("http://{}", s.host).parse().unwrap());
        request.headers_mut().insert(header::COOKIE, s.cookie.parse().unwrap());
        tokio_tungstenite::connect_async(request).await.unwrap().0
    };
    let read = async |symbol: &str| s.user().raw("depth/read", json!({"symbol": symbol})).await;
    let nobody = (422, json!({"code": "notFound"}));
    assert_eq!(read("EURUSD").await, nobody);
    assert_eq!(read("nonsense").await, (422, json!({"code": "unknownSymbol"})));

    let (mut one, mut two) = (dial().await, dial().await);
    one.send(Message::text(r#"{"symbol":"EURUSD","timeframe":"M1"}"#)).await.unwrap();
    one.send(Message::text(r#"{"depth":["EURUSD"]}"#)).await.unwrap();
    let (news, _) = wait_for(&mut one, |n| live(n, "EURUSD")).await;
    let book = &news["depth"][0];
    let sizes = [&book["bids"], &book["asks"]].map(|side| side[0]["size"].as_f64().unwrap());
    assert!(sizes.iter().all(|s| *s > 0.0) && book["corrected"] == 0 && book["receivedAt"].is_i64(), "{book}");
    // The chart goes on.
    s.broker.set_price("EURUSD", 1.02, 1.0201);
    wait_for(&mut one, |n| n["chart"]["bars"].as_array().is_some_and(|b| b.last().unwrap()["close"] == 1.02)).await;
    // Another chart leaves the books alone, and too many symbols change nothing.
    one.send(Message::text(r#"{"symbol":"GBPUSD","timeframe":"M1"}"#)).await.unwrap();
    one.send(Message::text(r#"{"depth":["A","B","C","D","E"]}"#)).await.unwrap();
    let both = r#"{"symbol":"XAUUSD","timeframe":"M1","depth":["A","B","C","D","E"]}"#;
    one.send(Message::text(both)).await.unwrap();
    wait_for(&mut one, |n| n["chart"]["symbol"] == "GBPUSD").await;
    s.broker.set_price("EURUSD", 1.03, 1.0301);
    let at = |n: &Value, price: f64| n["depth"].as_array().is_some_and(|d| d[0]["bids"][0]["price"] == price);
    let (_, before) = wait_for(&mut one, |n| at(n, 1.03)).await;
    assert!(before.iter().all(|n| n["chart"]["symbol"] != "XAUUSD"), "{before:?}");
    one.send(Message::text(r#"{"symbol":""}"#)).await.unwrap();

    // Another window with the same symbol: nobody asks the server again.
    two.send(Message::text(r#"{"depth":["EURUSD"]}"#)).await.unwrap();
    wait_for(&mut two, |n| at(n, 1.03)).await;
    assert_eq!(s.broker.depth_asked().len(), 1);
    two.send(Message::text(r#"{"depth":["EURUSD","XAUUSD"]}"#)).await.unwrap();
    wait_for(&mut two, |n| live(n, "XAUUSD")).await;
    // It breaks off without a word.
    drop(two);
    for _ in 0..200 {
        if read("XAUUSD").await == nobody {
            break;
        }
        sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(read("XAUUSD").await, nobody);
    s.broker.set_price("EURUSD", 1.04, 1.0401);
    let (_, before) = wait_for(&mut one, |n| at(n, 1.04)).await;
    let foreign = |n: &&Value| n["depth"].as_array().is_some_and(|all| all.iter().any(|d| d["symbol"] != "EURUSD"));
    assert_eq!(before.iter().find(foreign), None);

    let past = s.user().ask("depth/history", json!({"symbol": "EURUSD", "from": 0})).await;
    let last = past["moments"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((&past["symbol"], &last["known"]), (&json!("EURUSD"), &json!(true)), "{past}");
    assert_eq!(last["bids"][0]["price"], 1.04, "{past}");

    // The AI follows a symbol by asking for it. The window hears nothing of that.
    let told = s.tool("get_depth", json!({"symbol": "GBPUSD", "levels": 2})).await;
    assert_eq!((&told["depth"]["state"], &told["history"]), (&json!("live"), &Value::Null), "{told}");
    assert_eq!(told["depth"]["bids"].as_array().unwrap().len(), 2);
    let told = s.tool("get_depth", json!({"symbol": "GBPUSD", "from": 0, "count": 1})).await;
    assert_eq!((told["history"].as_array().unwrap().len(), &told["history"][0]["known"]), (1, &json!(true)), "{told}");
    assert_eq!(read("GBPUSD").await.0, 200, "it is still followed");
    for wrong in [json!({"symbol": "GBPUSD", "levels": 0}), json!({"symbol": "GBPUSD", "count": 501})] {
        assert_eq!(s.tool("get_depth", wrong).await["error"]["code"], "invalidArgument");
    }
    let none = s.tool("get_depth", json!({"symbol": "TEST001"})).await;
    assert_eq!((&none["depth"]["state"], &none["depth"]["bids"]), (&json!("waiting"), &json!([])));
}

fn policy() -> Value {
    serde_json::to_value(lumenview_guard::Policy { enabled: true, ..Default::default() }).unwrap()
}

#[tokio::test]
async fn the_token_of_the_ai_opens_nothing_of_the_interface() {
    let s = setup().await;
    let own = s.mcp.strip_prefix("http://").unwrap().strip_suffix("/mcp").unwrap();
    for auth in [
        format!("Authorization: Bearer {}", s.token),
        format!("Cookie: {}={}", s.cookie.split_once('=').unwrap().0, s.token),
    ] {
        for name in [
            "ai/state",
            "ai/policy",
            "ai/resume",
            "ai/cancel",
            "ai/acknowledge",
            "trade/dismiss",
            "depth/read",
            "depth/history",
            "remote",
            "trade/place",
            "trade/plan/set",
            "trade/plan/resume",
            "rules",
            "rules/read",
            "rules/set",
            "rules/remove",
            "rules/lift",
            "rules/restart",
            "rules/correct",
            "rules/check",
            "accounts",
            "accounts/forget",
            "login/known",
            "journal",
            "journal/note",
            "journal/tags",
            "plugins",
            "plugins/read",
            "plugins/add",
            "plugins/on",
            "plugins/off",
            "plugins/remove",
            "plugins/run",
            "market",
            "market/read",
            "state",
            "settings/confirmation",
            "notify/state",
            "notify/telegram",
            "notify/webhook",
            "notify/send",
            "archive/state",
            "archive/limits",
            "archive/delete",
            "archive/turn",
            "archive/open",
            "import/begin",
            "import/store",
            "sources/turn",
            "sources/choose",
            "notify/say",
        ] {
            assert_eq!(post(&s.host, &format!("/api/{name}"), &auth, "{}").await.0, 401, "{name}");
            // Nor does its own port have any of this.
            assert_ne!(post(own, &format!("/api/{name}"), &auth, "{}").await.0, 200, "{name}");
        }
        let (name, value) = auth.split_once(": ").unwrap();
        let mut request = format!("ws://{}/api/remote", s.host).into_client_request().unwrap();
        request.headers_mut().insert(header::ORIGIN, format!("http://{}", s.host).parse().unwrap());
        request.headers_mut().insert(name.parse::<header::HeaderName>().unwrap(), value.parse().unwrap());
        assert!(tokio_tungstenite::connect_async(request).await.is_err());
    }
}

/// Only the user gets this far, see the token above.
#[tokio::test]
async fn the_user_plans_and_every_window_hears_of_it() {
    let s = setup().await;
    let a = s.allow().await;
    let ticket = s.order("1").await["result"]["ticket"].clone();
    until_listed(&s.app, &a, 1).await;
    let rules = json!({"trail": {"distance": 0.001, "from": 0.5, "step": 0}});
    let plan = json!({"accountId": a, "ticket": ticket, "rules": rules});
    // The first list of positions may be a moment older than the answer.
    let mut set = s.user().raw("trade/plan/set", plan.clone()).await;
    for _ in 0..50 {
        if set.0 == 200 {
            break;
        }
        sleep(Duration::from_millis(100)).await;
        set = s.user().raw("trade/plan/set", plan.clone()).await;
    }
    assert_eq!(set.0, 200, "{}", set.1);

    // Also a window that opens afterwards.
    let mut request = format!("ws://{}/api/events", s.host).into_client_request().unwrap();
    request.headers_mut().insert(header::ORIGIN, format!("http://{}", s.host).parse().unwrap());
    request.headers_mut().insert(header::COOKIE, s.cookie.parse().unwrap());
    let (mut window, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let mut plans = async || loop {
        let Message::Text(text) = window.next().await.unwrap().unwrap() else { continue };
        let batch: Value = serde_json::from_str(&text).unwrap();
        if batch["plans"].is_object() {
            return batch["plans"].clone();
        }
    };
    let seen = timeout(Duration::from_secs(5), plans()).await.unwrap();
    assert_eq!(seen["accountId"], json!(a));
    assert_eq!(seen["plans"][0]["ticket"], ticket);
    assert_eq!(seen["plans"][0]["rules"]["trail"]["distance"], 0.001);

    let mut wrong = plan.clone();
    wrong["rules"]["trail"]["distance"] = json!(0);
    let (status, refused) = s.user().raw("trade/plan/set", wrong).await;
    assert_eq!((status, &refused["code"]), (422, &json!("invalidArgument")));
    s.user().ask("trade/plan/remove", json!({"accountId": a, "ticket": ticket})).await;
    assert_eq!(timeout(Duration::from_secs(5), plans()).await.unwrap()["plans"], json!([]));
}

#[tokio::test]
async fn a_window_with_the_cookie_gets_the_commands() {
    let s = setup().await;
    assert_eq!(s.tool("get_workspace", json!({})).await["error"]["code"], "notConnected");
    let mut request = format!("ws://{}/api/remote", s.host).into_client_request().unwrap();
    request.headers_mut().insert(header::ORIGIN, format!("http://{}", s.host).parse().unwrap());
    request.headers_mut().insert(header::COOKIE, s.cookie.parse().unwrap());
    let (mut window, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    sleep(Duration::from_millis(100)).await;
    let answer = async {
        let Message::Text(text) = window.next().await.unwrap().unwrap() else { panic!("no text") };
        let command: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(command["name"], "get_workspace");
        let value = json!({"value": {"id": command["id"], "value": {"grid": "1"}}});
        window.send(Message::text(value.to_string())).await.unwrap();
    };
    let both = async { tokio::join!(s.tool("get_workspace", json!({})), answer).0 };
    assert_eq!(timeout(Duration::from_secs(5), both).await.unwrap()["grid"], "1");
}

#[tokio::test]
async fn an_ai_reads_the_analysis_that_the_user_sees() {
    let s = setup().await;
    let risk = json!({"percent": 1.0, "daily": {"value": 3.0, "percent": true}, "max": null, "startBalance": null});
    s.user().ask("settings/analysis", json!({"value": {"version": 1, "risk": risk}})).await;
    let chart = json!({"symbol": "EURUSD", "timeframe": "M15"});
    let read = s.tool("get_analysis", chart.clone()).await;
    let seen = s.user().ask("analysis", chart).await;
    let read = &read["analysis"];
    assert_eq!((&read["risk"]["percent"], &read["risk"]["dailySet"]), (&json!(1.0), &json!(true)));
    assert_eq!(read["risk"]["percent"], seen["risk"]["percent"]);
    assert_eq!(read["matrix"].as_array().unwrap().len(), 4);
    // Complete with the first answer, though the clock is unknown right after the login.
    assert_eq!(read["data"]["clock"], true);
    assert_eq!(read["data"]["sessions"].as_array().unwrap().len(), 3);
    // The same notes and not a second set of them. That of an active setup
    // always comes with the next answer.
    let notes = |v: &Value| -> Vec<Value> {
        let log = v["log"].as_array().unwrap();
        log.iter().filter(|n| n["kind"] != "setupActive").cloned().collect()
    };
    assert_eq!(notes(read), notes(&seen));
}

#[tokio::test]
async fn an_ai_reads_the_recording_and_only_the_user_deletes() {
    let s = setup().await;
    let ticks = async || s.tool("get_ticks", json!({"symbol": "EURUSD"})).await["recording"]["ticks"].clone();
    for _ in 0..300 {
        if ticks().await.as_array().unwrap().len() > 2 {
            break;
        }
        sleep(Duration::from_millis(100)).await;
    }
    let first = ticks().await[0].clone();
    // Unknown and not 0.
    assert_eq!((&first["last"], &first["volume"], &first["gap"]), (&Value::Null, &Value::Null, &json!("closed")));
    let read = s.tool("get_recordings", json!({})).await;
    let of = |all: &Value| {
        all["symbols"].as_array().unwrap().iter().find(|r| r["symbol"] == "EURUSD").cloned().unwrap_or_default()
    };
    let seen = of(&read["recordings"]);
    assert_eq!((&seen["recording"], &seen["choice"], &seen["source"]), (&json!(true), &Value::Null, &Value::Null));
    let days = s.tool("get_recording_gaps", json!({"symbol": "EURUSD", "from": 0, "to": i64::MAX})).await;
    assert!(days["days"][0]["count"].as_u64().unwrap() > 2, "{days}");
    s.tool("set_recording", json!({"symbol": "EURUSD", "on": false})).await;

    let state = s.user().ask("archive/state", json!({})).await;
    let own = of(&state);
    assert_eq!((&own["recording"], &own["choice"]), (&json!(false), &json!(false)));
    let mut limits = state["limits"].clone();
    limits["megabytes"] = json!(0);
    assert_eq!(s.user().raw("archive/limits", limits.clone()).await.0, 422);
    limits["megabytes"] = json!(100);
    s.user().ask("archive/limits", limits).await;
    s.user().ask("archive/delete", json!({"source": own["source"], "symbol": "EURUSD"})).await;
    assert_eq!(ticks().await, json!([]));
    assert_eq!(s.user().ask("archive/state", json!({})).await["limits"]["megabytes"], 100);
}

#[tokio::test]
async fn an_ai_reads_figures_from_outside_with_their_source() {
    let s = setup().await;
    // A simulation reaches none of the real ones.
    let cot = s.tool("get_cot", json!({"symbol": "EURGBP"})).await["cot"].clone();
    assert_eq!(cot["source"]["failure"], "unreachable");
    let of: Vec<&Value> = cot["markets"].as_array().unwrap().iter().map(|m| &m["id"]).collect();
    assert_eq!((of, &cot["markets"][0]["reports"]), (vec![&json!("EUR"), &json!("GBP")], &json!([])));
    assert_eq!(s.tool("get_cot", json!({"symbol": "GER40"})).await["cot"]["markets"], json!([]));
    let sources = s.tool("get_sources", json!({})).await["sources"].clone();
    assert_eq!(
        (&sources[0]["id"], &sources[0]["read"], &sources[1]["id"]),
        (&json!("cot"), &Value::Null, &json!("treasury"))
    );

    // Unknown is null and never 0.
    let pulse = s.tool("get_connection", json!({"symbol": "EURUSD"})).await["connection"].clone();
    assert!(pulse["answers"].is_array() && pulse["ticksPerSecond"].is_null(), "{pulse}");
    let rates = s.tool("get_rates", json!({})).await;
    assert_eq!((&rates["us10y"]["values"], &rates["broker"]["vix"]), (&json!([]), &Value::Null));
    s.user().ask("sources/choose", json!({"vix": "US500", "dxy": "GONE"})).await;
    let chosen = s.user().ask("sources/gauges", json!({})).await;
    assert_eq!(chosen, json!({"us10y": null, "vix": "US500", "dxy": "GONE"}));
    let broker = s.tool("get_rates", json!({})).await["broker"].clone();
    assert!(broker["vix"]["quote"]["bid"].as_f64().unwrap() > 0.0, "{broker}");
    assert_eq!((&broker["dxy"]["quote"], &broker["dxy"]["problem"]), (&Value::Null, &json!("unknownSymbol")));

    s.user().ask("sources/turn", json!({"id": "cot", "on": false})).await;
    assert_eq!(s.user().ask("sources/state", json!({})).await[0]["on"], false);
}

#[tokio::test]
async fn missed_candles_come_back_on_demand() {
    let s = setup().await;
    let checks = async || s.user().ask("archive/checks", json!({})).await;
    // Without a folder for settings nothing happens by itself.
    assert_eq!(checks().await, json!({"on": true, "last": null, "running": false, "failed": false}));
    let frames = async || {
        let all = s.user().ask("archive/state", json!({})).await["symbols"].clone();
        all.as_array().unwrap().iter().find(|r| r["symbol"] == "EURUSD").cloned().unwrap_or_default()
    };
    for _ in 0..100 {
        // Until then nobody knows which candle still runs.
        if frames().await["ticks"].is_array() {
            break;
        }
        s.tool("get_quote", json!({"symbol": "EURUSD"})).await;
        sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(s.user().ask("archive/check", json!({})).await["running"], true);
    for _ in 0..200 {
        if checks().await["running"] == false {
            break;
        }
        sleep(Duration::from_millis(100)).await;
    }
    let done = checks().await;
    assert!(done["last"].is_i64() && done["failed"] == false, "{done}");
    let held = frames().await;
    assert!(held["timeframes"].as_array().unwrap().contains(&json!("M1")) && held["candles"].is_i64(), "{held}");
}

#[tokio::test]
async fn the_user_imports_a_file_after_looking_at_it() {
    let s = setup().await;
    let text = "20120201 000003660,1.306600,1.306770,0\n20120201 000003973,1.306580,1.306750,0\nbroken\n";
    let id = s.user().ask("import/begin", json!({"zone": "est"})).await;
    for piece in [&text[..50], &text[50..]] {
        s.user().ask("import/piece", json!({"id": id, "text": piece})).await;
    }
    // As large as the page may send them.
    let line = "20120201 000004000,1.306580,1.306750,0\r\n";
    let large = s.user().ask("import/begin", json!({"zone": "est"})).await;
    let text = line.repeat(3_000_000 / line.len());
    s.user().ask("import/piece", json!({"id": large, "text": text})).await;
    s.user().ask("import/drop", json!({"id": large})).await;
    let file = json!({"id": id, "symbol": "EURUSD"});
    let found = s.user().ask("import/check", file.clone()).await;
    assert_eq!((&found["ticks"], &found["brokenLines"], &found["already"]), (&json!(2), &json!([3]), &json!(0)));
    s.user().ask("import/store", file.clone()).await;
    assert_eq!(s.user().raw("import/store", file).await, (422, json!({"code": "gone"})));
    let all = s.user().ask("archive/state", json!({})).await["symbols"].clone();
    let own = all.as_array().unwrap().iter().find(|r| r["source"] == "import/histdata").unwrap();
    assert_eq!((&own["own"], &own["tickDays"]), (&json!(false), &json!(1)));
}

/// The files are in UTC, the replay and the candles are on the broker's clock.
#[tokio::test]
async fn imported_ticks_are_told_on_the_clock_of_the_broker() {
    const WINTER: i64 = 1_328_097_600_000; // 2012-02-01 12:00 UTC
    const SUMMER: i64 = 1_341_144_000_000; // 2012-07-01 12:00 UTC
    let s = setup().await;
    let everything = json!({"symbol": "EURUSD", "from": 0, "to": 9_007_199_254_740_991_i64});
    let none = s.user().ask("archive/imported", everything.clone()).await;
    assert_eq!(none["spans"], json!([]));
    // The second one after a pause of an hour.
    for day in ["20120201", "20120701"] {
        let text = ["120000250", "120001000", "130001000"].map(|t| format!("{day} {t},1.3066,1.30677,0\n")).concat();
        let id = s.user().ask("import/begin", json!({"zone": "utc"})).await;
        s.user().ask("import/piece", json!({"id": id, "text": text})).await;
        s.user().ask("import/store", json!({"id": id, "symbol": "EURUSD"})).await;
    }
    // The clock is measured with the first price.
    let mut all = Value::Null;
    for _ in 0..100 {
        all = s.user().ask("archive/imported", everything.clone()).await;
        if all["placed"] == true {
            break;
        }
        sleep(Duration::from_millis(100)).await;
    }
    assert_eq!((&all["placed"], &all["certain"]), (&json!(true), &json!(false)), "measured only now");
    let spans: Vec<(i64, i64)> = serde_json::from_value(all["spans"].clone()).unwrap();
    let ahead = spans[0].0 - WINTER - 250;
    let hour = 3_600_000;
    let of = |begin: i64| [(begin + 250, begin + 1001), (begin + hour + 1000, begin + hour + 1001)];
    assert_eq!(ahead % (hour / 4), 0);
    assert!(spans == [of(WINTER + ahead), of(SUMMER + ahead + hour)].concat(), "{spans:?} {ahead}");

    let of = |from: i64, to: i64| json!({"symbol": "EURUSD", "from": from, "to": to});
    let (begin, end) = (spans[2].0, spans[2].1);
    let got = s.user().ask("archive/importedTicks", of(begin, end)).await;
    let times: Vec<i64> = got["ticks"].as_array().unwrap().iter().map(|t| t["time"].as_i64().unwrap()).collect();
    assert_eq!(times, [begin, end - 1]);
    let part = s.user().ask("archive/imported", of(begin + 100, end)).await;
    assert_eq!(part["spans"], json!([[begin + 100, end]]));
    // They stay apart from those of the broker.
    let own = s.user().ask("archive/ticks", of(begin, end)).await;
    assert_eq!(own["ticks"], json!([]));

    // An AI reads the same, and knows where it is from.
    let args = json!({"symbol": "EURUSD", "from": begin, "to": end, "imported": true});
    let read = s.tool("get_ticks", args).await;
    assert_eq!((&read["source"], &read["recording"]["ticks"]), (&json!("HistData"), &got["ticks"]));
    assert_eq!(
        read["imported"],
        json!({"placed": true, "certain": false, "spans": [[begin, end]], "truncated": false})
    );
    let args = json!({"symbol": "EURUSD", "from": begin, "to": end});
    assert_eq!(s.tool("get_ticks", args).await["recording"]["ticks"], json!([]));
    let files = s.tool("get_recordings", json!({})).await["recordings"]["imports"].clone();
    assert_eq!(
        (&files[0]["symbol"], &files[0]["tickDays"], files.as_array().unwrap().len()),
        (&json!("EURUSD"), &json!(2), 1)
    );
}

async fn until_listed(app: &App, a: &str, count: usize) {
    for _ in 0..100 {
        if app.positions(a).await.is_ok_and(|p| p.len() == count) {
            return;
        }
        sleep(Duration::from_millis(200)).await;
    }
    panic!("never {count} positions");
}

/// An AI trades on a server that behaves as measured at a broker, and
/// everything goes wrong once.
#[tokio::test]
async fn an_ai_keeps_its_limits_whatever_goes_wrong() {
    let s = with(Config::like_broker(1000, "simulation")).await;
    // A price that moves is told only when it changes. Both sides together can
    // take 20 seconds here, and an AI waits 5.
    s.broker.set_price("EURUSD", 1.1, 1.10001);
    let a = s.allow().await;
    let foreign = s.broker.foreign_position("EURUSD", true, 0.05).to_string();
    s.broker.foreign_position("EURUSD", false, 0.05);
    let sent = || s.broker.trades().len();
    let error = |v: &Value| v["error"]["code"].as_str().unwrap_or_default().to_owned();

    // Twice at the same time: one order.
    let (one, two) = tokio::join!(s.order("same"), s.order("same"));
    assert_eq!((sent(), &one["result"]["ticket"]), (1, &two["result"]["ticket"]), "{one} {two}");
    let own = one["result"]["ticket"].clone();

    // Beyond the limits, or not its own: nothing leaves.
    let bid = s.tool("get_quote", json!({"symbol": "EURUSD"})).await["quote"]["bid"].as_f64().unwrap();
    let far = ((bid - 0.005) * 1e5).round() / 1e5;
    let order = |id: &str, volume: f64, sl: Value, symbol: &str| json!({"clientOrderId": id, "symbol": symbol, "side": "buy", "kind": "market", "volume": volume, "sl": sl});
    for (order, code) in
        [(order("big", 1.0, json!(far), "EURUSD"), "limitExceeded"), (order("symbol", 0.01, json!(1.0), "GBPUSD"), "")]
    {
        let refused = error(&s.tool("place_order", order.clone()).await);
        assert!(!refused.is_empty() && (code.is_empty() || refused == code), "{order}: {refused}");
    }
    assert_eq!(error(&s.tool("close_position", json!({"ticket": foreign})).await), "notOwned");
    assert_eq!(error(&s.tool("modify_order", json!({"ticket": foreign, "sl": 2.0})).await), "notOwned");
    assert_eq!(sent(), 1);

    // Refusals pass through and do not count as open.
    for code in [10_004, 10_018, 10_019] {
        s.broker.set_trading(Trading { refuse: Some(code), ..Trading::default() });
        let refused = s.order(&format!("refused-{code}")).await;
        assert_eq!((&refused["result"]["status"], &refused["result"]["retcode"]), (&json!("rejected"), &json!(code)));
    }

    // An answer gets lost: the AI is told not to repeat, and cannot.
    s.broker.set_trading(Trading { drop_on_trade: true, ..Trading::default() });
    let before = sent();
    let same = order("unclear", 0.01, json!(far), "EURUSD");
    let unclear = s.tool("place_order", same.clone()).await;
    assert_eq!(unclear["result"]["status"], "unknown", "{unclear}");
    s.broker.set_trading(Trading::default());
    until_listed(&s.app, &a, 4).await;
    let again = s.tool("place_order", same).await;
    assert_eq!((&again["result"]["status"], sent()), (&json!("unknown"), before + 1), "{again}");
    // Nothing new until the user has looked.
    assert!(!error(&s.order("next").await).is_empty());
    assert_eq!(sent(), before + 1);
    s.user().ask("ai/acknowledge", json!({"accountId": a})).await;

    // The emergency stop while an order is on its way: at most that one.
    let before = sent();
    let (last, _) = tokio::join!(s.order("last"), async {
        sleep(Duration::from_millis(30)).await;
        s.user().ask("ai/stop", json!({})).await;
    });
    assert!(sent() <= before + 1, "{last}");
    let before = sent();
    for id in ["after-1", "after-2"] {
        assert_eq!(error(&s.order(id).await), "tradingDisabled");
    }
    assert_eq!(error(&s.tool("close_position", json!({"ticket": own})).await), "tradingDisabled");
    assert_eq!(sent(), before);

    // The user still can, and both see the same as the server.
    s.app.close(&a, &lumenview_api::Actor::User, own.as_str().unwrap(), None).await.unwrap();
    let mut seen: Vec<String> = s.app.positions(&a).await.unwrap().into_iter().map(|p| p.ticket).collect();
    let mut real: Vec<String> = s.broker.open().0.iter().map(|p| p.ticket.to_string()).collect();
    seen.sort();
    real.sort();
    assert_eq!(seen, real);
    assert!(real.contains(&foreign));
}

#[tokio::test]
async fn logging_out_waits_for_an_order_of_the_ai() {
    let slow = |ms| Config {
        trading: Trading { late: Duration::from_millis(ms), ..Trading::default() },
        ..Config::demo(1000, "simulation")
    };
    /// Until the broker has so many requests.
    async fn sent(s: &Setup, count: usize) {
        while s.broker.trades().len() < count {
            sleep(Duration::from_millis(10)).await;
        }
    }

    // The answer comes soon.
    let s = with(slow(1500)).await;
    let a = s.allow().await;
    let (order, status) = tokio::join!(s.order("1"), async {
        sent(&s, 1).await;
        s.user().raw("logout", json!({})).await.0
    });
    assert_eq!((status, &order["result"]["status"]), (200, &json!("filled")), "{order}");
    // The same for a change of a position, whoever makes it.
    s.user().login(&s.app).await;
    let ticket = order["result"]["ticket"].as_str().unwrap();
    let (closed, status) = tokio::join!(s.app.close(&a, &lumenview_api::Actor::User, ticket, None), async {
        sent(&s, 2).await;
        s.user().raw("logout", json!({})).await.0
    });
    assert_eq!((status, closed.unwrap().status), (200, lumenview_api::OrderStatus::Filled));

    // It does not, so the user decides.
    let s = with(slow(9000)).await;
    s.allow().await;
    let (_, ()) = tokio::join!(s.order("1"), async {
        sent(&s, 1).await;
        let (status, refused) = s.user().raw("logout", json!({})).await;
        assert_eq!((status, &refused["code"]), (422, &json!("busy")));
        assert!(s.app.accounts().await.is_ok_and(|a| a.len() == 1), "the session goes on");
        assert_eq!(s.user().raw("logout", json!({"atOnce": true})).await.0, 200);
        assert_eq!(s.app.state().phase, lumenview_core::Phase::LoggedOut);
    });
}

/// The user sets rules, an AI reads them and is held to them.
#[tokio::test]
async fn an_ai_reads_the_rules_of_the_account_and_keeps_them() {
    let s = setup().await;
    let a = s.allow().await;
    assert_eq!(s.tool("get_account_rules", json!({})).await["rules"], Value::Null);
    let balance = s.app.accounts().await.unwrap()[0].balance;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let profile = json!({
        "name": "Test", "early": 0, "startBalance": balance, "since": since, "reset": {"minutes": 0, "zone": "broker"},
        "daily": {"limit": {"value": 5, "percent": true}, "base": "higher"}, "max": null, "target": null,
        "tradingDays": null, "gainDays": {"count": 5, "gain": {"value": 0.5, "percent": true}}, "bestDay": null,
        "lots": {"perOrder": null, "perSymbol": null, "total": 0.01}, "openTrades": null, "noHedging": false,
        "news": null, "weekend": null, "own": [], "warnAt": 80, "lock": true, "unlock": "nextDay",
    });
    let set = json!({"accountId": a, "profile": profile});
    let mut wrong = set.clone();
    wrong["profile"]["daily"]["limit"]["value"] = json!(0);
    assert_eq!(s.user().raw("rules/set", wrong).await.1["code"], "invalidArgument");
    s.user().ask("rules/set", set).await;

    // A window that opens afterwards hears of it.
    let mut request = format!("ws://{}/api/events", s.host).into_client_request().unwrap();
    request.headers_mut().insert(header::ORIGIN, format!("http://{}", s.host).parse().unwrap());
    request.headers_mut().insert(header::COOKIE, s.cookie.parse().unwrap());
    let (mut window, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let shown = async {
        loop {
            let Message::Text(text) = window.next().await.unwrap().unwrap() else { continue };
            let rules = serde_json::from_str::<Value>(&text).unwrap()["rules"].clone();
            if rules["status"]["daily"].is_object() {
                return rules;
            }
        }
    };
    let shown = timeout(Duration::from_secs(20), shown).await.unwrap();
    assert_eq!((&shown["accountId"], &shown["profile"]), (&json!(a), &profile_of(&s).await));
    assert_eq!(shown["status"]["gainDays"]["needed"], 5);

    let placed = s.order("1").await;
    assert_eq!(placed["result"]["status"], "filled", "{placed}");
    assert_eq!(s.order("2").await["error"]["code"], "ruleBroken");
    let order = json!({"clientOrderId": "u", "symbol": "EURUSD", "side": "buy", "kind": "market", "volume": 0.01,
        "price": null, "stopLimitPrice": null, "sl": 1.0, "tp": null, "maxDeviationPoints": null, "comment": null});
    let order = json!({"accountId": a, "order": order});
    assert_eq!(s.user().ask("rules/check", order.clone()).await["problems"], json!(["lotsTotal"]));
    let (status, refused) = s.user().raw("trade/place", order).await;
    assert_eq!((status, &refused["code"]), (422, &json!("ruleBroken")));
    let read = s.tool("get_account_rules", json!({})).await;
    assert_eq!(read["log"].as_array().unwrap().last().unwrap()["problems"], json!(["lotsTotal"]));
    // What was refused does not stay behind as an open order of the AI.
    let ticket = placed["result"]["ticket"].clone();
    assert_eq!(s.tool("close_position", json!({"ticket": ticket})).await["result"]["status"], "filled");
    let free = s.order("3").await;
    assert_eq!(free["result"]["status"], "filled", "{free}");
}

async fn profile_of(s: &Setup) -> Value {
    s.tool("get_account_rules", json!({})).await["rules"].clone()
}

/// A pending order that buys 0.01 lots and risks about 5.
fn pending(id: &str, kind: &str) -> Value {
    let (price, limit, sl) = match kind {
        "limit" => (1.0660, None, 1.0610),
        "stop" => (1.0680, None, 1.0630),
        _ => (1.0680, Some(1.0675), 1.0625),
    };
    json!({"clientOrderId": id, "symbol": "EURUSD", "side": "buy", "kind": kind, "volume": 0.01, "price": price,
        "stopLimitPrice": limit, "sl": sl})
}

/// Moves the market until every order of [`pending`] is filled.
async fn cross(s: &Setup, kind: &str) {
    for mid in
        if kind == "stopLimit" { vec![1.0685, 1.0672] } else { vec![if kind == "stop" { 1.0685 } else { 1.0655 }] }
    {
        s.broker.set_price("EURUSD", mid, mid + 0.00002);
        sleep(Duration::from_millis(500)).await;
    }
    timeout(Duration::from_secs(20), async {
        while s.broker.open().0.is_empty() {
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the order is filled");
}

async fn relogin(s: &Setup) {
    s.user().ask("logout", json!({})).await;
    s.user().login(&s.app).await;
}

#[tokio::test]
async fn a_pending_order_of_the_ai_stays_its_own_when_it_is_filled() {
    let usual = Config::like_broker(1000, "simulation").trading;
    let new_ticket = Trading { fill_gets_new_ticket: true, ..usual.clone() };
    let untold = Trading { untold_activation: true, ..usual.clone() };
    for (name, trading, again) in [
        ("usual", usual, false),
        ("new ticket", new_ticket.clone(), false),
        ("new login", new_ticket, true),
        ("untold", untold, false),
    ] {
        for kind in ["limit", "stop", "stopLimit"] {
            let what = format!("{name}, {kind}");
            let s = with(Config { trading: trading.clone(), ..Config::like_broker(1000, "simulation") }).await;
            s.broker.set_price("EURUSD", 1.0670, 1.06702);
            s.allow().await;
            let placed = s.tool("place_order", pending("1", kind)).await;
            assert_eq!(placed["result"]["status"], "placed", "{what}: {placed}");
            let order = placed["result"]["ticket"].as_str().unwrap().to_owned();
            // The program is not there when it happens.
            if again {
                s.user().ask("logout", json!({})).await;
            }
            cross(&s, kind).await;
            if again {
                s.user().login(&s.app).await;
            }
            s.allow().await;
            let ticket = s.broker.open().0[0].ticket.to_string();
            assert_eq!(ticket == order, !name.starts_with("new"), "{what}");
            let closed = timeout(Duration::from_secs(40), async {
                loop {
                    let closed = s.tool("close_position", json!({"ticket": ticket})).await;
                    // The program may just be reading the lists anew.
                    if closed["error"]["code"] != "unconfirmed" && closed["error"]["code"] != "notConnected" {
                        return closed;
                    }
                    sleep(Duration::from_millis(500)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("{what}: never certain"));
            assert_eq!(closed["result"]["status"], "filled", "{what}: {closed}");
            assert!(s.broker.open().0.is_empty());
        }
    }
}

#[tokio::test]
async fn the_emergency_stop_deletes_the_waiting_orders_of_the_ai() {
    let s = with(Config::like_broker(1000, "simulation")).await;
    s.broker.set_price("EURUSD", 1.0670, 1.06702);
    let a = s.allow().await;
    let foreign =
        s.app.place_order(&a, &lumenview_api::Actor::User, serde_json::from_value(pending("u", "limit")).unwrap());
    let foreign = foreign.await.unwrap().ticket.unwrap();
    let left = || s.broker.open().1.iter().map(|o| o.ticket.to_string()).collect::<Vec<_>>();
    let until = async |count: usize| {
        timeout(Duration::from_secs(40), async {
            while left().len() != count
                || s.user().ask("ai/state", json!({})).await["status"]["cancelling"] != json!(false)
            {
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("the orders are deleted")
    };

    for (i, kind) in ["limit", "stop"].into_iter().enumerate() {
        let placed = s.tool("place_order", pending(&i.to_string(), kind)).await;
        assert_eq!(placed["result"]["status"], "placed", "{placed}");
    }
    s.user().ask("ai/stop", json!({})).await;
    until(1).await;
    assert_eq!(left(), std::slice::from_ref(&foreign));

    // Logging out leaves them, and the user can have them deleted later.
    s.user().ask("ai/resume", json!({})).await;
    s.allow().await;
    s.tool("place_order", pending("3", "stopLimit")).await;
    relogin(&s).await;
    assert_eq!(left().len(), 2);
    s.user().ask("ai/cancel", json!({"accountId": a})).await;
    until(1).await;
    assert_eq!(left(), [foreign]);
}

/// The chart sends "keep" for stops that the user did not touch, the tool of an
/// AI leaves them out. Neither may ever become "no stop".
#[tokio::test]
async fn a_new_price_alone_never_takes_a_stop_away() {
    let s = with(Config::like_broker(1000, "simulation")).await;
    s.broker.set_price("EURUSD", 1.0670, 1.06702);
    let a = s.allow().await;
    let ours = s.tool("place_order", pending("1", "limit")).await["result"]["ticket"].as_str().unwrap().to_owned();
    let mut order = pending("2", "limit");
    order["tp"] = json!(1.0760);
    let order = json!({"accountId": a, "order": order});
    let users = s.user().ask("trade/place", order).await["ticket"].as_str().unwrap().to_owned();
    let has = |ticket: &str| {
        let o = s.broker.open().1.into_iter().find(|o| o.ticket.to_string() == ticket).unwrap();
        (o.price, o.sl, o.tp)
    };
    let drag =
        |price: f64| json!({"accountId": a, "ticket": users, "change": {"price": price, "sl": "keep", "tp": "keep"}});
    s.user().ask("trade/modify", drag(1.0659)).await;
    assert_eq!(has(&users), (1.0659, 1.0610, 1.0760));
    let done = s.tool("modify_order", json!({"ticket": ours, "price": 1.0659})).await;
    assert_eq!((done["result"]["status"].as_str(), has(&ours)), (Some("placed"), (1.0659, 1.0610, 0.0)), "{done}");

    // Now nobody can read the stops, and after a new start nothing is remembered.
    s.broker.set_trading(Trading { stops_shown_as: Some(f64::NAN), ..Config::like_broker(1000, "simulation").trading });
    s.user().ask("logout", json!({})).await;
    s.user().login(&s.app).await;
    s.allow().await;
    timeout(Duration::from_secs(20), async {
        while s.app.standing(&a).is_none() {
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let sent = s.broker.trades().len();
    let (status, refused) = s.user().raw("trade/modify", drag(1.0658)).await;
    assert!(status != 200 && refused["code"] == "invalidArgument", "{status} {refused}");
    let refused = s.tool("modify_order", json!({"ticket": ours, "price": 1.0658})).await;
    assert_eq!(refused["error"]["code"], "invalidArgument", "{refused}");
    assert_eq!(
        (s.broker.trades().len(), has(&users), has(&ours)),
        (sent, (1.0659, 1.0610, 1.0760), (1.0659, 1.0610, 0.0))
    );
}
