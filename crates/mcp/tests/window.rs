//! The way through the window, with a program in its place that answers.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::ws::WebSocketUpgrade;
use axum::routing::any;
use futures_util::{SinkExt, StreamExt};
use lumenview_guard::Guard;
use lumenview_guard::sim::{MemoryMarks, SimCore};
use lumenview_mcp::{Server, Ui};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

struct Setup {
    sim: Arc<SimCore>,
    ui: Ui,
    client: Arc<RunningService<RoleClient, ()>>,
    url: String,
    _dir: tempfile::TempDir,
}

async fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let sim = Arc::new(SimCore::default());
    let guard = Guard::open(sim.clone(), &dir.path().join("ai.jsonl"), Arc::new(MemoryMarks::default())).unwrap();
    let ui = Ui::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let accept = ui.clone();
    let router = Router::new().route("/", any(move |u: WebSocketUpgrade| async move { accept.accept(u) }));
    tokio::spawn(async move { axum::serve(listener, router).await });

    let (here, there) = tokio::io::duplex(1 << 20);
    let server = Server::new(guard, ui.clone());
    tokio::spawn(async move { server.serve(there).await.unwrap().waiting().await });
    let client = Arc::new(().serve(here).await.unwrap());
    Setup { sim, ui, client, url, _dir: dir }
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Window(Socket);

impl Window {
    async fn hear(&mut self) -> Value {
        let message = timeout(Duration::from_secs(5), self.0.next()).await.unwrap().unwrap().unwrap();
        serde_json::from_str(message.to_text().unwrap()).unwrap()
    }
    async fn say(&mut self, value: Value) {
        self.0.send(Message::Text(value.to_string().into())).await.unwrap();
    }
}

impl Setup {
    async fn open(&self) -> Window {
        let window = Window(connect_async(&self.url).await.unwrap().0);
        while !self.ui.is_open() {
            sleep(Duration::from_millis(5)).await;
        }
        window
    }
    async fn raw(&self, tool: &'static str, args: Value) -> CallToolResult {
        call(&self.client, tool, args).await
    }
    fn later(&self, tool: &'static str, args: Value) -> tokio::task::JoinHandle<CallToolResult> {
        let client = self.client.clone();
        tokio::spawn(async move { call(&client, tool, args).await })
    }
}

async fn call(client: &RunningService<RoleClient, ()>, tool: &'static str, args: Value) -> CallToolResult {
    let params = CallToolRequestParams::new(tool).with_arguments(args.as_object().unwrap().clone());
    client.call_tool(params).await.unwrap()
}

fn body(r: &CallToolResult) -> &Value {
    r.structured_content.as_ref().unwrap()
}

#[tokio::test]
async fn the_window_carries_out_commands() {
    let s = setup().await;
    let none = s.raw("get_workspace", json!({})).await;
    assert_eq!(body(&none)["error"]["code"], "notConnected");

    let mut w = s.open().await;
    let shown = s.later("show_chart", json!({"symbol": "EURUSD", "timeframe": "M5"}));
    let command = w.hear().await;
    assert_eq!(command["name"], "show_chart");
    assert_eq!(command["args"], json!({"symbol": "EURUSD", "timeframe": "M5"}));
    w.say(json!({"value": {"id": command["id"], "value": {"loaded": true}}})).await;
    assert_eq!(body(&shown.await.unwrap()), &json!({"loaded": true}));

    let refused = s.later("open_layout", json!({"id": "x"}));
    let command = w.hear().await;
    let error = json!({"code": "notFound", "message": "no such layout"});
    w.say(json!({"error": {"id": command["id"], "error": error}})).await;
    let refused = refused.await.unwrap();
    assert_eq!(refused.is_error, Some(true));
    assert_eq!(body(&refused), &json!({"error": error}));

    // An error that is no refusal leaves open what was done.
    let broken = s.later("add_indicator", json!({"script": "builtin:rsi"}));
    let command = w.hear().await;
    w.say(json!({"failed": {"id": command["id"], "message": "the window failed: TypeError"}})).await;
    let broken = broken.await.unwrap();
    assert_eq!(broken.is_error, Some(true));
    assert!(body(&broken)["error"]["message"].as_str().unwrap().contains("TypeError"));
    assert!(body(&broken)["warning"].as_str().unwrap().contains("unknown"));

    let image = s.later("get_chart_image", json!({}));
    let command = w.hear().await;
    let value = json!({"image": "data:image/png;base64,AAAA", "chart": "1", "symbol": "EURUSD", "timeframe": "H1"});
    w.say(json!({"value": {"id": command["id"], "value": value}})).await;
    let image = image.await.unwrap();
    assert_eq!(image.content[1].as_image().unwrap().data, "AAAA");
    assert!(image.content[0].as_text().unwrap().text.contains("EURUSD"));
}

