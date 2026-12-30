//! Crypto from Binance: real trades with their side and a real order book.
//!
//! Only its hosts for public market data, without a key or an account. Its
//! terms allow this for free software only, see `docs/data-feeds.md`.

use std::collections::VecDeque;
use std::future::pending;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use lumenview_api::{Side, Timeframe};
use rustls::pki_types::ServerName;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;
use tokio::time::{Instant, sleep, timeout};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{WebSocketStream, client_async_with_config};
use ureq::Agent;

use crate::book::{Diff, Ladder, Missed, fixed};
use crate::{
    Abilities, Bar, Book, Event, Failure, Id, Instrument, Reason, Result, Rights, Sentiment, Source, Support, Volume,
    agent, now,
};

const REST: &str = "https://data-api.binance.vision";
const STREAM: &str = "data-stream.binance.vision";
const MAX_ANSWER: u64 = 48 << 20;
const MAX_MESSAGE: usize = 8 << 20;
const LIMIT: Duration = Duration::from_secs(15);
/// It pings every 20 seconds, so silence means a broken connection.
const SILENCE: Duration = Duration::from_secs(60);
/// Levels of each side that are read, and that are passed on.
const SNAPSHOT: &str = "1000";
const SHOWN: usize = 200;
/// Events that may wait. The book sends ten a second.
const WAITING: usize = 1024;
/// Changes that may wait for the snapshot.
const EARLY: usize = 600;
const ATTEMPTS: u32 = 5;
const MOST_BARS: u32 = 1000;
const MOST_FOUND: usize = 50;
/// New symbols are rare, and the list is large.
const LIST_LIFE: Duration = Duration::from_secs(12 * 3600);

pub const RIGHTS: Rights =
    Rights { keep: true, ai: true, credit: Some("Binance, CC BY-NC-SA 4.0, for non-commercial use only") };

const ABILITIES: Abilities = Abilities {
    quotes: Support::Yes,
    candles: Support::Yes,
    volume: Volume::Traded,
    book: Book::Levels(SHOWN as u16),
    orders: Support::No,
    sides: Support::Yes,
    sentiment: Support::No,
};

#[derive(Debug, Clone)]
enum Address {
    Public,
    /// A port of this computer, for tests.
    Here(u16),
}

type Listed = (Instant, Arc<Vec<Instrument>>);

struct Inner {
    address: Address,
    agent: Agent,
    /// The source wants a pause. Going on would ban this internet address.
    paused: Mutex<Option<Instant>>,
    list: tokio::sync::Mutex<Option<Listed>>,
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Binance(Arc<Inner>);

fn is_symbol(id: &str) -> bool {
    (1..=30).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn number(text: &str) -> Option<f64> {
    text.parse().ok().filter(|n: &f64| n.is_finite() && *n >= 0.0)
}

impl Default for Binance {
    fn default() -> Self {
        Self::at(Address::Public)
    }
}

impl Binance {
    /// For tests.
    pub fn this_computer(port: u16) -> Self {
        Self::at(Address::Here(port))
    }

    fn at(address: Address) -> Self {
        let agent = agent(LIMIT, matches!(address, Address::Public));
        Self(Arc::new(Inner { address, agent, paused: Mutex::default(), list: Default::default() }))
    }

    async fn get<T: DeserializeOwned + Send + 'static>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let base = match self.0.address {
            Address::Public => REST.to_owned(),
            Address::Here(port) => format!("http://127.0.0.1:{port}"),
        };
        // Everything in a query is a number, a word of this file, or was checked with `is_symbol`.
        let query: Vec<String> = query.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let uri = format!("{base}/api/v3/{path}?{}", query.join("&"));
        let me = self.0.clone();
        crate::aside(move || me.fetch(&uri)).await.unwrap_or(Err(Failure::Unexpected))
    }

    /// Trades and the order book, until the receiver is dropped. If nobody
    /// takes the events they are not kept, a [`Event::Gap`] tells of it.
    pub fn watch(&self, symbol: &str) -> Result<mpsc::Receiver<Event>> {
        if !is_symbol(symbol) {
            return Err(Failure::UnknownInstrument);
        }
        let (events, receiver) = mpsc::channel(WAITING);
        let (me, symbol) = (self.clone(), symbol.to_owned());
        // The threads of the app also carry orders, and a busy book needs a lot of time.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        let runtime = runtime.map_err(|_| Failure::Unexpected)?;
        let work = move || runtime.block_on(me.follow(&symbol, Outlet { events, lost: false }));
        std::thread::Builder::new().name("binance".into()).spawn(work).map_err(|_| Failure::Unexpected)?;
        Ok(receiver)
    }

