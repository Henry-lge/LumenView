//! A real MCP client against the real server, with a simulated core.

use std::sync::Arc;

use lumenview_guard::sim::{ACCOUNT, FOREIGN, Fail, MemoryMarks, SimCore};
use lumenview_guard::{Guard, LogEvent, Policy};
use lumenview_mcp::{Server, Ui};
use rmcp::model::{CallToolRequestParams, CallToolResult, ClientConfig, Implementation};
use rmcp::service::RunningService;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

struct Setup {
    sim: Arc<SimCore>,
    guard: Guard,
    url: String,
    client: RunningService<RoleClient, ClientConfig>,
    _dir: tempfile::TempDir,
}

async fn setup(policy: Option<Policy>) -> Setup {
    // For the client of this test alone.
    #[expect(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let sim = Arc::new(SimCore::default());
    let guard = Guard::open(sim.clone(), &dir.path().join("ai.jsonl"), Arc::new(MemoryMarks::default())).unwrap();
    if let Some(policy) = policy {
        guard.set_policy(ACCOUNT, policy).unwrap();
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}{}", listener.local_addr().unwrap(), lumenview_mcp::PATH);
    let router = lumenview_mcp::router(Server::new(guard.clone(), Ui::default()), TOKEN);
    tokio::spawn(async move { axum::serve(listener, router).await });

    let config = StreamableHttpClientTransportConfig::with_uri(url.clone()).auth_header(TOKEN);
    let info = ClientConfig::new(Default::default(), Implementation::new("test-ai", "1"));
    let client = info.serve(StreamableHttpClientTransport::from_config(config)).await.unwrap();
    Setup { sim, guard, url, client, _dir: dir }
}

fn trading() -> Option<Policy> {
    Some(Policy { enabled: true, symbols: Some(vec!["EURUSD".into()]), max_open: Some(1), ..Policy::default() })
}

impl Setup {
    async fn raw(&self, tool: &'static str, args: Value) -> CallToolResult {
        let params = CallToolRequestParams::new(tool).with_arguments(args.as_object().unwrap().clone());
        self.client.call_tool(params).await.unwrap()
    }
    async fn ok(&self, tool: &'static str, args: Value) -> Value {
        let r = self.raw(tool, args).await;
        assert_ne!(r.is_error, Some(true), "{tool}: {r:?}");
        r.structured_content.unwrap()
    }
    async fn error(&self, tool: &'static str, args: Value) -> String {
        let r = self.raw(tool, args).await;
        assert_eq!(r.is_error, Some(true), "{tool}: {r:?}");
        r.structured_content.unwrap()["error"]["code"].as_str().unwrap().to_owned()
    }
}

fn buy(id: &str) -> Value {
    json!({"clientOrderId": id, "symbol": "EURUSD", "side": "buy", "kind": "market", "volume": 0.01, "sl": 1.095})
}

#[tokio::test]
async fn reads_but_does_not_trade_when_locked() {
    let s = setup(None).await;
    assert_eq!(s.ok("list_accounts", json!({})).await["accounts"][0]["currency"], "EUR");
    assert_eq!(s.ok("get_account", json!({})).await["connection"], "connected");
    assert_eq!(s.ok("get_quote", json!({"symbol": "EURUSD"})).await["quote"]["ask"], 1.1001);
    assert_eq!(s.ok("search_symbols", json!({"query": "xau"})).await["symbols"][0]["name"], "XAUUSD");
    let candles = s.ok("get_candles", json!({"symbol": "EURUSD", "timeframe": "M5", "count": 3})).await;
    assert_eq!(candles["candles"].as_array().unwrap().len(), 3);
    assert_eq!(candles["candles"][2]["closed"], false);
    assert_eq!(s.ok("list_positions", json!({})).await["positions"][0]["ticket"], FOREIGN);
    assert_eq!(s.ok("get_limits", json!({})).await["limits"]["policy"]["enabled"], false);

    assert_eq!(s.error("place_order", buy("1")).await, "tradingDisabled");
    assert_eq!(s.error("get_limits", json!({"accountId": "other"})).await, "notFound");
    assert_eq!(s.ok("get_limits", json!({})).await["unsuitable"], Value::Null);
    s.sim.state().account.margin_mode = Some(lumenview_api::MarginMode::Netting);
    assert!(s.ok("get_limits", json!({})).await["unsuitable"].as_str().unwrap().contains("netting"));
    assert!(s.sim.state().sent.is_empty());
    assert!(matches!(&s.guard.log(1)[0].event, LogEvent::Refused { client, .. } if client == "test-ai"));
}

