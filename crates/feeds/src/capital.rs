//! Capital.com, for now only the sentiment of its customers.
//!
//! Every key there may also trade, one that only reads does not exist. So
//! there is a single place that sends anything, [`Client::send`], and it only
//! knows the [`Call`]s below. None of them touches an order, a position or a
//! setting, and the address is that of the demo server.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use lumenview_api::Timeframe;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::sync::Mutex;
use tokio::time::{Instant, sleep_until};
use ureq::{Agent, Body, http};
use zeroize::Zeroizing;

use crate::{
    Abilities, Bar, Book, Failure, Id, Instrument, Result, Rights, Secret, Sentiment, Source, Support, Volume, agent,
};

const DEMO: &str = "https://demo-api-capital.backend-capital.com";
const LIMIT: Duration = Duration::from_secs(20);
const MAX_ANSWER: u64 = 8 << 20;
/// The source allows ten a second.
const GAP: Duration = Duration::from_millis(150);
/// It ends a session after ten minutes without a request.
const IDLE: Duration = Duration::from_secs(9 * 60);
/// It allows twenty logins in five minutes.
const LOGINS: usize = 15;
const LOGINS_IN: Duration = Duration::from_secs(300);
/// Markets in one request.
pub const MOST_MARKETS: usize = 50;

/// What the terms allow is not clear, so neither. See `docs/data-feeds.md`.
pub const RIGHTS: Rights = Rights { keep: false, ai: false, credit: None };

/// What this program reads, not everything the source has.
pub const ABILITIES: Abilities = Abilities {
    quotes: Support::No,
    candles: Support::No,
    volume: Volume::No,
    book: Book::No,
    orders: Support::No,
    sides: Support::No,
    sentiment: Support::Yes,
};

/// Where requests go: to the demo server, or to this computer for tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address(String);

impl Address {
    pub fn demo() -> Self {
        Self(DEMO.into())
    }

    pub fn this_computer(port: u16) -> Self {
        Self(format!("http://127.0.0.1:{port}"))
    }
}

/// What the user entered.
#[derive(Debug, Clone)]
pub struct Credentials {
    pub login: Secret,
    pub key: Secret,
    /// That of the key, not of the account.
    pub password: Secret,
}

impl Credentials {
    /// Could be sent at all.
    fn is_complete(&self) -> bool {
        let fits = |s: &Secret| (1..=200).contains(&s.reveal().len());
        // It becomes a header.
        let plain = self.key.reveal().bytes().all(|b| b.is_ascii_graphic());
        fits(&self.login) && fits(&self.key) && fits(&self.password) && plain
    }
}

/// Everything this program can ask. Nothing is to be added here that changes
/// something at the source.
enum Call {
    Login,
    Logout,
    Markets { search: String },
    Market { id: String },
    Sentiment { markets: Vec<String> },
}

impl Call {
    fn line(&self) -> (http::Method, &'static str) {
        match self {
            Self::Login => (http::Method::POST, "/api/v1/session"),
            Self::Logout => (http::Method::DELETE, "/api/v1/session"),
            Self::Markets { .. } | Self::Market { .. } => (http::Method::GET, "/api/v1/markets"),
            Self::Sentiment { .. } => (http::Method::GET, "/api/v1/clientsentiment"),
        }
    }
}

#[derive(Clone)]
struct Session {
    client: Secret,
    account: Secret,
}

struct Answer {
    status: u16,
    session: Option<Session>,
    body: Vec<u8>,
}

#[derive(Default)]
struct Line {
    session: Option<Session>,
    used: Option<Instant>,
    logins: VecDeque<Instant>,
    /// The source refused the access. Trying again could lock the account.
    rejected: bool,
    closed: bool,
}

struct Inner {
    address: Address,
    credentials: Credentials,
    agent: Agent,
    /// Held during a request, so there is one at a time.
    line: Mutex<Line>,
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Client(Arc<Inner>);

/// The epic of a market. Anything else could lead to another path.
fn is_market(id: &str) -> bool {
    (1..=60).contains(&id.len())
        && !id.starts_with('.')
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    serde_json::from_slice(body).map_err(|_| Failure::Unexpected)
}

impl Client {
    pub fn new(address: Address, credentials: Credentials) -> Self {
        let agent = agent(LIMIT, address == Address::demo());
        Self(Arc::new(Inner { address, credentials, agent, line: Mutex::default() }))
    }

