//! The marketplace against a server on this computer.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::routing::get;
use lumenview::market::{Error, Kind, Market};
use serde_json::{Value, json};

const FILE: &str = "# /// lumenview\n";
/// Of `FILE`.
const SUM: &str = "c09aa9056a5ae3f111f51b21c158eca770361658eacd262b140b9686ce17bae2";

fn entry(id: &str, more: Value) -> Value {
    let mut e = json!({
        "id": id, "kind": "plugin", "title": "One", "author": "me", "about": { "de": "Eins", "en": "One" }, "license": "MIT",
        "version": "1.0", "date": "2026-12-29", "file": format!("plugins/{id}/1.0.py"), "sha256": SUM, "rights": ["candles"],
    });
    e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    e
}

async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    source
}

#[tokio::test]
async fn only_what_makes_sense_and_fits_its_checksum() {
    let list = json!({ "format": 1, "entries": [
        entry("one", json!({})),
        entry("one", json!({ "title": "Twice" })),
        entry("other", json!({ "sha256": "0".repeat(64) })),
        entry("gone", json!({})),
        entry("up", json!({ "file": "plugins/../../secret.py" })),
        entry("Large", json!({})),
        entry("net", json!({ "rights": ["internet"] })),
        entry("view", json!({ "kind": "view", "file": "plugins/view/1.0.json", "rights": [], "count": 4 })),
        entry("curious", json!({ "kind": "view", "file": "plugins/curious/1.0.json", "count": 4 })),
        entry("uncounted", json!({ "kind": "template", "file": "plugins/uncounted/1.0.json", "rights": [] })),
        entry("code", json!({ "kind": "template", "rights": [], "count": 1 })),
        entry("script", json!({ "kind": "strategy", "file": "plugins/script/1.0.pine", "rights": [] })),
        "nothing",
    ] });
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let index = move || {
        count.fetch_add(1, Ordering::Relaxed);
        async move { list.to_string() }
    };
    let router = Router::new()
        .route("/index.json", get(index))
        .route("/plugins/one/1.0.py", get(|| async { FILE }))
        .route("/plugins/other/1.0.py", get(|| async { FILE }));
    let market = Market::new(Some(serve(router).await));

    assert_eq!(market.read("one", "1.0").await, Err(Error::NotFound));
    let (view, again) = tokio::join!(market.view(), market.view());
    assert!(!view.failed && view.entries == again.entries);
    assert_eq!(asked.load(Ordering::Relaxed), 1);
    let ids: Vec<_> = view.entries.iter().map(|e| (e.id.as_str(), e.kind)).collect();
    let plugin = Kind::Plugin;
    assert_eq!(
        ids,
        [("one", plugin), ("other", plugin), ("gone", plugin), ("view", Kind::View), ("script", Kind::Strategy)]
    );
    assert_eq!(view.entries[0].title, "One");

    assert_eq!(market.read("one", "1.0").await.as_deref(), Ok(FILE));
    assert_eq!(market.read("one", "1.1").await, Err(Error::NotFound));
    assert_eq!(market.read("other", "1.0").await, Err(Error::Checksum));
    assert_eq!(market.read("gone", "1.0").await, Err(Error::Unreachable));
}

#[tokio::test]
async fn a_list_it_does_not_know_is_a_failure() {
    let router = Router::new().route("/index.json", get(|| async { r#"{"format":2,"entries":[]}"# }));
    let view = Market::new(Some(serve(router).await)).view().await;
    assert!(view.failed && view.entries.is_empty());
    assert!(Market::new(Some("http://127.0.0.1:9".into())).view().await.failed);
}
