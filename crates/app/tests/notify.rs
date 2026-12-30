//! Alarms on their way out, to a stand-in for Telegram and for a webhook.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use lumenview::notify::{Alarm, Notifier, Problem};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::time::{sleep, timeout};

const TOKEN: &str = "123456789:AAtest_token-for-the-stand-in";

#[derive(Default)]
struct Seen {
    /// What a user wrote to the bot, oldest first.
    written: Vec<Value>,
    /// Texts to the chat, and what the webhook got.
    sent: Vec<Value>,
    hooked: Vec<Value>,
    /// Answers to give instead, the next one first.
    trouble: Vec<(u16, Value)>,
}

type Shared = Arc<Mutex<Seen>>;

/// Answers like <https://core.telegram.org/bots/api>.
async fn telegram(
    State(s): State<Shared>,
    Path((bot, method)): Path<(String, String)>,
    Json(q): Json<Value>,
) -> Response {
    let answer = |status: u16, body: Value| (StatusCode::from_u16(status).unwrap(), Json(body)).into_response();
    if bot != format!("bot{TOKEN}") {
        return answer(401, json!({"ok": false, "error_code": 401, "description": "Unauthorized"}));
    }
    let mut s = s.lock().unwrap();
    if !s.trouble.is_empty() {
        let (status, body) = s.trouble.remove(0);
        return answer(status, body);
    }
    let result = match method.as_str() {
        "getMe" => json!({"id": 1, "is_bot": true, "first_name": "Test", "username": "stand_in_bot"}),
        "getUpdates" => {
            let from = q["offset"].as_i64().unwrap();
            s.written.iter().filter(|u| u["update_id"].as_i64().unwrap() >= from).cloned().collect()
        }
        "sendMessage" => {
            s.sent.push(q);
            json!({"message_id": 1})
        }
        _ => return answer(404, json!({"ok": false, "error_code": 404, "description": "Not Found"})),
    };
    answer(200, json!({"ok": true, "result": result}))
}

async fn hook(State(s): State<Shared>, Json(body): Json<Value>) -> StatusCode {
    s.lock().unwrap().hooked.push(body);
    StatusCode::NO_CONTENT
}

async fn stand_in() -> (Shared, String) {
    let seen = Shared::default();
    let router = Router::new()
        .route("/{bot}/{method}", post(telegram))
        .route("/hook", post(hook))
        .route("/moved", post(async || (StatusCode::FOUND, [("location", "/hook")])))
        .with_state(seen.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    (seen, address)
}

fn alarm(text: &str) -> Alarm {
    Alarm { symbol: "EURUSD".into(), from: "Preis".into(), text: text.into(), detail: None, timeframe: None, time: 1 }
}

async fn until(done: impl Fn() -> bool) {
    let wait = async {
        while !done() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(10), wait).await.expect("in time");
}

fn message(id: i64, chat: i64, text: &str) -> Value {
    json!({"update_id": id, "message": {"text": text, "chat": {"id": chat, "first_name": "Someone"}}})
}

async fn connected(seen: &Shared, n: &Notifier) {
    n.set_bot(TOKEN).await.unwrap();
    let view = serde_json::to_value(n.view()).unwrap();
    let code = view["telegram"]["code"].as_str().unwrap().to_owned();
    // A stranger who writes to the bot gets nothing.
    seen.lock().unwrap().written.push(message(5, 666, "/start"));
    assert_eq!(n.pair().await, Ok(false));
    seen.lock().unwrap().written.push(message(6, 77, &format!("/start {code}")));
    assert_eq!(n.pair().await, Ok(true));
}

#[tokio::test]
async fn an_alarm_reaches_the_phone_and_the_webhook_once() {
    let (seen, address) = stand_in().await;
    let dir = tempfile::tempdir().unwrap();
    let open = || Notifier::open(Some(dir.path().into()), Some(address.clone()));
    let n = open();
    n.send(alarm("before anything is set"));
    connected(&seen, &n).await;
    n.add_webhook(&format!("{address}/hook")).unwrap();
    assert_eq!(n.add_webhook(&format!("{address}/hook")), Err(Problem::Input), "twice");

    // Two windows find the same.
    n.send(alarm("one"));
    n.send(alarm("one"));
    n.send(alarm("two"));
    until(|| seen.lock().unwrap().sent.len() == 2 && seen.lock().unwrap().hooked.len() == 2).await;
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.sent[0]["chat_id"], 77);
        assert!(seen.sent[0]["text"].as_str().unwrap().contains("EURUSD: one"));
        assert!(seen.hooked.iter().any(|h| h["alarm"] == "two" && h["symbol"] == "EURUSD"));
    }

    // Nothing the interface gets has the secrets, and only the user can read the file.
    let view = serde_json::to_string(&n.view()).unwrap();
    assert!(!view.contains(TOKEN) && !view.contains("/hook"), "{view}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join("notify.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // The next start knows the chat, and off means off.
    let n = open();
    n.turn("telegram", false).unwrap();
    n.send(alarm("three"));
    until(|| seen.lock().unwrap().hooked.len() == 3).await;
    assert_eq!(seen.lock().unwrap().sent.len(), 2);
    n.turn("telegram", true).unwrap();
    assert_eq!(n.test("telegram", &alarm("test")).await, Ok(()));
    n.remove("telegram").unwrap();
    assert!(!std::fs::read_to_string(dir.path().join("notify.json")).unwrap().contains(TOKEN));
}