    /// The same one, not only an equal one.
    pub(crate) fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn credentials(&self) -> &Credentials {
        &self.0.credentials
    }

    /// The bid, to show the user that prices arrive at all.
    pub(crate) async fn price(&self, instrument: &str) -> Result<f64> {
        let found: Markets = self.ask(Call::Market { id: instrument.into() }).await?;
        let bid = found.markets.into_iter().find(|m| m.epic == instrument).and_then(|m| m.bid);
        bid.filter(|b| b.is_finite() && *b > 0.0).ok_or(Failure::Unexpected)
    }

    /// Logs in if necessary.
    pub async fn open(&self) -> Result<()> {
        let me = self.0.clone();
        finish(async move { me.session(&mut *me.line.lock().await).await.map(drop) }).await
    }

    /// Ends the session, for good.
    pub async fn close(&self) {
        let me = self.0.clone();
        let done = finish(async move {
            let mut line = me.line.lock().await;
            line.closed = true;
            // One that is over needs no request.
            let live = line.used.is_some_and(|u| u.elapsed() < IDLE);
            match line.session.take().filter(|_| live) {
                Some(session) => me.send(&mut line, Call::Logout, Some(session)).await.map(drop),
                None => Ok(()),
            }
        });
        // The source forgets it by itself after a while.
        let _ = done.await;
    }

    async fn ask<T: DeserializeOwned + Send + 'static>(&self, call: Call) -> Result<T> {
        let me = self.0.clone();
        finish(async move {
            let mut line = me.line.lock().await;
            let call = Arc::new(call);
            let session = me.session(&mut line).await?;
            let mut answer = me.send_shared(&mut line, call.clone(), Some(session)).await?;
            if answer.status == 401 {
                // The session is over. Once more with a new one.
                line.session = None;
                let session = me.session(&mut line).await?;
                answer = me.send_shared(&mut line, call, Some(session)).await?;
            }
            match answer.status {
                200 => read(&answer.body),
                404 => Err(Failure::UnknownInstrument),
                429 => Err(Failure::Limited),
                500..=599 => Err(Failure::Unreachable),
                _ => Err(Failure::Unexpected),
            }
        })
        .await
    }
}

/// Goes on if nobody waits any more. Otherwise a refused login could be
/// forgotten and tried again.
async fn finish<T: Send + 'static>(work: impl Future<Output = Result<T>> + Send + 'static) -> Result<T> {
    tokio::spawn(work).await.unwrap_or(Err(Failure::Unexpected))
}

impl Inner {
    async fn session(self: &Arc<Self>, line: &mut Line) -> Result<Session> {
        if line.closed || line.rejected || !self.credentials.is_complete() {
            return Err(Failure::Rejected);
        }
        let live = line.used.is_some_and(|u| u.elapsed() < IDLE);
        if let Some(session) = line.session.clone().filter(|_| live) {
            return Ok(session);
        }
        line.session = None;
        while line.logins.front().is_some_and(|l| l.elapsed() > LOGINS_IN) {
            line.logins.pop_front();
        }
        if line.logins.len() >= LOGINS {
            return Err(Failure::Limited);
        }
        // One a second.
        if let Some(last) = line.logins.back() {
            sleep_until(*last + Duration::from_millis(1100)).await;
        }
        line.logins.push_back(Instant::now());
        let answer = self.send(line, Call::Login, None).await?;
        match answer.status {
            200 => {
                line.session = answer.session;
                line.session.clone().ok_or(Failure::Unexpected)
            }
            429 => Err(Failure::Limited),
            // Which of these stands for a wrong password is not documented.
            400..=499 => {
                line.rejected = true;
                Err(Failure::Rejected)
            }
            500..=599 => Err(Failure::Unreachable),
            _ => Err(Failure::Unexpected),
        }
    }

