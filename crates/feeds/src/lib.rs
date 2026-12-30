//! Data sources besides the broker. They only tell something: orders go to
//! MT5 and nowhere else. `docs/data-feeds.md` explains the rules.
//!
//! Tools never ask which source it is, only what it can do for a symbol.

pub mod binance;
mod book;
pub mod capital;
mod hub;
pub mod mt5;
mod need;
mod rights;
#[cfg(test)]
mod tests;
mod vault;

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use lumenview_api::{Side, Timeframe};
use rustls::crypto::{CryptoProvider, ring};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

pub use book::Level;
pub use hub::{Checked, Hub, Kept, MOST_SYMBOLS, Reading, Share, State, Status};
pub use mt5::Mt5;
pub use need::{Access, Guess, Need};
pub use rights::{Labeled, Rights, Withheld};
pub use vault::{Locked, Memory, Secret, System, Vault};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Id {
    Mt5,
    Capital,
    Binance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Support {
    Yes,
    No,
    /// Nobody has checked it. Nothing may rely on it.
    Unmeasured,
}

/// What the volume of a source counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Volume {
    No,
    /// Changes of the price.
    Ticks,
    /// Contracts that were really traded.
    Traded,
    /// The source has a number but does not say what it counts.
    Unclear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Book {
    No,
    Unmeasured,
    /// One is only the best bid and ask.
    Levels(u16),
}

/// What a source can do for one instrument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Abilities {
    pub quotes: Support,
    pub candles: Support,
    pub volume: Volume,
    pub book: Book,
    /// Every single order in the book (MBO).
    pub orders: Support,
    /// Trades that say whether the buyer or the seller caused them.
    pub sides: Support,
    pub sentiment: Support,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Instrument {
    /// As the source calls it.
    pub id: String,
    pub name: String,
    pub abilities: Abilities,
}

/// Of the customers of one source. Never mixed with that of another.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sentiment {
    pub instrument: String,
    /// Percent.
    pub long: f64,
    pub short: f64,
}

/// Not a candle of `lumenview-api` on purpose: whatever trades takes only
/// those, so the price of another source cannot get there by mistake.
///
/// Made of bids, like those of MT5.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bar {
    /// Its begin in milliseconds on the clock of the source, see [`Source::clock`].
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    /// See [`Abilities::volume`].
    pub volume: Option<f64>,
    pub closed: bool,
}

/// What a stream tells. `time` is on the clock of the source, `at` the arrival
/// by this computer's clock in UTC, both in milliseconds.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Trade {
        time: i64,
        at: i64,
        price: f64,
        size: f64,
        /// Who caused it. The other side was waiting in the book.
        aggressor: Side,
    },
    /// The best levels, not only what changed. The best come first.
    Book { time: i64, at: i64, bids: Vec<Level>, asks: Vec<Level> },
    /// Before the next event something may be missing.
    Gap(Reason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    Connection,
    /// The source left something out.
    Missed,
    /// This program did not keep up.
    TooSlow,
}

/// Never carries what the source said: an address or an answer can hold secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    /// The source does not accept the access. It is not tried again by itself.
    Rejected,
    /// No connection, or no answer in time.
    Unreachable,
    /// Too many requests.
    Limited,
    /// The answer makes no sense.
    Unexpected,
    UnknownInstrument,
    /// The source has no such data.
    Unsupported,
}

pub type Result<T> = std::result::Result<T, Failure>;

#[async_trait]
pub trait Source: Send + Sync {
    fn id(&self) -> Id;
    fn rights(&self) -> Rights;

    /// Minutes that its clock is ahead of UTC right now, `None` if not known.
    async fn clock(&self) -> Option<i32>;

    /// Instruments whose name fits.
    async fn search(&self, text: &str) -> Result<Vec<Instrument>>;

    /// The newest `count` bars that begin before `to`, ascending.
    async fn bars(&self, instrument: &str, tf: Timeframe, to: Option<i64>, count: u32) -> Result<Vec<Bar>>;

    /// One that the source does not have is missing in the answer.
    async fn sentiment(&self, instruments: &[String]) -> Result<Vec<Sentiment>>;
}

/// Unix milliseconds.
pub(crate) fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

pub(crate) fn provider() -> Arc<CryptoProvider> {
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
async fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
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

/// Follows no redirect, and gives every status back as an answer.
pub(crate) fn agent(limit: Duration, only_https: bool) -> Agent {
    let tls = TlsConfig::builder().root_certs(RootCerts::WebPki).unversioned_rustls_crypto_provider(provider()).build();
    let config = Agent::config_builder()
        .timeout_global(Some(limit))
        .tls_config(tls)
        .https_only(only_https)
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent("LumenView");
    config.build().new_agent()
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
