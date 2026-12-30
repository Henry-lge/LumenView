//! The calendar against a server on this computer.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::routing::get;
use lumenview::calendar::{Calendar, Impact, Source};

const WEEK: &str = r#"[
  {"title":"CPI m/m","country":"USD","date":"2026-12-30T08:30:00-05:00","impact":"High","forecast":"0.3%","previous":""},
  {"title":"broken","country":"USD","date":"soon","impact":"High"},
  {"title":"Bank Holiday","country":"JPY","date":"2026-12-29T18:00:00-05:00","impact":"Holiday","forecast":"","previous":""}
]"#;

#[tokio::test]
async fn reads_once_and_remembers() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let answer = move || {
        count.fetch_add(1, Ordering::Relaxed);
        async { WEEK }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = format!("http://{}/week.json", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, Router::new().route("/week.json", get(answer))).await });
    let dir = tempfile::tempdir().unwrap();
    let open = |source: &str| Calendar::open(Some(dir.path().into()), Some(source.into()));

    // Nobody is asked before the user wants it.
    let c = open(&source);
    let off = c.view().await;
    assert!(!off.on && !off.ask && c.is_near("EURUSD", 5).is_none());
    assert_eq!(asked.load(Ordering::Relaxed), 0);
    assert!(c.choose(Some(Source::ForexFactory)));
    let (a, b) = tokio::join!(c.view(), c.view());
    assert_eq!((a.releases.len(), b.releases.len(), asked.load(Ordering::Relaxed)), (2, 2, 1));
    let cpi = &a.releases[1];
    assert_eq!((cpi.title.as_str(), cpi.impact, cpi.at), ("CPI m/m", Impact::High, 1_798_637_400_000));
    assert_eq!((cpi.forecast.as_deref(), cpi.previous.as_deref()), (Some("0.3%"), None));

    // After a restart it is still known and not asked for again.
    let c = open(&source);
    assert_eq!(c.view().await.releases, a.releases);
    assert!(c.choose(None));
    let off = open(&source).view().await;
    assert!(!off.on && off.releases.is_empty());
    assert_eq!(asked.load(Ordering::Relaxed), 1);
}

/// Who had it before it was a choice keeps it, and is asked once.
#[tokio::test]
async fn asks_those_who_had_it() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Calendar::open(Some(dir.path().into()), Some("http://127.0.0.1:9/".into()));
    let old = |on: bool| {
        std::fs::write(dir.path().join("calendar.json"), format!(r#"{{"on":{on},"read":0,"tried":0,"releases":[]}}"#))
    };
    old(false).unwrap();
    let v = open().view().await;
    assert_eq!((v.on, v.ask), (false, false));
    for (answer, on) in [(Some(Source::ForexFactory), true), (None, false)] {
        old(true).unwrap();
        let c = open();
        let v = c.view().await;
        assert_eq!((v.on, v.ask), (true, true));
        assert!(c.choose(answer));
        let v = open().view().await;
        assert_eq!((v.on, v.ask), (on, false));
    }
}

#[tokio::test]
async fn a_failure_is_told_and_not_repeated_at_once() {
    let c = Calendar::open(None, Some("http://127.0.0.1:9/".into()));
    c.choose(Some(Source::ForexFactory));
    let v = c.view().await;
    assert!(v.on && v.failed && v.read.is_none() && v.releases.is_empty());
    assert!(c.view().await.failed);
}
