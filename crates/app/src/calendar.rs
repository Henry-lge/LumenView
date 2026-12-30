//! The economic calendar: which figures come out when.
//!
//! It is off until the user picks a source. The only one so far is the weekly
//! export of Forex Factory, one public file for everybody.
//! The request says nothing about the user, and it is made at most once an
//! hour while somebody looks. Weeks that are over stay on this computer, as the
//! file only holds the current one.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

const FOREX_FACTORY: &str = "https://nfs.faireconomy.media/ff_calendar_thisweek.json";
const FILE: &str = "calendar.json";
const LIMIT: Duration = Duration::from_secs(15);
const MAX_ANSWER: u64 = 2 << 20;
const HOUR: i64 = 3_600_000;
/// After a failure.
const RETRY: i64 = 10 * 60_000;
/// How long weeks that are over are kept.
const KEPT: i64 = 90 * 24 * HOUR;
const MOST: usize = 5000;
/// Appointments are rarely moved, so rules still trust it for this long.
const USABLE: i64 = 24 * HOUR;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Impact {
    Holiday,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    /// Unix milliseconds.
    pub at: i64,
    pub title: String,
    /// For example USD, or ALL.
    pub currency: String,
    pub impact: Impact,
    pub forecast: Option<String>,
    pub previous: Option<String>,
}

/// As the file has it.
#[derive(Deserialize)]
struct Raw {
    title: String,
    country: String,
    date: String,
    impact: String,
    #[serde(default)]
    forecast: String,
    #[serde(default)]
    previous: String,
}

/// Where the calendar can come from. Each has its own terms, so only the user turns one on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    ForexFactory,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Saved {
    on: bool,
    /// What the user picked. Missing while it is on: it was on before it was a choice.
    source: Option<Source>,
    /// When the file was last read, and when that was last tried.
    read: i64,
    tried: i64,
    releases: Vec<Release>,
}

/// What the interface may know.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub on: bool,
    /// It is on from before it was a choice, and the user has not answered yet.
    pub ask: bool,
    /// When the calendar was last read, `None` if never.
    pub read: Option<i64>,
    /// The last attempt failed.
    pub failed: bool,
    pub releases: Vec<Release>,
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Calendar(Arc<Inner>);

struct Inner {
    /// `None`: memory only.
    path: Option<PathBuf>,
    source: String,
    saved: Mutex<Saved>,
    /// One request at a time.
    reading: tokio::sync::Mutex<()>,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Calendar {
    /// `source` replaces the address, for tests.
    pub fn open(dir: Option<PathBuf>, source: Option<String>) -> Self {
        let path = dir.map(|d| d.join(FILE));
        let saved = path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|raw| serde_json::from_slice(&raw).ok());
        Self(Arc::new(Inner {
            path,
            source: source.unwrap_or_else(|| FOREX_FACTORY.into()),
            saved: Mutex::new(saved.unwrap_or_default()),
            reading: Default::default(),
        }))
    }

    fn saved(&self) -> MutexGuard<'_, Saved> {
        self.0.saved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it could be stored. It counts until the program ends either way.
    fn store(&self, saved: &Saved) -> bool {
        let Some(path) = &self.0.path else { return true };
        let new = path.with_extension("json.tmp");
        let write = || std::fs::write(&new, serde_json::to_vec(saved)?).and_then(|()| std::fs::rename(&new, path));
        write().is_ok()
    }

    /// `None` turns it off.
    pub fn choose(&self, source: Option<Source>) -> bool {
        let mut saved = self.saved();
        (saved.on, saved.source) = (source.is_some(), source);
        self.store(&saved)
    }

    fn is_due(&self) -> bool {
        let (s, now) = (self.saved(), now());
        // A clock that was set back must not stop it.
        let over = |since: i64, wait: i64| !(since..since + wait).contains(&now);
        s.on && over(s.read, HOUR) && over(s.tried, RETRY)
    }

    /// Whether an important figure for `symbol` is less than `minutes` away, or
    /// came out so recently. `None`: nobody knows, as the calendar is off or old.
    /// Asks nobody.
    pub fn is_near(&self, symbol: &str, minutes: u32) -> Option<bool> {
        let (s, now) = (self.saved(), now());
        if !s.on || !(0..USABLE).contains(&(now - s.read)) {
            return None;
        }
        let own = currencies(symbol);
        let near = |r: &Release| (r.at - now).abs() <= i64::from(minutes) * 60_000;
        let matters = |r: &Release| r.currency == "ALL" || own.contains(&r.currency.as_str());
        Some(s.releases.iter().any(|r| r.impact == Impact::High && near(r) && matters(r)))
    }

