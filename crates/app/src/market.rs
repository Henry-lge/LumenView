//! The marketplace: a list in a public repository, and the files it names.
//!
//! It is read when the user opens it, never before, and the requests say
//! nothing about the user. The list tells the checksum of each file. A file
//! that does not fit it is not given on. Nothing here installs or runs
//! anything, and nobody checked what the files do.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use lumenview_plugins::{Right, hash};
use serde::{Deserialize, Serialize};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

const SOURCE: &str = "https://raw.githubusercontent.com/Henry-lge/lumenview-plugins/main";
const LIMIT: Duration = Duration::from_secs(15);
const MAX_LIST: u64 = 2 << 20;
const MAX_FILE: u64 = 256 << 10;
const MOST: usize = 2000;
/// Opening the page again and again asks only once.
const FRESH: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// In Python.
    Plugin,
    /// Both in Pine.
    Indicator,
    Strategy,
    /// Only data, see `web/src/market/shared.ts`.
    View,
    Template,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct About {
    pub de: String,
    pub en: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub author: String,
    pub about: About,
    pub license: String,
    pub version: String,
    pub date: String,
    pub file: String,
    pub sha256: String,
    #[serde(default)]
    pub rights: Vec<Right>,
    /// How many cards or indicators are in a view or a template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u8>,
}

#[derive(Deserialize)]
struct List {
    format: u32,
    entries: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// The list could not be read now. What is here was read before.
    pub failed: bool,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "code")]
pub enum Error {
    /// Not in the list, or in another version by now.
    NotFound,
    Unreachable,
    /// The file is not the one that the list means.
    Checksum,
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Market(Arc<Inner>);

struct Inner {
    source: String,
    last: Mutex<Option<(Instant, Vec<Entry>)>>,
    /// One request at a time.
    reading: tokio::sync::Mutex<()>,
}

impl Market {
    /// `source` replaces the address, for tests.
    pub fn new(source: Option<String>) -> Self {
        let source = source.unwrap_or_else(|| SOURCE.into());
        Self(Arc::new(Inner { source, last: Mutex::default(), reading: Default::default() }))
    }

    fn last(&self) -> MutexGuard<'_, Option<(Instant, Vec<Entry>)>> {
        self.0.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn fresh(&self) -> Option<Vec<Entry>> {
        self.last().as_ref().filter(|(at, _)| at.elapsed() < FRESH).map(|(_, all)| all.clone())
    }

    pub async fn view(&self) -> View {
        let _one = self.0.reading.lock().await;
        if let Some(entries) = self.fresh() {
            return View { failed: false, entries };
        }
        let raw = fetch(format!("{}/index.json", self.0.source), MAX_LIST).await;
        match raw.and_then(|raw| entries(&raw)) {
            Some(entries) => {
                *self.last() = Some((Instant::now(), entries.clone()));
                View { failed: false, entries }
            }
            None => {
                View { failed: true, entries: self.last().as_ref().map(|(_, all)| all.clone()).unwrap_or_default() }
            }
        }
    }

    /// The text of what the user looks at. It is certainly the one that the list means.
    pub async fn read(&self, id: &str, version: &str) -> Result<String, Error> {
        let entry =
            self.last().as_ref().and_then(|(_, all)| all.iter().find(|e| e.id == id && e.version == version).cloned());
        let entry = entry.ok_or(Error::NotFound)?;
        let raw = fetch(format!("{}/{}", self.0.source, entry.file), MAX_FILE).await.ok_or(Error::Unreachable)?;
        let text = String::from_utf8(raw).map_err(|_| Error::Checksum)?;
        if hash(&text) == entry.sha256 { Ok(text) } else { Err(Error::Checksum) }
    }
}

/// Leaves out what makes no sense or what only a newer program knows, not the whole list.
fn entries(raw: &[u8]) -> Option<Vec<Entry>> {
    let list: List = serde_json::from_slice(raw).ok().filter(|l: &List| l.format == 1)?;
    let mut all: Vec<Entry> = vec![];
    for value in list.entries.into_iter().take(MOST) {
        let Ok(entry) = serde_json::from_value::<Entry>(value) else { continue };
        if is_fine(&entry) && all.iter().all(|e| e.id != entry.id) {
            all.push(entry);
        }
    }
    Some(all)
}

fn is_fine(e: &Entry) -> bool {
    let short =
        |s: &str, most: usize| !s.trim().is_empty() && s.chars().count() <= most && !s.chars().any(char::is_control);
    let id = e.id.len() <= 40 && !e.id.is_empty();
    let id = id && e.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let version =
        short(&e.version, 20) && e.version.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let end = match e.kind {
        Kind::Plugin => "py",
        Kind::Indicator | Kind::Strategy => "pine",
        Kind::View | Kind::Template => "json",
    };
    let counted = matches!(e.kind, Kind::View | Kind::Template);
    id && version
        && (e.kind == Kind::Plugin || e.rights.is_empty())
        && e.count.is_some_and(|n| n > 0) == counted
        // It becomes a part of an address.
        && e.file == format!("plugins/{}/{}.{end}", e.id, e.version)
        && short(&e.title, 80)
        && short(&e.author, 80)
        && short(&e.license, 40)
        && short(&e.date, 10)
        && short(&e.about.de, 500)
        && short(&e.about.en, 500)
        && e.sha256.len() == 64
}

/// `None` if there is no usable answer.
async fn fetch(address: String, most: u64) -> Option<Vec<u8>> {
    let task = lumenview_sources::aside(move || {
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(lumenview_sources::crypto_provider())
            .build();
        let config = Agent::config_builder().timeout_global(Some(LIMIT)).tls_config(tls).max_redirects(0);
        let agent = config.user_agent("LumenView").build().new_agent();
        let mut answer = agent.get(address).call().ok()?;
        (answer.status() == 200).then_some(())?;
        answer.body_mut().with_config().limit(most).read_to_vec().ok()
    });
    task.await?
}
