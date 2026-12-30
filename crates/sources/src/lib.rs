//! Figures that no broker has. Each source is a public one that allows this
//! use, without a key or an account, see `docs/external-sources.md`.
//!
//! A request never says anything about the user: it is the same for everybody,
//! whatever charts or positions are open. It is made at most once an hour, and
//! only while somebody looks.
//!
//! Every figure carries the time it was published. Whoever looks back must
//! leave out what was not published yet: the COT report comes days after the
//! day it is about.

mod cot;
mod time;
mod treasury;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustls::crypto::{CryptoProvider, ring};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

pub use cot::{MARKETS, Market, Report, Sides, markets_of};
pub use treasury::Yield;

const LIMIT: Duration = Duration::from_secs(40);
const MAX_ANSWER: u64 = 32 << 20;
const HOUR: i64 = 3_600_000;
pub(crate) const DAY: i64 = 24 * HOUR;
/// After a failure.
const RETRY: i64 = 10 * 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Id {
    Cot,
    Treasury,
}

/// When something was published.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Published {
    /// Unix milliseconds, UTC.
    pub at: i64,
    /// The source told it itself. Otherwise it is a time by which it is
    /// usually out, rather too late than too early.
    pub certain: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    /// No connection, or no answer in time.
    Unreachable,
    /// The source wants fewer requests, or none.
    Refused,
    /// The answer makes no sense, probably because the source changed its format.
    Unreadable,
}

/// How a source is doing. The same for all, so that one more needs no new page.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub id: Id,
    pub on: bool,
    /// Who made the figures.
    pub origin: &'static str,
    pub page: &'static str,
    /// When it last answered, `None` if never.
    pub read: Option<i64>,
    /// Why the last attempt failed. What was read before stays.
    pub failure: Option<Failure>,
    /// The day that the newest figure is about, in Unix milliseconds.
    pub as_of: Option<i64>,
    pub published: Option<Published>,
}

/// Figures with their source, so that they are never shown without it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer<T> {
    pub source: Status,
    pub values: T,
}

/// Where to ask, for tests.
#[derive(Debug, Clone)]
pub struct Addresses {
    pub cot: String,
    pub treasury: String,
}