    async fn send(self: &Arc<Self>, line: &mut Line, call: Call, session: Option<Session>) -> Result<Answer> {
        self.send_shared(line, Arc::new(call), session).await
    }

    async fn send_shared(
        self: &Arc<Self>,
        line: &mut Line,
        call: Arc<Call>,
        session: Option<Session>,
    ) -> Result<Answer> {
        if let Some(used) = line.used {
            sleep_until(used + GAP).await;
        }
        let me = self.clone();
        let done = crate::aside(move || me.perform(&call, session.as_ref())).await;
        line.used = Some(Instant::now());
        done.unwrap_or(Err(Failure::Unexpected))
    }

    /// The only place that sends something.
    fn perform(&self, call: &Call, session: Option<&Session>) -> Result<Answer> {
        let (method, path) = call.line();
        let mut request = http::Request::builder().method(method).uri(self.uri(path, call)?);
        if let Some(s) = session {
            request = request.header("CST", s.client.reveal()).header("X-SECURITY-TOKEN", s.account.reveal());
        }
        let c = &self.credentials;
        // Errors of the library can name the address, so only their kind goes on.
        let answer = match call {
            Call::Login => {
                let body = serde_json::json!({ "identifier": c.login.reveal(), "password": c.password.reveal() });
                let body = Zeroizing::new(body.to_string());
                let request = request
                    .header("X-CAP-API-KEY", c.key.reveal())
                    .header("Content-Type", "application/json")
                    .body(body.as_bytes())
                    .map_err(|_| Failure::Unexpected)?;
                self.agent.run(request)
            }
            _ => self.agent.run(request.body(()).map_err(|_| Failure::Unexpected)?),
        };
        Self::receive(answer.map_err(|_| Failure::Unreachable)?)
    }

    fn uri(&self, path: &str, call: &Call) -> Result<String> {
        let query = match call {
            Call::Login | Call::Logout => return Ok(format!("{}{path}", self.address.0)),
            Call::Markets { search } => format!("searchTerm={}", encoded(search)),
            Call::Market { id } if is_market(id) => format!("epics={id}"),
            Call::Market { .. } => return Err(Failure::UnknownInstrument),
            Call::Sentiment { markets } => {
                if markets.is_empty() || markets.len() > MOST_MARKETS || !markets.iter().all(|m| is_market(m)) {
                    return Err(Failure::UnknownInstrument);
                }
                format!("marketIds={}", markets.join(","))
            }
        };
        Ok(format!("{}{path}?{query}", self.address.0))
    }

    fn receive(mut answer: http::Response<Body>) -> Result<Answer> {
        let token = |name: &str| {
            let text = answer.headers().get(name)?.to_str().ok()?;
            Some(Secret::new(text.to_owned()))
        };
        let session = token("CST").zip(token("X-SECURITY-TOKEN")).map(|(client, account)| Session { client, account });
        let status = answer.status().as_u16();
        let body = if status == 200 {
            let limited = answer.body_mut().with_config().limit(MAX_ANSWER);
            limited.read_to_vec().map_err(|_| Failure::Unreachable)?
        } else {
            vec![]
        };
        Ok(Answer { status, session, body })
    }
}

