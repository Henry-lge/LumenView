//! Finding the addresses of a server by its name.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use md5::{Digest, Md5};
use rand::RngExt;
use serde::Deserialize;
use tokio::time::Instant;

use crate::calendar::unix_ms;
use crate::certificate::{Roots, hex};
use crate::error::{Error, Result};
use crate::wire::Key;

const LIMIT: Duration = Duration::from_secs(10);
const REMEMBERED: Duration = Duration::from_secs(60 * 60);
const LARGEST_ANSWER: usize = 16 * 1024 * 1024;

/// What the directory wants to see from its callers.
///
/// The default holds the usual values. Neither shows up in a message or in
/// debug output.
#[derive(Clone)]
pub struct DirectoryIdentity {
    /// Key for the signature of a request.
    pub key: Key,
    /// Value of the `User-Agent` header.
    pub user_agent: String,
}

impl std::fmt::Debug for DirectoryIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DirectoryIdentity(…)")
    }
}

/// A company with its servers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Company {
    /// Name.
    pub name: String,
    /// Its servers.
    pub servers: Vec<ListedServer>,
}

/// A server in the directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedServer {
    /// Name, as it is used for the login.
    pub name: String,
    /// Addresses as `host:port`. There can be none.
    pub addresses: Vec<String>,
    /// Whether it is for demo accounts, if the directory says so.
    pub demo: Option<bool>,
}

/// The server directory. Copies share what was found.
#[derive(Clone)]
pub struct Directory {
    inner: Arc<Inner>,
}

struct Inner {
    identity: DirectoryIdentity,
    endpoint: String,
    client: reqwest::Client,
    found: Mutex<HashMap<String, (Instant, Vec<Company>)>>,
}

impl Directory {
    /// Address of the public directory.
    pub const ENDPOINT: &str = "https://updates.metaquotes.net/public/mt5/network";

    /// Uses the public directory with the usual identity.
    pub fn new() -> Result<Self> {
        Self::with_endpoint(DirectoryIdentity::default(), Self::ENDPOINT, &Roots::Public)
    }