#[tokio::test]
async fn trades_within_the_limits() {
    let s = setup(trading()).await;
    let placed = s.ok("place_order", buy("1")).await;
    assert_eq!(placed["result"]["status"], "filled");
    assert_eq!(s.ok("place_order", buy("1")).await, placed);
    assert_eq!(s.sim.state().sent.len(), 1);

    let ticket = placed["result"]["ticket"].as_str().unwrap();
    s.ok("modify_order", json!({"ticket": ticket, "sl": 1.096, "tp": 1.12})).await;
    assert_eq!(s.sim.state().positions[1].sl, Some(1.096));
    s.ok("modify_order", json!({"ticket": ticket, "removeSl": true})).await;
    assert_eq!(s.sim.state().positions[1].sl, None);
    assert_eq!(
        s.error("modify_order", json!({"ticket": ticket, "sl": 1.0, "removeSl": true})).await,
        "invalidArgument"
    );
    assert_eq!(s.error("modify_order", json!({"ticket": ticket})).await, "invalidArgument");
    assert_eq!(s.error("place_order", buy("2")).await, "limitExceeded");
    assert_eq!(s.error("close_position", json!({"ticket": FOREIGN})).await, "notOwned");
    s.ok("close_position", json!({"ticket": ticket})).await;
    let deals = s.ok("list_deals", json!({"from": 0, "to": i64::MAX})).await;
    assert_eq!(deals["deals"][0]["position"], ticket);
}

#[tokio::test]
async fn a_repeated_partial_close_closes_once() {
    let s = setup(trading()).await;
    let mut order = buy("1");
    order["volume"] = json!(0.02);
    let placed = s.ok("place_order", order).await;
    let close = json!({"ticket": placed["result"]["ticket"], "partial": {"volume": 0.01, "currentVolume": 0.02}});
    s.ok("close_position", close.clone()).await;
    assert_eq!(s.error("close_position", close).await, "invalidArgument");
    assert_eq!(s.sim.state().positions[1].volume, 0.01);
}

#[tokio::test]
async fn warns_about_an_unknown_outcome() {
    let s = setup(trading()).await;
    s.sim.state().fail = Some(Fail::Unknown);
    let answer = s.ok("place_order", buy("1")).await;
    assert_eq!(answer["result"]["status"], "unknown");
    assert!(answer["warning"].as_str().unwrap().contains("Do not send it again"));
    assert_eq!(s.ok("get_limits", json!({})).await["limits"]["unknownOrders"], json!(["1"]));
}

#[tokio::test]
async fn tools_are_described_and_none_changes_a_limit() {
    let s = setup(None).await;
    let tools = s.client.list_all_tools().await.unwrap();
    let mut writing = Vec::new();
    for tool in &tools {
        assert!(tool.description.as_ref().is_some_and(|d| !d.is_empty()), "{}", tool.name);
        if tool.annotations.as_ref().unwrap().read_only_hint != Some(true) {
            writing.push(tool.name.as_ref());
        }
    }
    writing.sort();
    #[rustfmt::skip]
    assert_eq!(writing, [
        "add_alarm", "add_indicator", "apply_template", "arrange_charts", "cancel_order", "change_alarm", "change_drawing",
        "change_indicator", "change_look", "change_overlays", "change_theme", "change_watchlist", "close_position", "compare_symbols",
        "delete_layout", "delete_script", "delete_template", "delete_watchlist", "draw", "mark_history", "modify_order",
        "open_layout", "place_order", "remove_alarm", "remove_drawings", "remove_indicator", "save_layout", "save_script",
        "save_template", "search_inputs", "set_journal_note", "set_journal_tags", "set_recording", "show_chart", "show_range", "start_screener", "walk_forward",
    ]);
    // A misspelt field must not be ignored.
    let mut order = buy("1");
    order["stopLoss"] = json!(1.0);
    let params = CallToolRequestParams::new("place_order").with_arguments(order.as_object().unwrap().clone());
    let refused = s.client.call_tool(params).await;
    assert!(refused.is_err() || refused.is_ok_and(|r| r.is_error == Some(true)));
}

#[tokio::test]
async fn only_with_the_token_and_not_for_web_pages() {
    let s = setup(None).await;
    let http = reqwest::Client::new();
    let status = async |token: &str, header: Option<(&str, &str)>| {
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"x","version":"1"}}}"#;
        let mut request = http
            .post(&s.url)
            .header("Authorization", format!("Bearer {token}"))
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .body(body);
        if let Some((name, value)) = header {
            request = request.header(name, value);
        }
        request.send().await.unwrap().status().as_u16()
    };
    assert_eq!(status(TOKEN, None).await, 200);
    assert_eq!(status("wrong", None).await, 401);
    assert_eq!(status("", None).await, 401);
    assert_eq!(status(TOKEN, Some(("Origin", "http://evil.example"))).await, 403);
    assert_eq!(status(TOKEN, Some(("Host", "evil.example"))).await, 403);
}

#[test]
fn the_token_is_kept_and_private() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("token");
    let token = lumenview_mcp::token(&path).unwrap();
    assert_eq!(token.len(), 64);
    assert_eq!(lumenview_mcp::token(&path).unwrap(), token);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[tokio::test]
async fn says_what_to_do_while_the_positions_are_uncertain() {
    let s = setup(trading()).await;
    let own = s.ok("place_order", buy("own")).await["result"]["ticket"].clone();
    s.sim.state().unconfirmed = true;
    for (tool, args) in [
        ("list_positions", json!({})),
        ("list_pending_orders", json!({})),
        ("place_order", buy("1")),
        ("close_position", json!({"ticket": own})),
    ] {
        let r = s.raw(tool, args).await;
        let body = r.structured_content.unwrap();
        assert_eq!((r.is_error, &body["error"]["code"]), (Some(true), &json!("unconfirmed")), "{tool}");
        assert!(body["advice"].as_str().unwrap().contains("tell the user"));
    }
    assert_eq!(s.sim.state().sent.len(), 1);
}