/// For a query.
fn encoded(text: &str) -> String {
    let one = |b: u8| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") };
    text.bytes().map(one).collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Markets {
    markets: Vec<Market>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Market {
    epic: String,
    instrument_name: String,
    bid: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sentiments {
    client_sentiments: Vec<Share>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Share {
    market_id: String,
    // Null is not 0.
    long_position_percentage: Option<f64>,
    short_position_percentage: Option<f64>,
}

impl Share {
    fn sentiment(self) -> Option<Sentiment> {
        let (long, short) = self.long_position_percentage.zip(self.short_position_percentage)?;
        let whole =
            (0.0..=100.0).contains(&long) && (0.0..=100.0).contains(&short) && (long + short - 100.0).abs() < 1.0;
        whole.then_some(Sentiment { instrument: self.market_id, long, short })
    }
}

#[async_trait]
impl Source for Client {
    fn id(&self) -> Id {
        Id::Capital
    }

    fn rights(&self) -> Rights {
        RIGHTS
    }

    async fn clock(&self) -> Option<i32> {
        Some(0)
    }

    async fn search(&self, text: &str) -> Result<Vec<Instrument>> {
        let text = text.trim();
        // Without a text it would send all of them.
        if text.is_empty() || text.len() > 50 {
            return Ok(vec![]);
        }
        let found: Markets = self.ask(Call::Markets { search: text.into() }).await?;
        let usable = found.markets.into_iter().filter(|m| is_market(&m.epic));
        Ok(usable.map(|m| Instrument { id: m.epic, name: m.instrument_name, abilities: ABILITIES }).collect())
    }

    async fn bars(&self, _: &str, _: Timeframe, _: Option<i64>, _: u32) -> Result<Vec<Bar>> {
        Err(Failure::Unsupported)
    }

    async fn sentiment(&self, instruments: &[String]) -> Result<Vec<Sentiment>> {
        if !instruments.iter().all(|m| is_market(m)) {
            return Err(Failure::UnknownInstrument);
        }
        let mut all = vec![];
        let mut open: Vec<&[String]> = instruments.chunks(MOST_MARKETS).collect();
        while let Some(markets) = open.pop() {
            match self.ask::<Sentiments>(Call::Sentiment { markets: markets.to_vec() }).await {
                Ok(got) => all.extend(got.client_sentiments.into_iter().filter_map(Share::sentiment)),
                // Whether one unknown market spoils the whole request is not
                // documented, so the others get another try without it.
                Err(Failure::UnknownInstrument) if markets.len() > 1 => {
                    let (a, b) = markets.split_at(markets.len() / 2);
                    open.extend([a, b]);
                }
                Err(Failure::UnknownInstrument) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(all)
    }
}

/// Names that differ from those of most brokers.
const NAMES: [(&str, &[&str]); 13] = [
    ("GOLD", &["XAUUSD", "GOLD"]),
    ("SILVER", &["XAGUSD", "SILVER"]),
    ("US500", &["US500", "SPX500", "SP500"]),
    ("US100", &["US100", "NAS100", "USTEC", "NDX100"]),
    ("US30", &["US30", "DJ30", "WS30"]),
    ("DE40", &["DE40", "GER40", "DAX40"]),
    ("UK100", &["UK100", "FTSE100"]),
    ("J225", &["J225", "JPN225", "JP225"]),
    ("OIL_CRUDE", &["XTIUSD", "USOIL", "WTI", "SPOTCRUDE"]),
    ("OIL_BRENT", &["XBRUSD", "UKOIL", "BRENT", "SPOTBRENT"]),
    ("NATURALGAS", &["XNGUSD", "NATGAS"]),
    ("BTCUSD", &["BTCUSD"]),
    ("ETHUSD", &["ETHUSD"]),
];
const CURRENCIES: [&str; 20] = [
    "EUR", "USD", "GBP", "JPY", "CHF", "AUD", "NZD", "CAD", "SEK", "NOK", "DKK", "PLN", "HUF", "CZK", "TRY", "ZAR",
    "MXN", "SGD", "HKD", "CNH",
];

/// The market that belongs to a symbol of the broker. `None` if that is not
/// certain, because the wrong market would be worse than none.
pub fn market_of(symbol: &str) -> Option<String> {
    // Brokers append their own to the name, such as `EURUSD.a` or `EURUSDm`.
    let base = symbol.split(['.', '_', '-', '+', '#']).next()?;
    let short = base.trim_end_matches(|c: char| c.is_ascii_lowercase());
    [base, short].into_iter().find_map(|name| exactly(&name.to_uppercase()))
}

fn exactly(name: &str) -> Option<String> {
    if let Some((market, _)) = NAMES.iter().find(|(_, names)| names.contains(&name)) {
        return Some((*market).into());
    }
    if name.len() != 6 || !name.is_ascii() {
        return None;
    }
    let (a, b) = name.split_at(3);
    (a != b && CURRENCIES.contains(&a) && CURRENCIES.contains(&b)).then(|| name.into())
}
