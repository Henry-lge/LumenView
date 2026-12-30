//! The sources against a server on this computer that answers as the real ones did in December 2026.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::Query;
use axum::http::StatusCode;
use axum::routing::get;
use lumenview_sources::{Addresses, Failure, Id, Sides, Sources};

const DAY: i64 = 86_400_000;
/// 2026-12-28
const MONDAY: i64 = 1_798_416_000_000;

const COT: &str = r#"[
{":created_at":"2026-12-23T20:30:07.627Z","report_date_as_yyyy_mm_dd":"2026-12-21T00:00:00.000","cftc_contract_market_code":"099741","open_interest_all":"849851","noncomm_positions_long_all":"219442","noncomm_positions_short_all":"302521","comm_positions_long_all":"501656","comm_positions_short_all":"459310","nonrept_positions_long_all":"90094","nonrept_positions_short_all":"49361"},
{":created_at":"2026-12-23T20:30:07.627Z","report_date_as_yyyy_mm_dd":"2026-12-21T00:00:00.000","cftc_contract_market_code":"088691","open_interest_all":"370718","noncomm_positions_long_all":"219516"},
{":created_at":"2022-09-13T14:25:38.412Z","report_date_as_yyyy_mm_dd":"2020-06-02T00:00:00.000","cftc_contract_market_code":"099741","open_interest_all":"1","noncomm_positions_long_all":"0","noncomm_positions_short_all":"1","comm_positions_long_all":"1","comm_positions_short_all":"1","nonrept_positions_long_all":"1","nonrept_positions_short_all":"1"}
]"#;

fn entry(day: &str, updated: &str, value: &str) -> String {
    format!(
        "<entry><updated>{updated}</updated><content><m:properties><d:NEW_DATE m:type=\"Edm.DateTime\">{day}T00:00:00\
         </d:NEW_DATE><d:BC_10YEARX>1</d:BC_10YEARX>{value}</m:properties></content></entry>"
    )
}

fn ten(value: &str) -> String {
    format!("<d:BC_10YEAR m:type=\"Edm.Double\">{value}</d:BC_10YEAR>")
}

struct Fake {
    addresses: Addresses,
    asked: Arc<AtomicUsize>,
    queries: Arc<Mutex<Vec<String>>>,
}

async fn fake() -> Fake {
    let (asked, queries) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Vec::new())));
    let (count, seen) = (asked.clone(), queries.clone());
    let cot = move |Query(q): Query<HashMap<String, String>>| {
        count.fetch_add(1, Ordering::Relaxed);
        seen.lock().unwrap().push(q["$where"].clone());
        async { COT }
    };
    let treasury = |Query(q): Query<HashMap<String, String>>| async move {
        let entries = match q["field_tdr_date_value"].as_str() {
            "2026" => {
                entry("2026-12-24", "2026-12-28T08:00:00Z", &ten("5.04"))
                    + &entry("2026-12-25", "2026-12-25T20:00:00Z", "<d:BC_10YEAR m:null=\"true\" />")
                    + &entry("2026-12-28", "2026-12-28T20:49:09Z", &ten("5.04"))
            }
            _ => String::new(),
        };
        format!("<feed><title type=\"text\">DailyTreasuryYieldCurveRateData</title>{entries}</feed>")
    };
    let routes = Router::new().route("/cot", get(cot)).route("/yield", get(treasury));
    let routes = routes.route("/full", get(|| async { StatusCode::TOO_MANY_REQUESTS }));
    let routes = routes.route("/other", get(|| async { "<html>We moved</html>" }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, routes).await });
    Fake { addresses: Addresses { cot: format!("{at}/cot"), treasury: format!("{at}/yield") }, asked, queries }
}