    async fn follow(&self, symbol: &str, mut out: Outlet) {
        let mut wait = Duration::from_secs(1);
        let closed = out.events.clone();
        loop {
            let begun = Instant::now();
            tokio::select! {
                () = closed.closed() => return,
                _ = self.connect(symbol, &mut out) => {}
            }
            out.send(Event::Gap(Reason::Connection));
            if begun.elapsed() > Duration::from_secs(120) {
                wait = Duration::from_secs(1);
            }
            tokio::select! {
                () = closed.closed() => return,
                () = sleep(wait) => {}
            }
            wait = (wait * 2).min(Duration::from_secs(60));
        }
    }

    /// Returns when the connection is over.
    async fn connect(&self, symbol: &str, out: &mut Outlet) -> Result<()> {
        let gone = |_| Failure::Unreachable;
        let lower = symbol.to_lowercase();
        let path = format!("/stream?streams={lower}@aggTrade/{lower}@depth@100ms");
        let config = WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)).max_frame_size(Some(MAX_MESSAGE));
        match self.0.address {
            Address::Public => {
                let open = async {
                    let tcp = TcpStream::connect((STREAM, 443)).await.map_err(|_| Failure::Unreachable)?;
                    let name = ServerName::try_from(STREAM).map_err(|_| Failure::Unexpected)?;
                    let tls = connector()?.connect(name, tcp).await.map_err(|_| Failure::Unreachable)?;
                    let uri = format!("wss://{STREAM}{path}");
                    let done = client_async_with_config(uri, tls, Some(config)).await;
                    done.map(|(socket, _)| socket).map_err(|_| Failure::Unreachable)
                };
                let socket = timeout(LIMIT, open).await.map_err(gone)??;
                self.listen(symbol, socket, out).await
            }
            Address::Here(port) => {
                let tcp = TcpStream::connect(("127.0.0.1", port)).await.map_err(|_| Failure::Unreachable)?;
                let uri = format!("ws://127.0.0.1:{port}{path}");
                let done = client_async_with_config(uri, tcp, Some(config)).await;
                let (socket, _) = done.map_err(|_| Failure::Unreachable)?;
                self.listen(symbol, socket, out).await
            }
        }
    }

    async fn listen<S>(&self, symbol: &str, mut socket: WebSocketStream<S>, out: &mut Outlet) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let mut book: Option<Ladder> = None;
        let mut early: VecDeque<Diff> = VecDeque::new();
        let mut last_trade: Option<u64> = None;
        let mut attempts = 0;
        // Runs from the first change on, as the source describes it.
        let mut snapshot = None;
        loop {
            let ready = async {
                match snapshot.as_mut() {
                    Some(s) => s.await,
                    None => pending().await,
                }
            };
            tokio::select! {
                message = timeout(SILENCE, socket.next()) => {
                    let message = message.map_err(|_| Failure::Unreachable)?.ok_or(Failure::Unreachable)?;
                    let text = match message.map_err(|_| Failure::Unreachable)? {
                        Message::Text(text) => text,
                        Message::Close(_) => return Err(Failure::Unreachable),
                        _ => continue,
                    };
                    match parse(&text) {
                        Some(Told::Trade { id, event }) => {
                            if last_trade.is_some_and(|l| id > l + 1) {
                                out.send(Event::Gap(Reason::Missed));
                            }
                            // It could come twice.
                            if last_trade.is_none_or(|l| id > l) {
                                last_trade = Some(id);
                                out.send(event);
                            }
                        }
                        Some(Told::Diff(diff)) => match &mut book {
                            Some(ladder) => match ladder.apply(&diff) {
                                Ok(true) => out.book(diff.time, ladder),
                                Ok(false) => {}
                                Err(Missed) => {
                                    out.send(Event::Gap(Reason::Missed));
                                    book = None;
                                    early.clear();
                                    early.push_back(diff);
                                    snapshot = Some(Box::pin(self.snapshot(symbol, Duration::ZERO)));
                                }
                            },
                            None => {
                                early.push_back(diff);
                                if early.len() > EARLY {
                                    return Err(Failure::Unreachable);
                                }
                                if snapshot.is_none() {
                                    snapshot = Some(Box::pin(self.snapshot(symbol, Duration::ZERO)));
                                }
                            }
                        },
                        None => {}
                    }
                }
                got = ready => {
                    let mut ladder = got?;
                    let time = early.back().map_or(0, |d| d.time);
                    if early.iter().try_for_each(|d| ladder.apply(d).map(drop)).is_ok() {
                        early.clear();
                        snapshot = None;
                        attempts = 0;
                        out.book(time, &ladder);
                        book = Some(ladder);
                    } else {
                        // It is older than the first change. Soon there is a newer one.
                        attempts += 1;
                        if attempts > ATTEMPTS {
                            return Err(Failure::Unexpected);
                        }
                        snapshot = Some(Box::pin(self.snapshot(symbol, Duration::from_secs(1))));
                    }
                }
            }
        }
    }

    async fn snapshot(&self, symbol: &str, wait: Duration) -> Result<Ladder> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Raw {
            last_update_id: u64,
            bids: Vec<[String; 2]>,
            asks: Vec<[String; 2]>,
        }
        sleep(wait).await;
        let raw: Raw = self.get("depth", &[("symbol", symbol), ("limit", SNAPSHOT)]).await?;
        let sides = levels(&raw.bids).zip(levels(&raw.asks));
        let (bids, asks) = sides.ok_or(Failure::Unexpected)?;
        Ok(Ladder::new(raw.last_update_id, &bids, &asks))
    }

    async fn list(&self) -> Result<Arc<Vec<Instrument>>> {
        #[derive(Deserialize)]
        struct Raw {
            symbols: Vec<One>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct One {
            symbol: String,
            base_asset: String,
            quote_asset: String,
        }
        let mut list = self.0.list.lock().await;
        if let Some((_, all)) = list.as_ref().filter(|(at, _)| at.elapsed() < LIST_LIFE) {
            return Ok(all.clone());
        }
        let query = [("permissions", "SPOT"), ("symbolStatus", "TRADING"), ("showPermissionSets", "false")];
        let raw: Raw = self.get("exchangeInfo", &query).await?;
        let usable = raw.symbols.into_iter().filter(|s| is_symbol(&s.symbol));
        let instrument = |s: One| Instrument {
            name: format!("{} / {}", s.base_asset, s.quote_asset),
            id: s.symbol,
            abilities: ABILITIES,
        };
        let all = Arc::new(usable.map(instrument).collect::<Vec<_>>());
        *list = Some((Instant::now(), all.clone()));
        Ok(all)
    }
}