#[tokio::test]
async fn a_closed_window_leaves_the_outcome_open() {
    let s = setup().await;
    let mut w = s.open().await;
    let lost = s.later("remove_drawings", json!({"symbol": "EURUSD", "by": "ai"}));
    w.hear().await;
    drop(w);
    let lost = timeout(Duration::from_secs(5), lost).await.unwrap().unwrap();
    assert_eq!(lost.is_error, Some(true));
    assert_eq!(body(&lost)["error"]["code"], "timeout");
    assert!(body(&lost)["warning"].as_str().unwrap().contains("unknown"));
    assert!(!s.ui.is_open());
}

#[tokio::test]
async fn the_window_used_last_gets_the_commands() {
    let s = setup().await;
    let mut first = s.open().await;
    let mut second = Window(connect_async(&s.url).await.unwrap().0);
    sleep(Duration::from_millis(50)).await;
    s.later("get_workspace", json!({}));
    second.hear().await;
    first.say(json!({"focus": {}})).await;
    sleep(Duration::from_millis(50)).await;
    s.later("get_workspace", json!({}));
    first.hear().await;
}

#[tokio::test]
async fn waits_for_alerts_prices_and_the_end() {
    let s = setup().await;
    let mut w = s.open().await;
    let first = s.raw("wait_for_events", json!({"seconds": 1})).await;
    assert_eq!(body(&first)["timedOut"], true);
    let next = body(&first)["next"].clone();

    // What happens between two calls is not lost, and comes only once.
    w.say(json!({"alert": {"text": "RSI over 70"}})).await;
    sleep(Duration::from_millis(50)).await;
    let alert = s.raw("wait_for_events", json!({"after": next, "seconds": 1})).await;
    assert_eq!(body(&alert)["events"][0]["kind"], "alert");
    assert_eq!(body(&alert)["events"][0]["data"]["text"], "RSI over 70");
    let next = body(&alert)["next"].clone();
    let nothing = s.raw("wait_for_events", json!({"after": next, "seconds": 1})).await;
    assert_eq!(body(&nothing)["timedOut"], true);

    let price = json!({"kinds": [], "prices": [{"symbol": "EURUSD", "above": 1.2}], "seconds": 5});
    let waiting = s.later("wait_for_events", price);
    sleep(Duration::from_millis(100)).await;
    s.sim.set_price("EURUSD", 1.19, 1.1901);
    s.sim.set_price("EURUSD", 1.21, 1.2101);
    let reached = waiting.await.unwrap();
    assert_eq!(body(&reached)["price"]["bid"], 1.21);

    // A number from before a restart of the program.
    let old = s.raw("wait_for_events", json!({"after": 9999, "seconds": 1})).await;
    assert_eq!(body(&old)["missed"], true);
    for wrong in [json!({"seconds": 60}), json!({"prices": [{"symbol": "EURUSD"}]})] {
        assert_eq!(body(&s.raw("wait_for_events", wrong).await)["error"]["code"], "invalidArgument");
    }
}