#[tokio::test]
async fn reports_count_from_when_they_were_published() {
    let (fake, dir) = (fake().await, tempfile::tempdir().unwrap());
    let open = || Sources::open(Some(dir.path().into()), fake.addresses.clone());
    let s = open();
    let (a, b) = tokio::join!(s.cot("EUR", 0, i64::MAX), s.cot("EUR", 0, i64::MAX));
    assert_eq!((&a, a.values.len(), fake.asked.load(Ordering::Relaxed)), (&b, 2, 1));
    let new = &a.values[1];
    assert_eq!(new.as_of, MONDAY - 7 * DAY);
    assert_eq!((new.published.at, new.published.certain), (1_798_057_807_000, true));
    assert_eq!(new.speculators, Sides { long: 219_442, short: 302_521 });
    // Loaded into the database years later: nobody told when it was published.
    let old = &a.values[0];
    assert_eq!((old.published.at - old.as_of, old.published.certain), (7 * DAY, false));
    assert_eq!(old.speculators.long, 0);
    // The day before it was published nobody could know it.
    assert_eq!(s.cot("EUR", 0, new.as_of + 2 * DAY).await.values.len(), 1);
    // One without all figures is not there instead of being 0.
    assert!(s.cot("XAU", 0, i64::MAX).await.values.is_empty());

    let source = a.source;
    assert_eq!((source.id, source.failure, source.as_of), (Id::Cot, None, Some(new.as_of)));
    // Always about all markets, so nobody learns what the user looks at.
    let asked = fake.queries.lock().unwrap()[0].clone();
    assert!(asked.contains("'099741'") && asked.contains("'088691'") && asked.contains("'133741'"));

    // After a restart it is still known and not asked for again.
    let s = open();
    assert_eq!(s.cot("EUR", 0, i64::MAX).await.values, a.values);
    assert!(s.turn(Id::Cot, false));
    let off = open().cot("EUR", 0, i64::MAX).await;
    assert!(!off.source.on && off.values.is_empty());
    assert_eq!(fake.asked.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn yields_of_days_without_one_are_missing() {
    let s = Sources::open(None, fake().await.addresses);
    let all = s.yields(0, i64::MAX).await;
    let told: Vec<_> = all.values.iter().map(|y| (y.as_of, y.ten_years, y.published.certain)).collect();
    assert_eq!(told, [(MONDAY - 4 * DAY, 5.04, false), (MONDAY, 5.04, true)]);
    assert_eq!(all.values[0].published.at, MONDAY - 3 * DAY);
    assert_eq!(all.source.published, Some(all.values[1].published));
}

#[tokio::test]
async fn a_failure_is_told_and_not_repeated_at_once() {
    let base = fake().await.addresses.cot.replace("/cot", "");
    let addresses = Addresses { cot: format!("{base}/full"), treasury: format!("{base}/other") };
    let s = Sources::open(None, addresses);
    let cot = s.cot("EUR", 0, i64::MAX).await;
    assert_eq!((cot.source.failure, cot.source.read, cot.values.len()), (Some(Failure::Refused), None, 0));
    assert_eq!(s.yields(0, i64::MAX).await.source.failure, Some(Failure::Unreadable));
    let nobody = Addresses { cot: "http://127.0.0.1:9/".into(), treasury: "http://127.0.0.1:9/".into() };
    let s = Sources::open(None, nobody);
    assert_eq!(s.cot("EUR", 0, i64::MAX).await.source.failure, Some(Failure::Unreachable));
    assert_eq!(s.status()[0].failure, Some(Failure::Unreachable));
}

#[test]
fn a_network_that_hangs_does_not_keep_the_program_alive() {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    // It accepts and never answers.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/x", silent.local_addr().unwrap());
    let sources = Sources::open(None, Addresses { cot: address.clone(), treasury: address });
    sources.turn(Id::Cot, true);
    runtime.spawn(async move { sources.cot("EUR", 0, i64::MAX).await });
    let _open = silent.accept().unwrap();
    let end = std::time::Instant::now();
    drop(runtime);
    assert!(end.elapsed() < std::time::Duration::from_secs(5), "{:?}", end.elapsed());
}