impl Inner {
    fn fetch<T: DeserializeOwned>(&self, uri: &str) -> Result<T> {
        let paused = || self.paused.lock().unwrap_or_else(PoisonError::into_inner);
        if paused().is_some_and(|until| until > Instant::now()) {
            return Err(Failure::Limited);
        }
        let mut answer = self.agent.get(uri).call().map_err(|_| Failure::Unreachable)?;
        match answer.status().as_u16() {
            200 => {
                let raw = answer.body_mut().with_config().limit(MAX_ANSWER).read_to_vec();
                serde_json::from_slice(&raw.map_err(|_| Failure::Unreachable)?).map_err(|_| Failure::Unexpected)
            }
            418 | 429 => {
                let told = answer.headers().get("Retry-After").and_then(|v| v.to_str().ok()?.parse().ok());
                let wait = Duration::from_secs(told.unwrap_or(120).clamp(1, 4 * 24 * 3600));
                *paused() = Some(Instant::now() + wait);
                Err(Failure::Limited)
            }
            400 | 404 => Err(Failure::UnknownInstrument),
            // By its firewall, or because of the country.
            403 | 451 => Err(Failure::Rejected),
            500..=599 => Err(Failure::Unreachable),
            _ => Err(Failure::Unexpected),
        }
    }
}