#[tokio::test]
async fn tells_what_is_wrong_and_tries_again_only_if_it_helps() {
    let (seen, address) = stand_in().await;
    let n = Notifier::open(None, Some(address.clone()));
    assert_eq!(n.set_bot("123456789:wrong").await, Err(Problem::Token));
    assert_eq!(n.set_bot("123456789:x/../../y").await, Err(Problem::Token));
    assert_eq!(n.pair().await, Err(Problem::Input), "no bot yet");
    connected(&seen, &n).await;

    let trouble = |status: u16, body: Value| seen.lock().unwrap().trouble.push((status, body));
    let problem = |n: &Notifier| serde_json::to_value(n.view()).unwrap()["telegram"]["last"]["problem"].clone();
    // Too many messages: it waits as long as it is told to.
    trouble(429, json!({"ok": false, "error_code": 429, "parameters": {"retry_after": 1}}));
    n.send(alarm("late"));
    until(|| problem(&n) == "refused").await;
    assert!(seen.lock().unwrap().sent.is_empty());
    until(|| seen.lock().unwrap().sent.len() == 1).await;
    until(|| problem(&n).is_null()).await;

    // Blocked by the user: no second try.
    trouble(403, json!({"ok": false, "error_code": 403, "description": "Forbidden: bot was blocked by the user"}));
    n.send(alarm("blocked"));
    until(|| problem(&n) == "chat").await;
    sleep(Duration::from_millis(2500)).await;
    assert_eq!(seen.lock().unwrap().sent.len(), 1);

    // It does not follow to other places.
    n.add_webhook(&format!("{address}/moved")).unwrap();
    n.add_webhook("http://127.0.0.1:9/nobody").unwrap();
    let view = serde_json::to_value(n.view()).unwrap();
    let id = |i: usize| view["webhooks"][i]["id"].as_str().unwrap().to_owned();
    assert_eq!(n.test(&id(0), &alarm("x")).await, Err(Problem::Refused));
    assert_eq!(n.test(&id(1), &alarm("x")).await, Err(Problem::Offline));
    assert!(seen.lock().unwrap().hooked.is_empty());

    // Another program reads what is written to the bot.
    let n = Notifier::open(None, Some(address));
    n.set_bot(TOKEN).await.unwrap();
    trouble(409, json!({"ok": false, "error_code": 409, "description": "Conflict"}));
    assert_eq!(n.pair().await, Err(Problem::InUse));
}