    /// Uses another identity or endpoint. [`Directory::ENDPOINT`] is the usual one.
    pub fn with_endpoint(
        identity: DirectoryIdentity,
        endpoint: &str,
        roots: &Roots,
    ) -> Result<Self> {
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured(roots.strict_config()?)
            .https_only(true)
            .timeout(LIMIT)
            .build()
            .map_err(unavailable)?;
        let inner = Inner {
            identity,
            endpoint: endpoint.to_string(),
            client,
            found: Mutex::default(),
        };
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    /// All companies and servers that match. An empty list means there are none.
    pub async fn search(&self, query: &str) -> Result<Vec<Company>> {
        Ok(self.lookup(query).await?.0)
    }

    /// The server with exactly this name, ignoring case.
    pub async fn find(&self, name: &str) -> Result<ListedServer> {
        Ok(self.find_remembered(name).await?.0)
    }

    /// Also tells whether the answer was only remembered.
    pub(crate) async fn find_remembered(&self, name: &str) -> Result<(ListedServer, bool)> {
        let wanted = name.trim().to_lowercase();
        let (companies, remembered) = self.lookup(name).await?;
        companies
            .into_iter()
            .flat_map(|company| company.servers)
            .find(|server| server.name.to_lowercase() == wanted)
            .map(|server| (server, remembered))
            .ok_or(Error::ServerNotListed)
    }

    /// Asks again next time.
    pub(crate) fn forget(&self, name: &str) {
        self.inner
            .found
            .lock()
            .unwrap()
            .remove(&cache_key(&clean(name)));
    }

    async fn lookup(&self, query: &str) -> Result<(Vec<Company>, bool)> {
        let query = clean(query);
        if query.is_empty() {
            return Err(Error::InvalidInput(
                "the name of the server is empty".into(),
            ));
        }
        let key = cache_key(&query);
        if let Some((since, companies)) = self.inner.found.lock().unwrap().get(&key)
            && since.elapsed() < REMEMBERED
        {
            return Ok((companies.clone(), true));
        }
        let companies = self.inner.ask(&query).await?;
        if !companies.is_empty() {
            let mut found = self.inner.found.lock().unwrap();
            found.retain(|_, (since, _)| since.elapsed() < REMEMBERED);
            found.insert(key, (Instant::now(), companies.clone()));
        }
        Ok((companies, false))
    }
}

/// Removes what has a meaning in the request.
fn clean(query: &str) -> String {
    let query: String = query
        .chars()
        .filter(|c| !matches!(c, '&' | '=' | '%' | '+') && !c.is_control())
        .collect();
    query.trim().to_string()
}

fn cache_key(query: &str) -> String {
    query.to_lowercase()
}

fn base_string(query: &str) -> String {
    format!("company={query}&code=mt5")
}

/// `hex(MD5(MD5(base) ‖ key))`.
fn signature(base: &str, key: &Key) -> String {
    let outer = Md5::new()
        .chain_update(Md5::digest(base))
        .chain_update(key.bytes());
    hex(&outer.finalize())
}

/// A cookie of the known form, made of chance and the time.
fn cookie(now_ms: i64) -> String {
    /// 2015-01-01 in Unix seconds.
    const START: i64 = 1_420_070_400;
    let seconds = now_ms / 1000;
    let number =
        1 << 62 | 1 << 57 | (now_ms & 0x1ff_ffff) << 32 | (seconds - START).max(0) & 0xffff_ffff;
    let seed: u64 = rand::rng().random();
    let age = seconds - 86_400;
    format!("_fz_uniq={number};uniq={number};age={age};tid={seed:016X}")
}

fn unavailable(error: reqwest::Error) -> Error {
    let reason = if error.is_timeout() {
        "it did not answer in time".to_string()
    } else {
        error.without_url().to_string()
    };
    Error::DirectoryUnavailable(reason)
}

impl Inner {
    async fn ask(&self, query: &str) -> Result<Vec<Company>> {
        let identity = &self.identity;
        // Not checked by the library with a text that would repeat the value.
        let user_agent = reqwest::header::HeaderValue::from_str(&identity.user_agent)
            .map_err(|_| Error::InvalidInput("the directory identifier is unusable".into()))?;
        let base = base_string(query);
        let signature = signature(&base, &identity.key);
        let mut response = self
            .client
            .post(&self.endpoint)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("User-Agent", user_agent)
            .header("Accept", "*/*")
            .header("Accept-Language", "en")
            .header("Cookie", cookie(unix_ms()))
            .body(format!("{base}&signature={signature}&ver=2"))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(unavailable)?;
        let mut body = Vec::new();
        while let Some(part) = response.chunk().await.map_err(unavailable)? {
            body.extend_from_slice(&part);
            if body.len() > LARGEST_ANSWER {
                return Err(Error::DirectoryUnavailable(
                    "its answer is too large".into(),
                ));
            }
        }
        read_answer(&body)
    }
}

#[derive(Deserialize)]
struct Answer {
    result: Vec<AnswerCompany>,
}

#[derive(Deserialize)]
struct AnswerCompany {
    #[serde(default)]
    company: String,
    #[serde(default)]
    results: Vec<AnswerServer>,
}

#[derive(Deserialize)]
struct AnswerServer {
    #[serde(default)]
    name: String,
    #[serde(default)]
    access: Vec<String>,
    #[serde(default)]
    is_demo: serde_json::Value,
}

/// Reads the answer. Other text may stand before the first brace.
fn read_answer(body: &[u8]) -> Result<Vec<Company>> {
    let bad = || Error::DirectoryUnavailable("its answer is not readable".into());
    let start = body.iter().position(|byte| *byte == b'{').ok_or_else(bad)?;
    let answer: Answer = serde_json::Deserializer::from_slice(&body[start..])
        .into_iter()
        .next()
        .ok_or_else(bad)?
        .map_err(|_| bad())?;
    let demo = |value: &serde_json::Value| {
        value
            .as_bool()
            .or_else(|| value.as_i64().map(|number| number != 0))
    };
    Ok(answer
        .result
        .into_iter()
        .map(|company| Company {
            name: company.company,
            servers: company
                .results
                .into_iter()
                .filter(|server| !server.name.is_empty())
                .map(|server| ListedServer {
                    demo: demo(&server.is_demo),
                    name: server.name,
                    addresses: server.access,
                })
                .collect(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_with_the_given_key() {
        // Made with another tool and an invented key of the bytes 00 to 1f.
        let key = Key::new(std::array::from_fn(|at| at as u8));
        assert_eq!(
            base_string("Example Broker"),
            "company=Example Broker&code=mt5"
        );
        assert_eq!(
            signature(&base_string("Example Broker"), &key),
            "c502c846b3d2d94a15f49ab88e4a318d"
        );
    }

    #[test]
    fn signs_with_the_usual_key() {
        let key = DirectoryIdentity::default().key;
        let base = base_string("Example Broker");
        assert_eq!(signature(&base, &key), "00000000000000000000000000000000");
    }

    #[test]
    fn cleans_the_query() {
        assert_eq!(clean(" A&b=c%d+e\n\0 "), "Abcde");
    }

    #[test]
    fn cookie_has_the_known_form() {
        let cookie = cookie(1_700_000_312_548);
        let parts: Vec<&str> = cookie.split(';').collect();
        let number = parts[0].strip_prefix("_fz_uniq=").unwrap();
        assert_eq!(parts[1], format!("uniq={number}"));
        let number: i64 = number.parse().unwrap();
        assert_eq!(number >> 57, 0b10_0001);
        assert_eq!(number & 0xffff_ffff, 1_700_000_312 - 1_420_070_400);
        assert_eq!(parts[2], "age=1699913912");
        let tid = parts[3].strip_prefix("tid=").unwrap();
        assert_eq!(tid.len(), 16);
        assert!(
            tid.bytes()
                .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
        );
    }

    #[test]
    fn reads_answers() {
        let body = br#"noise {"result":[{"company":"C","extra":1,"results":[
            {"name":"C-Demo","access":["192.0.2.1:443"],"is_demo":1},
            {"name":"C-Live","access":[],"is_demo":false},{"name":"C-X"}]}]} tail"#;
        let servers = &read_answer(body).unwrap()[0].servers;
        assert_eq!(servers[0].addresses, ["192.0.2.1:443"]);
        assert_eq!(
            servers.iter().map(|s| s.demo).collect::<Vec<_>>(),
            [Some(true), Some(false), None]
        );
        assert_eq!(read_answer(br#"{"result":[]}"#).unwrap(), []);
        assert!(read_answer(b"<html>").is_err());
        assert!(read_answer(b"{}").is_err());
    }

    #[test]
    fn identity_is_not_printed() {
        let identity = DirectoryIdentity {
            key: Key::new([1; 32]),
            user_agent: "secret".into(),
        };
        assert_eq!(format!("{identity:?}"), "DirectoryIdentity(…)");
    }
}