fn connector() -> Result<TlsConnector> {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = rustls::ClientConfig::builder_with_provider(crate::provider()).with_safe_default_protocol_versions();
    let config = config.map_err(|_| Failure::Unexpected)?.with_root_certificates(roots).with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

/// Never waits for whoever takes the events.
struct Outlet {
    events: mpsc::Sender<Event>,
    lost: bool,
}

impl Outlet {
    fn send(&mut self, event: Event) {
        if self.lost {
            match self.events.try_send(Event::Gap(Reason::TooSlow)) {
                Ok(()) => self.lost = false,
                Err(_) => return,
            }
        }
        if let Err(TrySendError::Full(_)) = self.events.try_send(event) {
            self.lost = true;
        }
    }

    fn book(&mut self, time: i64, ladder: &Ladder) {
        let (bids, asks) = ladder.best(SHOWN);
        self.send(Event::Book { time, at: now(), bids, asks });
    }
}

enum Told {
    Trade { id: u64, event: Event },
    Diff(Diff),
}

fn levels(raw: &[[String; 2]]) -> Option<Vec<(u64, f64)>> {
    raw.iter().map(|[price, size]| Some((fixed(price)?, number(size)?))).collect()
}

/// What is none of both, or makes no sense, is left out. A change that is
/// missing because of it shows in the numbers of the next one.
fn parse(text: &str) -> Option<Told> {
    #[derive(Deserialize)]
    struct Outer {
        data: Raw,
    }
    #[derive(Deserialize)]
    #[serde(tag = "e")]
    enum Raw {
        #[serde(rename = "aggTrade")]
        Trade {
            a: u64,
            p: String,
            q: String,
            #[serde(rename = "T")]
            time: i64,
            /// The buyer was waiting in the book, so the seller caused it.
            m: bool,
        },
        #[serde(rename = "depthUpdate")]
        Depth {
            #[serde(rename = "E")]
            time: i64,
            #[serde(rename = "U")]
            first: u64,
            u: u64,
            b: Vec<[String; 2]>,
            a: Vec<[String; 2]>,
        },
    }
    Some(match serde_json::from_str::<Outer>(text).ok()?.data {
        Raw::Trade { a, p, q, time, m } => {
            let aggressor = if m { Side::Sell } else { Side::Buy };
            let event = Event::Trade { time, at: now(), price: number(&p)?, size: number(&q)?, aggressor };
            Told::Trade { id: a, event }
        }
        Raw::Depth { time, first, u, b, a } => {
            Told::Diff(Diff { time, first, last: u, bids: levels(&b)?, asks: levels(&a)? })
        }
    })
}

fn interval(tf: Timeframe) -> &'static str {
    match tf {
        Timeframe::M1 => "1m",
        Timeframe::M5 => "5m",
        Timeframe::M15 => "15m",
        Timeframe::M30 => "30m",
        Timeframe::H1 => "1h",
        Timeframe::H4 => "4h",
        Timeframe::D1 => "1d",
        Timeframe::W1 => "1w",
        Timeframe::MN1 => "1M",
    }
}

fn bar(raw: &[serde_json::Value], now: i64) -> Option<Bar> {
    let price = |i: usize| number(raw.get(i)?.as_str()?);
    Some(Bar {
        time: raw.first()?.as_i64()?,
        open: price(1)?,
        high: price(2)?,
        low: price(3)?,
        close: price(4)?,
        volume: price(5),
        closed: raw.get(6)?.as_i64()? < now,
    })
}

#[async_trait]
impl Source for Binance {
    fn id(&self) -> Id {
        Id::Binance
    }

    fn rights(&self) -> Rights {
        RIGHTS
    }

    async fn clock(&self) -> Option<i32> {
        Some(0)
    }

    async fn search(&self, text: &str) -> Result<Vec<Instrument>> {
        let text: String = text.to_uppercase().chars().filter(char::is_ascii_alphanumeric).collect();
        if text.is_empty() {
            return Ok(vec![]);
        }
        let all = self.list().await?;
        let mut found: Vec<_> = all.iter().filter(|i| i.id.contains(&text)).cloned().collect();
        found.sort_by_key(|i| (!i.id.starts_with(&text), i.id.len()));
        found.truncate(MOST_FOUND);
        Ok(found)
    }

    async fn bars(&self, instrument: &str, tf: Timeframe, to: Option<i64>, count: u32) -> Result<Vec<Bar>> {
        if !is_symbol(instrument) {
            return Err(Failure::UnknownInstrument);
        }
        let count = count.clamp(1, MOST_BARS).to_string();
        let mut query = vec![("symbol", instrument), ("interval", interval(tf)), ("limit", count.as_str())];
        // It includes the end.
        let end = to.map(|t| t.saturating_sub(1).max(0).to_string());
        if let Some(end) = &end {
            query.push(("endTime", end));
        }
        let raw: Vec<Vec<serde_json::Value>> = self.get("klines", &query).await?;
        let now = now();
        raw.iter().map(|r| bar(r, now)).collect::<Option<_>>().ok_or(Failure::Unexpected)
    }

    async fn sentiment(&self, _: &[String]) -> Result<Vec<Sentiment>> {
        Err(Failure::Unsupported)
    }
}