#[tokio::test]
async fn reads_the_analysis_and_waits_for_news_in_it() {
    let s = setup().await;
    let chart = json!({"symbol": "EURUSD", "timeframe": "H1"});
    let first = s.raw("wait_for_events", json!({"seconds": 1, "kinds": []})).await;
    let next = body(&first)["next"].clone();

    let read = s.raw("get_analysis", chart.clone()).await;
    let analysis = &body(&read)["analysis"];
    assert_eq!((&analysis["symbol"], &analysis["timeframe"]), (&json!("EURUSD"), &json!("H1")));
    assert_eq!(analysis["matrix"].as_array().unwrap().len(), 4);
    let overlays = s.raw("get_overlays", json!({"symbol": "EURUSD", "timeframe": "H1", "count": 7})).await;
    assert_eq!(body(&overlays)["overlays"]["ema50"].as_array().unwrap().len(), 7);
    let past = s.raw("get_market_events", json!({"symbol": "EURUSD", "days": 30, "kinds": ["choch"]})).await;
    let past = body(&past);
    assert!(past["from"].is_i64(), "{past}");
    assert!(past["events"].as_array().unwrap().iter().all(|e| e["kind"] == "choch"));
    let wrong = s.raw("get_market_events", json!({"symbol": "EURUSD", "days": 31})).await;
    assert_eq!(body(&wrong)["error"]["code"], "invalidArgument");
    let ask = |study: serde_json::Value| s.raw("run_study", json!({"study": study, "most": 5}));
    let vwap = ask(json!({"tool": "anchoredVwap", "symbol": "EURUSD", "anchor": {"at": "day"}})).await;
    let vwap = &body(&vwap)["study"];
    assert_eq!((&vwap["tool"], &vwap["result"]["basis"]["source"]), (&json!("anchoredVwap"), &json!("candles")));
    assert!((1..=5).contains(&vwap["result"]["vwap"].as_array().unwrap().len()));
    assert_eq!(body(&ask(json!({"tool": "exposure"})).await)["study"]["result"]["basis"]["source"], "positions");
    assert_eq!(ask(json!({"tool": "regime", "symbol": "NOPE"})).await.is_error, Some(true));
    let unknown = s.raw("get_analysis", json!({"symbol": "NOPE", "timeframe": "H1"})).await;
    assert_eq!(unknown.is_error, Some(true));

    // The news from between the calls, only for the chart that was asked for.
    sleep(Duration::from_millis(50)).await;
    let other = json!({"after": next, "seconds": 1, "kinds": []});
    assert_eq!(body(&s.raw("wait_for_events", other).await)["timedOut"], true);
    let own = json!({"after": next, "seconds": 5, "kinds": [], "analysis": [chart]});
    let news = s.raw("wait_for_events", own).await;
    let event = &body(&news)["events"][0];
    assert_eq!((&event["kind"], &event["data"]["timeframe"]), (&json!("analysis"), &json!("H1")));
    assert!(event["data"].get("account").is_none());

    // Seen already, and nothing new since.
    let after = json!({"after": body(&news)["next"], "seconds": 1, "kinds": [], "analysis": [chart]});
    assert_eq!(body(&s.raw("wait_for_events", after).await)["timedOut"], true);
}

#[tokio::test]
async fn the_first_analysis_waits_for_the_clock_of_the_broker() {
    let s = setup().await;
    let chart = json!({"symbol": "EURUSD", "timeframe": "H1"});
    s.sim.state().account.server_utc_offset_minutes = None;
    let read = async {
        let first = s.raw("get_analysis", chart.clone()).await;
        assert_eq!(body(&first)["analysis"]["data"]["clock"], true);
    };
    let tick = async {
        sleep(Duration::from_millis(300)).await;
        s.sim.state().account.server_utc_offset_minutes = Some(120);
    };
    tokio::join!(read, tick);
    // Without any tick it answers with what there is.
    s.sim.state().account.server_utc_offset_minutes = None;
    let late = s.raw("get_analysis", chart).await;
    assert_eq!(body(&late)["analysis"]["data"]["clock"], false);
}