    /// Everything that is known. Asks for news first if it is time for that.
    pub async fn view(&self) -> View {
        if self.is_due() {
            let _one = self.0.reading.lock().await;
            // Somebody else may have done it meanwhile.
            if self.is_due() {
                let got = fetch(self.0.source.clone()).await;
                let mut saved = self.saved();
                saved.tried = now();
                if let Some(new) = got {
                    saved.read = saved.tried;
                    saved.take(new);
                }
                self.store(&saved);
            }
        }
        let s = self.saved();
        let releases = if s.on { s.releases.clone() } else { vec![] };
        View {
            on: s.on,
            ask: s.on && s.source.is_none(),
            read: (s.read > 0).then_some(s.read),
            failed: s.tried > s.read,
            releases,
        }
    }
}

impl Saved {
    /// What is new replaces everything from its first day on: appointments can be moved or dropped.
    fn take(&mut self, mut new: Vec<Release>) {
        let Some(first) = new.iter().map(|r| r.at).min() else { return };
        let oldest = now() - KEPT;
        self.releases.retain(|r| r.at < first && r.at >= oldest);
        self.releases.append(&mut new);
        self.releases.sort_by_key(|r| r.at);
        let extra = self.releases.len().saturating_sub(MOST);
        self.releases.drain(..extra);
    }
}

/// The currencies whose figures move a symbol, by its name. The same as
/// `currenciesOf` in `web/src/calendar/news.ts`.
fn currencies(symbol: &str) -> Vec<&'static str> {
    const KNOWN: [&str; 9] = ["USD", "EUR", "GBP", "JPY", "CHF", "CAD", "AUD", "NZD", "CNY"];
    const OTHERS: [&str; 20] = [
        "CNH", "SEK", "NOK", "DKK", "PLN", "CZK", "HUF", "TRY", "ZAR", "MXN", "SGD", "HKD", "XAU", "XAG", "XPT", "XPD",
        "BTC", "ETH", "LTC", "XRP",
    ];
    /// Beginnings that need a digit next, beginnings, ends.
    type Names = (&'static [&'static str], &'static [&'static str], &'static [&'static str]);
    const BY_NAME: [(Names, &str); 7] = [
        (
            (
                &["GER", "DE", "EU", "EUSTX", "ESTX", "STOXX", "FRA", "ES", "ESP", "IT", "ITA", "NETH", "NL"],
                &["DAX", "CAC", "IBEX"],
                &[".DE", ".FR", ".ES", ".IT", ".NL"],
            ),
            "EUR",
        ),
        ((&["UK", "GB"], &["FTSE", "UKX"], &[".UK", ".GB", ".L"]), "GBP"),
        ((&["JP", "JPN"], &["NIK"], &[]), "JPY"),
        ((&["AUS"], &[], &[".AU"]), "AUD"),
        ((&[], &["CN", "CHINA", "HK"], &[]), "CNY"),
        ((&["SWI", "CH", "SUI"], &["SMI"], &[".CH"]), "CHF"),
        ((&["CA", "CAN"], &[], &[".CA"]), "CAD"),
    ];
    let name = symbol.to_uppercase();
    let name = name.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
    let code = |part: Option<&str>| KNOWN.iter().chain(&OTHERS).find(|c| part == Some(**c)).copied();
    if let (Some(a), Some(b)) = (code(name.get(..3)), code(name.get(3..6))) {
        let money = |c| if c == "CNH" { "CNY" } else { c };
        let found: Vec<_> = [money(a), money(b)].into_iter().filter(|c| KNOWN.contains(c)).collect();
        if !found.is_empty() {
            return found;
        }
    }
    let digit = |rest: &str| rest.starts_with(|c: char| c.is_ascii_digit());
    let fits = |(numbered, begins, ends): &Names| {
        numbered.iter().any(|p| name.strip_prefix(p).is_some_and(digit))
            || begins.iter().any(|p| name.starts_with(p))
            || ends.iter().any(|p| name.ends_with(p))
    };
    vec![BY_NAME.iter().find(|(names, _)| fits(names)).map_or("USD", |(_, currency)| currency)]
}