impl Default for Addresses {
    fn default() -> Self {
        Self { cot: cot::ADDRESS.into(), treasury: treasury::ADDRESS.into() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Saved<T> {
    on: bool,
    read: i64,
    tried: i64,
    failure: Option<Failure>,
    /// Ascending.
    values: Vec<T>,
}

impl<T> Default for Saved<T> {
    fn default() -> Self {
        Self { on: true, read: 0, tried: 0, failure: None, values: vec![] }
    }
}

trait Figure: Clone + Serialize + DeserializeOwned + Send + 'static {
    const ID: Id;
    const FILE: &'static str;
    const ORIGIN: &'static str;
    const PAGE: &'static str;
    fn as_of(&self) -> i64;
    fn published(&self) -> Published;
    fn set_published(&mut self, published: Published);
    /// The same figure in a newer version.
    fn is_same(&self, other: &Self) -> bool;
    /// Asks for what is newer than `known`, or everything.
    fn fetch(address: &str, known: &[Self]) -> Result<Vec<Self>, Failure>;
}

struct Feed<T> {
    /// `None`: memory only.
    path: Option<PathBuf>,
    address: String,
    saved: Mutex<Saved<T>>,
    /// One request at a time.
    reading: tokio::sync::Mutex<()>,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl<T: Figure> Feed<T> {
    fn open(dir: Option<&PathBuf>, address: String) -> Self {
        let path = dir.map(|d| d.join(T::FILE));
        let saved = path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|raw| serde_json::from_slice(&raw).ok());
        Self { path, address, saved: Mutex::new(saved.unwrap_or_default()), reading: Default::default() }
    }

    fn saved(&self) -> MutexGuard<'_, Saved<T>> {
        self.saved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it could be stored. It counts until the program ends either way.
    fn store(&self, saved: &Saved<T>) -> bool {
        let Some(path) = &self.path else { return true };
        let new = path.with_extension("json.tmp");
        let write = || std::fs::write(&new, serde_json::to_vec(saved)?).and_then(|()| std::fs::rename(&new, path));
        write().is_ok()
    }

    fn is_due(&self) -> bool {
        let (s, now) = (self.saved(), now());
        // A clock that was set back must not stop it.
        let over = |since: i64, wait: i64| !(since..since + wait).contains(&now);
        s.on && over(s.read, HOUR) && over(s.tried, RETRY)
    }

    async fn refresh(&self) {
        if !self.is_due() {
            return;
        }
        let _one = self.reading.lock().await;
        // Somebody else may have done it meanwhile.
        if !self.is_due() {
            return;
        }
        let (address, known) = (self.address.clone(), self.saved().values.clone());
        let got = aside(move || T::fetch(&address, &known)).await;
        let mut saved = self.saved();
        saved.tried = now();
        match got.unwrap_or(Err(Failure::Unreadable)) {
            Ok(new) => {
                saved.read = saved.tried;
                saved.failure = None;
                saved.values = merged(std::mem::take(&mut saved.values), new);
            }
            Err(failure) => saved.failure = Some(failure),
        }
        self.store(&saved);
    }

    fn turn(&self, on: bool) -> bool {
        let mut saved = self.saved();
        saved.on = on;
        self.store(&saved)
    }

    fn status(&self) -> Status {
        let s = self.saved();
        Status {
            id: T::ID,
            on: s.on,
            origin: T::ORIGIN,
            page: T::PAGE,
            read: (s.read > 0).then_some(s.read),
            failure: s.failure,
            as_of: s.values.last().map(T::as_of),
            published: s.values.last().map(T::published),
        }
    }

    /// Nothing while it is switched off.
    async fn read(&self, wanted: impl Fn(&T) -> bool) -> Answer<Vec<T>> {
        self.refresh().await;
        let source = self.status();
        let saved = self.saved();
        let all = saved.values.iter().filter(|v| saved.on && wanted(v));
        Answer { source, values: all.cloned().collect() }
    }
}

fn merged<T: Figure>(mut all: Vec<T>, new: Vec<T>) -> Vec<T> {
    // Few are known if there are many new ones, and the other way round.
    for mut n in new {
        let same = all.iter().rposition(|v| v.is_same(&n));
        match same {
            Some(at) => {
                // A correction, or a source that rebuilds its files, does not make it later.
                if all[at].published().certain {
                    n.set_published(all[at].published());
                }
                all[at] = n;
            }
            None => all.push(n),
        }
    }
    all.sort_by_key(T::as_of);
    all
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Sources(Arc<Inner>);

struct Inner {
    cot: Feed<Report>,
    treasury: Feed<Yield>,
}

impl Sources {
    /// Without a folder everything is asked for again after a restart.
    pub fn open(dir: Option<PathBuf>, addresses: Addresses) -> Self {
        Self(Arc::new(Inner {
            cot: Feed::open(dir.as_ref(), addresses.cot),
            treasury: Feed::open(dir.as_ref(), addresses.treasury),
        }))
    }

    /// Asks nobody.
    pub fn status(&self) -> Vec<Status> {
        vec![self.0.cot.status(), self.0.treasury.status()]
    }

    /// Whether it could be stored.
    pub fn turn(&self, id: Id, on: bool) -> bool {
        match id {
            Id::Cot => self.0.cot.turn(on),
            Id::Treasury => self.0.treasury.turn(on),
        }
    }

    /// The reports about one of [`MARKETS`] that were published from `from` to before `to`.
    pub async fn cot(&self, market: &str, from: i64, to: i64) -> Answer<Vec<Report>> {
        self.0.cot.read(|r| r.market == market && (from..to).contains(&r.published.at)).await
    }

    /// The yields that were published from `from` to before `to`, one a day.
    pub async fn yields(&self, from: i64, to: i64) -> Answer<Vec<Yield>> {
        self.0.treasury.read(|y| (from..to).contains(&y.published.at)).await
    }
}

/// What encrypts connections to web addresses.
pub fn crypto_provider() -> Arc<CryptoProvider> {
    // Marked deprecated for having no post-quantum key exchange. It needs no C libraries.
    #[expect(deprecated)]
    Arc::new(ring::default_provider())
}

/// Runs a request beside the runtime. The end of the program waits for all of
/// `spawn_blocking`, and a network that hangs would keep it alive for that long
/// without a window. So this is only for what may be cut off: whatever is
/// written belongs on the runtime. `None` if it panicked.
///
/// A request goes on even if nobody waits for it any more, so it keeps its
/// place until it is over. Else many given up ones would pile up.
pub async fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    static PLACES: Semaphore = Semaphore::const_new(16);
    let place = PLACES.acquire().await.ok()?;
    let (tell, told) = tokio::sync::oneshot::channel();
    let thread = std::thread::Builder::new().name("request".into());
    let run = move || {
        let _place = place;
        drop(tell.send(work()));
    };
    thread.spawn(run).ok()?;
    told.await.ok()
}

fn get(address: &str, query: &[(&str, &str)]) -> Result<Vec<u8>, Failure> {
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(crypto_provider())
        .build();
    let config = Agent::config_builder().timeout_global(Some(LIMIT)).tls_config(tls).max_redirects(0);
    let agent = config.user_agent("LumenView").build().new_agent();
    let mut answer = agent.get(address).query_pairs(query.iter().copied()).call().map_err(|e| match e {
        ureq::Error::StatusCode(403 | 429) => Failure::Refused,
        ureq::Error::StatusCode(_) => Failure::Unreadable,
        _ => Failure::Unreachable,
    })?;
    // A redirect is not followed.
    if answer.status() != 200 {
        return Err(Failure::Unreadable);
    }
    answer.body_mut().with_config().limit(MAX_ANSWER).read_to_vec().map_err(|_| Failure::Unreachable)
}

#[cfg(test)]
mod aside_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::time::timeout;

    #[tokio::test]
    async fn requests_given_up_do_not_pile_up() {
        let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        // Held for as long as the network hangs.
        let hangs = Arc::new(AtomicBool::new(true));
        for _ in 0..100 {
            let (now, most, hangs) = (now.clone(), most.clone(), hangs.clone());
            let request = super::aside(move || {
                most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                while hangs.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                now.fetch_sub(1, Ordering::SeqCst);
            });
            assert!(timeout(Duration::from_millis(5), request).await.is_err());
        }
        assert_eq!(most.load(Ordering::SeqCst), 16);
        hangs.store(false, Ordering::SeqCst);
        // Their places are free again after that.
        assert_eq!(timeout(Duration::from_secs(5), super::aside(|| 7)).await, Ok(Some(7)));
    }
}