/// `None` if there is no usable answer.
async fn fetch(source: String) -> Option<Vec<Release>> {
    let task = lumenview_sources::aside(move || {
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(lumenview_sources::crypto_provider())
            .build();
        let config = Agent::config_builder().timeout_global(Some(LIMIT)).tls_config(tls).max_redirects(0);
        let agent = config.user_agent("LumenView").build().new_agent();
        let mut answer = agent.get(source).call().ok()?;
        // A redirect is not followed and has no calendar.
        (answer.status() == 200).then_some(())?;
        answer.body_mut().with_config().limit(MAX_ANSWER).read_to_vec().ok()
    });
    let raw: Vec<Raw> = serde_json::from_slice(&task.await??).ok()?;
    let all: Vec<Release> = raw.into_iter().filter_map(release).collect();
    (!all.is_empty()).then_some(all)
}

/// Leaves out what makes no sense, not the whole file.
fn release(raw: Raw) -> Option<Release> {
    let short = |s: &str| s.trim().chars().take(120).collect::<String>();
    let value = |s: &str| Some(short(s)).filter(|s| !s.is_empty());
    let currency = raw.country.trim().to_uppercase();
    if !(2..=4).contains(&currency.len()) || !currency.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let impact = match raw.impact.as_str() {
        "High" => Impact::High,
        "Medium" => Impact::Medium,
        "Low" => Impact::Low,
        "Holiday" => Impact::Holiday,
        _ => return None,
    };
    Some(Release {
        at: millis(&raw.date)?,
        title: value(&raw.title)?,
        currency,
        impact,
        forecast: value(&raw.forecast),
        previous: value(&raw.previous),
    })
}

/// Reads `2026-12-27T15:00:00-05:00`.
fn millis(text: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        text.get(range).filter(|s| s.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    let offset = match text.get(19..)? {
        "Z" => 0,
        zone if zone.len() == 6 => {
            let ahead = number(20..22)? * 60 + number(23..25)?;
            if zone.starts_with('-') { -ahead } else { ahead }
        }
        _ => return None,
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    // Days since 1970, with years that begin in March.
    let y = if month <= 2 { year - 1 } else { year };
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + of_year - 719_468;
    Some((((days * 24 + hour) * 60 + minute - offset) * 60 + second) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(millis("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(millis("2026-12-27T15:00:00-05:00"), Some(1_798_401_600_000));
        assert_eq!(millis("2024-02-29T12:00:00+02:00"), Some(1_709_200_800_000));
        for bad in ["", "2026-12-27", "2026-13-27T15:00:00Z", "2026-12-27T15:00:00", "2026-12-27T15:00:00-05:0x"] {
            assert_eq!(millis(bad), None, "{bad}");
        }
    }

    #[test]
    fn figures_that_matter_for_a_symbol() {
        let of = |s: &str| currencies(s).join("+");
        assert_eq!(
            ["EURUSD.a", "#GBPJPY", "USDCNH", "XAUUSD", "GER40", "UK100", "JP225", "US500", "SAP.DE", "AAPL", "EURSEK"]
                .map(of),
            ["EUR+USD", "GBP+JPY", "USD+CNY", "USD", "EUR", "GBP", "JPY", "USD", "EUR", "USD", "EUR"]
        );
    }

    #[test]
    fn important_figures_that_are_near() {
        let calendar = Calendar::open(None, None);
        assert_eq!(calendar.is_near("EURUSD", 30), None, "never read");
        let at = |minutes: i64, currency: &str, impact| Release {
            at: now() + minutes * 60_000,
            title: "x".into(),
            currency: currency.into(),
            impact,
            forecast: None,
            previous: None,
        };
        let releases = vec![at(-20, "EUR", Impact::High), at(20, "JPY", Impact::High), at(5, "GBP", Impact::Medium)];
        *calendar.saved() = Saved { on: true, read: now(), releases, ..Saved::default() };
        let near = |symbol, minutes| calendar.is_near(symbol, minutes).unwrap();
        assert!(near("EURUSD", 30) && near("USDJPY", 30) && !near("EURUSD", 10) && !near("GBPUSD", 30));
        calendar.choose(None);
        assert_eq!(calendar.is_near("EURUSD", 30), None);
    }

    #[test]
    fn weeks_that_are_over_stay() {
        let at = |at: i64, title: &str| Release {
            at,
            title: title.into(),
            currency: "USD".into(),
            impact: Impact::High,
            forecast: None,
            previous: None,
        };
        let now = now();
        let mut s = Saved::default();
        s.take(vec![at(now - 2 * KEPT, "old"), at(now - 9 * HOUR, "last"), at(now, "moved")]);
        s.take(vec![at(now + HOUR, "new"), at(now - HOUR, "first")]);
        s.take(vec![]);
        assert_eq!(s.releases.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["last", "first", "new"]);
    }
}
