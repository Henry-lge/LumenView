//! A simulated MT5 access server for development and tests. Prices, account
//! and orders are invented.

mod book;
mod depth;
mod prices;
mod protocol;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use lv_mt5::model::Timeframe;
use lv_mt5::wire::{
    AccountRecord, BarQuestion, ClientFrame, DealRecord, HistoryQuestion, LoginForm, PositionRecord, QuoteRecord,
    ServerFrame, SymbolRecord, Symbols, TermsRecord, TradeRequest, command, key_answer, read_subscription,
    read_terms_question, write_quotes, write_terms,
};
use lv_mt5::{Access, Address, Key, Place, Zeroizing};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

pub use lv_mt5::wire;

pub use book::{Changes, Garbled, LiveList, Open, PendingNews, Trading};
pub use depth::{DepthKind, DepthList, DepthMode, Level, depth_message, depth_record};
pub use protocol::{ListLayout, action, kind, units};

const SESSION_KEY: Key = Key::new([0x42; 32]);

/// The key that clients use for the first message unless they are told another.
fn first_key() -> Key {
    let nowhere = Place::Fixed(Address::parse("localhost").expect("this is an address"));
    Access::new("", 0, Zeroizing::default(), nowhere, Arc::new(|_| false)).connection_key.clone()
}

#[derive(Debug, Clone)]
pub struct Symbol {
    pub name: String,
    pub description: String,
    pub path: String,
    pub digits: u32,
    pub price: f64,
    pub spread: f64,
}

impl Symbol {
    fn is_forex(&self) -> bool {
        self.path.starts_with("Forex")
    }

    /// Names like EURUSD tell their currencies, all others are in dollars.
    fn currency(&self) -> &str {
        if self.is_forex() { &self.name[3..] } else { "USD" }
    }

    /// How many units one lot is.
    fn contract(&self) -> f64 {
        if self.is_forex() {
            100_000.0
        } else if self.name == "XAUUSD" {
            100.0
        } else {
            1.0
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub login: u64,
    pub password: String,
    pub symbols: Vec<Symbol>,
    /// How many seconds the server's clock is ahead of UTC.
    pub clock_offset: i64,
    /// The first second with candles, on the server's clock.
    pub history_start: i64,
    pub tick_every: Duration,
    /// No price moves for so long after a login. Real servers tell only what
    /// is new, so until then a client knows no price.
    pub quiet: Duration,
    /// Tells prices as measured at a real server: none after subscribing, then
    /// only sides that changed, with pauses of up to 36 ticks.
    pub sparse: bool,
    /// How long an answer takes, more or less. Trades have several.
    pub latency: Duration,
    /// Moves every price with every tick, for measuring under load.
    pub busy: bool,
    /// 0 picks a free one.
    pub port: u16,
    pub trading: Trading,
    /// 0 real, 1 demo, 2 contest.
    pub account_kind: u8,
    /// 4 trading disabled, 8 investor, 512 read only.
    pub account_flags: u32,
    /// 0 netting, 1 exchange, 2 hedging.
    pub margin_mode: u32,
    /// The past of the account.
    pub deals: Vec<DealRecord>,
    pub depth: DepthMode,
    /// How often whole order books are told again.
    pub depth_check: Duration,
    pub depth_list: DepthList,
}

impl Config {
    /// Many symbols and a clock two hours ahead of UTC.
    pub fn demo(login: u64, password: &str) -> Self {
        let symbol = |name: &str, description: &str, path: &str, digits, price, spread| Symbol {
            name: name.into(),
            description: description.into(),
            path: format!("{path}{name}"),
            digits,
            price,
            spread,
        };
        let mut symbols = vec![
            symbol("EURUSD", "Euro vs US Dollar", "Forex\\Majors\\", 5, 1.0672, 0.00006),
            symbol("GBPUSD", "Great Britain Pound vs US Dollar", "Forex\\Majors\\", 5, 1.2541, 0.00009),
            symbol("USDJPY", "US Dollar vs Japanese Yen", "Forex\\Majors\\", 3, 151.42, 0.009),
            symbol("AUDUSD", "Australian Dollar vs US Dollar", "Forex\\Majors\\", 5, 0.6552, 0.00008),
            symbol("EURGBP", "Euro vs Great Britain Pound", "Forex\\Minors\\", 5, 0.8510, 0.00009),
            symbol("XAUUSD", "Gold vs US Dollar", "Metals\\", 2, 2650.5, 0.18),
            symbol("US500", "US 500 Index", "Indices\\", 1, 6010.0, 0.5),
            symbol("GER40", "Germany 40 Index", "Indices\\", 1, 19850.0, 1.1),
            symbol("BTCUSD", "Bitcoin vs US Dollar", "Crypto\\", 2, 96500.0, 18.0),
            symbol("#AAPL.US", "Apple Inc", "Shares\\US\\", 2, 232.1, 0.04),
        ];
        symbols.extend(
            (1..=400).map(|i| {
                symbol(&format!("TEST{i:03}"), &format!("Testwert {i}"), "Test\\", 2, 20.0 + f64::from(i), 0.03)
            }),
        );
        Self {
            login,
            password: password.into(),
            symbols,
            clock_offset: 2 * 3600,
            history_start: unix_now() - 12 * 365 * 86_400,
            tick_every: Duration::from_millis(500),
            quiet: Duration::ZERO,
            sparse: false,
            latency: Duration::ZERO,
            busy: false,
            port: 0,
            trading: Trading::default(),
            account_kind: 1,
            account_flags: 0x1e3,
            margin_mode: 2,
            deals: vec![],
            depth: DepthMode::Normal,
            depth_check: Duration::from_secs(31),
            depth_list: DepthList::default(),
        }
    }

    /// As close to a broker's demo server as it was measured on 2026-12-29:
    /// prices, spreads, volumes, market execution and no smallest distance of
    /// stops. Assumed: latency and slippage.
    pub fn like_broker(login: u64, password: &str) -> Self {
        let mut config = Self::demo(login, password);
        for (name, spread) in [("EURUSD", 0.000_01), ("GBPUSD", 0.000_03), ("XAUUSD", 0.14), ("BTCUSD", 14.0)] {
            if let Some(s) = config.symbols.iter_mut().find(|s| s.name == name) {
                s.spread = spread;
            }
        }
        Self {
            sparse: true,
            tick_every: Duration::from_millis(250),
            latency: Duration::from_millis(60),
            trading: Trading { slippage: 0.000_02, ..Trading::default() },
            ..config
        }
    }
}

fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// How the server treats logins, whatever the password is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoginMode {
    #[default]
    Normal,
    Refuse,
    HangUp,
}

struct Shared {
    config: Config,
    login: Mutex<LoginMode>,
    /// Seconds ahead of UTC.
    clock: AtomicI64,
    tls: Mutex<Arc<ServerConfig>>,
    /// Cancelled to drop all connections, then replaced.
    drop: Mutex<CancellationToken>,
    refuse: Mutex<bool>,
    logins: AtomicUsize,
    connections: AtomicUsize,
    book: Mutex<book::Book>,
    /// What the server tells everybody on the account, and the number of the
    /// connection that already knows.
    news: broadcast::Sender<(usize, Vec<Answer>)>,
    /// Comes from another program while the next client loads the symbols.
    meanwhile: Mutex<Option<TradeRequest>>,
    /// Bid and ask of symbols whose price does not move by itself.
    fixed: Mutex<HashMap<String, (f64, f64)>>,
    account_kind: Mutex<u8>,
    depth: Mutex<DepthMode>,
    /// The lists of symbols whose order books were asked for, in order.
    depth_asked: Mutex<Vec<Vec<u32>>>,
}

/// A running simulator on 127.0.0.1. Dropping it stops it.
pub struct Server {
    shared: Arc<Shared>,
    addr: SocketAddr,
    stop: CancellationToken,
}

impl Server {
    pub async fn start(config: Config) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", config.port)).await?;
        let addr = listener.local_addr()?;
        let terms = config.symbols.iter().map(|s| (s.name.clone(), (s.contract(), s.currency().to_owned())));
        let book = Mutex::new(book::Book::new(config.trading.clone(), config.deals.clone(), terms.collect()));
        let account_kind = config.account_kind.into();
        let depth = config.depth.into();
        let shared = Arc::new(Shared {
            login: Mutex::default(),
            depth,
            depth_asked: Mutex::default(),
            clock: config.clock_offset.into(),
            config,
            tls: Mutex::new(self_signed()),
            drop: Mutex::default(),
            refuse: Mutex::default(),
            logins: AtomicUsize::new(0),
            connections: AtomicUsize::new(0),
            book,
            news: broadcast::channel(256).0,
            meanwhile: Mutex::default(),
            fixed: Mutex::default(),
            account_kind,
        });
        let stop = CancellationToken::new();
        tokio::spawn(stop.clone().run_until_cancelled_owned(trade_alone(shared.clone())));
        tokio::spawn(stop.clone().run_until_cancelled_owned(accept(shared.clone(), listener)));
        Ok(Self { shared, addr, stop })
    }

    pub fn addr(&self) -> String {
        self.addr.to_string()
    }

    /// Closes all connections.
    pub fn drop_connections(&self) {
        std::mem::take(&mut *self.shared.drop.lock().unwrap()).cancel();
    }

    /// Makes the server unreachable, or reachable again.
    pub fn refuse(&self, on: bool) {
        *self.shared.refuse.lock().unwrap() = on;
    }

    /// How logins are treated from now on.
    pub fn set_login(&self, mode: LoginMode) {
        *self.shared.login.lock().unwrap() = mode;
    }

    /// How many login commands arrived.
    pub fn logins(&self) -> usize {
        self.shared.logins.load(Relaxed)
    }

    /// The trade commands that arrived, in order.
    pub fn trades(&self) -> Vec<Vec<u8>> {
        self.shared.book.lock().unwrap().received.clone()
    }

    /// The positions and pending orders as they really are.
    pub fn open(&self) -> (Vec<Open>, Vec<Open>) {
        self.shared.book.lock().unwrap().open()
    }

    /// Changes how orders are treated from now on.
    pub fn set_trading(&self, rules: Trading) {
        self.shared.book.lock().unwrap().rules = rules;
    }

    /// Which amount is not a number from now on.
    pub fn garble(&self, what: Option<Garbled>) {
        self.shared.book.lock().unwrap().garbled = what;
    }

    /// Changes the server's clock, as for summer time.
    pub fn set_clock(&self, offset: i64) {
        self.shared.clock.store(offset, Relaxed);
    }

    /// What the server says about the account from the next login on: 0 is real, 1 a demo.
    pub fn set_account_kind(&self, kind: u8) {
        *self.shared.account_kind.lock().unwrap() = kind;
    }

    /// How requests for order books are treated from now on.
    pub fn set_depth(&self, mode: DepthMode) {
        *self.shared.depth.lock().unwrap() = mode;
    }

    /// Every request for order books so far, as numbers of symbols.
    pub fn depth_asked(&self) -> Vec<Vec<u32>> {
        self.shared.depth_asked.lock().unwrap().clone()
    }

    /// The number of a symbol in all messages.
    pub fn symbol_id(&self, name: &str) -> u32 {
        self.shared.config.symbols.iter().position(|s| s.name == name).expect("the symbol exists") as u32 + 1
    }

    /// Sends this about order books to everybody, see [`depth_message`].
    pub fn say_depth(&self, body: Vec<u8>) {
        let _ = self.shared.news.send((0, vec![(command::DEPTH, 0, body)]));
    }

    /// Sends a message to everybody that nobody can decrypt.
    pub fn say_noise(&self) {
        let _ = self.shared.news.send((0, vec![(book::NOISE, 0, vec![0; 40])]));
    }

    /// Holds a symbol at this bid and ask until the next call.
    pub fn set_price(&self, symbol: &str, bid: f64, ask: f64) {
        self.shared.fixed.lock().unwrap().insert(symbol.into(), (bid, ask));
    }

    /// Opens a position as another program on the same account would.
    pub fn foreign_position(&self, symbol: &str, sell: bool, lots: f64) -> u64 {
        let now = self.shared.now();
        let (bid, ask) = self.shared.price(symbol).expect("the symbol exists");
        let price = if sell { bid } else { ask };
        let mut book = self.shared.book.lock().unwrap();
        let ticket = book.add_foreign(symbol, sell, lots, price, now as u32);
        let news = book.news();
        let _ = self.shared.news.send((0, news));
        ticket
    }

    /// An order of another program on the account, without checks of its own.
    pub fn foreign_order(&self, op: &TradeRequest) {
        self.shared.foreign_order(op);
    }

    /// The same, but between the login of the next client and its first look
    /// at the positions.
    pub fn foreign_order_meanwhile(&self, op: TradeRequest) {
        *self.shared.meanwhile.lock().unwrap() = Some(op);
    }

    /// Replaces the self-signed certificate by another one.
    pub fn new_certificate(&self) {
        *self.shared.tls.lock().unwrap() = self_signed();
    }

    pub fn set_certificate(&self, chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) {
        *self.shared.tls.lock().unwrap() = tls_config(chain, key);
    }

    /// What somebody does on a phone with the newest position or order.
    fn phone(&self, what: &str) {
        let (positions, orders) = self.open();
        if what == "o" {
            let Some(o) = orders.last() else { return };
            return self.foreign_order(&TradeRequest {
                action: action::CANCEL,
                symbol: o.symbol.as_str().into(),
                order: o.ticket,
                ..TradeRequest::default()
            });
        }
        let Some(p) = positions.last() else { return };
        let Some((bid, ask)) = self.shared.price(&p.symbol) else { return };
        let (at, way) = if p.kind == kind::BUY { (bid, 1.0) } else { (ask, -1.0) };
        if what == "s" {
            let sl = ((at - way * at * 0.002) * 1e5).round() / 1e5;
            return self.foreign_order(&stops(&p.symbol, p.ticket, sl, 0.0));
        }
        self.foreign_order(&TradeRequest {
            action: action::MARKET,
            symbol: p.symbol.as_str().into(),
            volume: units(if what == "t" { 0.01 } else { p.lots }),
            kind: 1 - p.kind,
            filling: protocol::FILL_PARTLY,
            price: at,
            position: p.ticket,
            ..TradeRequest::default()
        });
    }

    /// Runs a command typed by a person.
    pub fn control(&self, line: &str) {
        let words: Vec<&str> = line.split_whitespace().collect();
        if let ["price", symbol, pips] = words[..] {
            if let (Some((bid, ask)), Ok(pips)) = (self.shared.price(symbol), pips.parse::<f64>()) {
                let round = |v: f64| (v * 1e5).round() / 1e5;
                self.set_price(symbol, round(bid + pips * 1e-4), round(ask + pips * 1e-4));
            }
            return;
        }
        if let ["account", what] = words[..] {
            return self.set_account_kind(match what {
                "real" => 0,
                "demo" => 1,
                _ => 9,
            });
        }
        if let ["depth", what] = words[..] {
            return self.set_depth(match what {
                "off" => DepthMode::Silent,
                "cut" => DepthMode::HangUp,
                _ => DepthMode::Normal,
            });
        }
        if let ["phone", what] = words[..] {
            return self.phone(what);
        }
        if let ["code", code] = words[..] {
            return self.set_trading(Trading { refuse: code.parse().ok(), ..Trading::default() });
        }
        match line.trim() {
            "d" => self.drop_connections(),
            "a" => {
                self.refuse(true);
                self.drop_connections();
            }
            "e" => self.refuse(false),
            "z" => self.new_certificate(),
            "n" => self.set_trading(Trading::default()),
            "t" => self.set_trading(Trading { fill_only: Some(0.01), ..Trading::default() }),
            "r" => self.set_trading(Trading { refuse: Some(10_006), ..Trading::default() }),
            "v" => self.set_trading(Trading { drop_on_trade: true, ..Trading::default() }),
            "l" => self.set_trading(Trading { lose_orders: true, ..Trading::default() }),
            "u" => self.set_trading(Trading { stops_shown_as: Some(f64::NAN), ..Trading::default() }),
            "f" => _ = self.foreign_position("EURUSD", true, 0.02),
            "k" => self.set_trading(Trading { changes: Changes::Garbled, ..Trading::default() }),
            "m" => self.set_trading(Trading { changes: Changes::Missing, ..Trading::default() }),
            "j" => self.set_trading(Trading { list_garbled: true, ..Trading::default() }),
            "p" => self.set_trading(Trading { phantom: true, ..Trading::default() }),
            _ => {}
        }
    }
}

/// What [`Server::control`] understands.
pub const CONTROLS: &str = "d = disconnect, a = server off, e = server on, z = new certificate\n\
    Orders: n = normal, t = fill only 0.01 lots, r = refuse, v = fill and disconnect, \
    l = lose and disconnect, u = hide stop loss and take profit, f = position of somebody else,\n    \
    k = report changes unreadably, m = do not report changes, j = unreadable list,\n    \
    p = report a fill that never was, code 10019 = refuse with this code\n\
    price EURUSD -5 = move the price by that many pips and hold it\n\
    account real, account demo, account unknown = kind of account from the next login on\n\
    depth on, depth off, depth cut = at the next subscription send market depth, say nothing or disconnect\n\
    phone s, phone t, phone c, phone o = on the phone set a stop loss, close 0.01 lots, close all, cancel the order";

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.cancel();
        self.drop_connections();
    }
}

fn self_signed() -> Arc<ServerConfig> {
    let key = rcgen::KeyPair::generate().expect("a key can be made");
    let mut params = rcgen::CertificateParams::default();
    params.distinguished_name.push(rcgen::DnType::CommonName, "Simulation");
    params.not_after = time::OffsetDateTime::now_utc() + time::Duration::days(365);
    let cert = params.self_signed(&key).expect("a certificate can be made");
    tls_config(vec![cert.der().clone()], PrivateKeyDer::try_from(key.serialize_der()).expect("the key is valid"))
}

#[expect(deprecated)] // Only because it has no post-quantum key exchange.
fn tls_config(chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Arc<ServerConfig> {
    let config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("the provider supports TLS 1.3")
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .expect("certificate and key match");
    Arc::new(config)
}

async fn accept(shared: Arc<Shared>, listener: TcpListener) {
    while let Ok((tcp, _)) = listener.accept().await {
        if *shared.refuse.lock().unwrap() {
            continue;
        }
        let drop = shared.drop.lock().unwrap().clone();
        tokio::spawn(drop.run_until_cancelled_owned(serve(shared.clone(), tcp)));
    }
}

/// Orders and stops wait for the market, connected or not.
async fn trade_alone(shared: Arc<Shared>) {
    let mut tick = tokio::time::interval(shared.config.tick_every);
    loop {
        tick.tick().await;
        shared.trigger();
    }
}

async fn serve(shared: Arc<Shared>, tcp: TcpStream) -> Option<()> {
    let _ = tcp.set_nodelay(true);
    let config = shared.tls.lock().unwrap().clone();
    let tls = TlsAcceptor::from(config).accept(tcp).await.ok()?;
    let mut socket = tokio_tungstenite::accept_async(tls).await.ok()?;
    let id = shared.connections.fetch_add(1, Relaxed) + 1;
    let news = shared.news.subscribe();
    let mut conn = Conn {
        shared,
        id,
        news,
        subscribed: Vec::new(),
        since: Instant::now(),
        ticks: 0,
        last: HashMap::new(),
        at_login: None,
        due: HashMap::new(),
        books: BTreeMap::new(),
    };
    let first_key = first_key();
    let mut tick = tokio::time::interval(conn.shared.config.tick_every);
    // Late answers to orders. Everything else goes on meanwhile.
    let mut held: VecDeque<(Instant, Vec<Answer>)> = VecDeque::new();
    loop {
        let due = held.front().map(|h| h.0);
        let answers = tokio::select! {
            message = socket.next() => match message?.ok()? {
                Message::Binary(b) => {
                    let answers = conn.handle(&first_key, &b)?;
                    let late = conn.shared.book.lock().unwrap().rules.late;
                    if !late.is_zero() && answers.iter().any(|a| a.0 == command::TRADE) {
                        held.push_back((Instant::now() + late, answers));
                        continue;
                    }
                    answers
                }
                Message::Close(_) => return None,
                _ => continue,
            },
            () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now).into()), if due.is_some() => {
                held.pop_front()?.1
            }
            news = conn.news.recv(), if conn.at_login.is_some() => {
                // A connection that is too slow would miss something.
                let (from, news) = news.ok()?;
                if from == conn.id { continue }
                news
            }
            _ = tick.tick() => {
                let quotes = Some(conn.quotes(false)).filter(|q| !q.is_empty()).map(|q| write_quotes(&q));
                let depth = conn.depth_news().map(|d| (command::DEPTH, 0, d));
                quotes.map(|q| (command::QUOTES, 0, q)).into_iter().chain(depth).collect()
            }
        };
        for (command, code, body) in answers {
            if command == book::HANG_UP {
                return None;
            }
            if matches!(
                command,
                command::TRADE | command::TRADE_RESULT | command::ACCOUNT | command::HISTORY | command::OPEN_LIST
            ) {
                let more = 1.0 + 0.5 * prices::noise(conn.ticks as i64 + unix_now());
                tokio::time::sleep(conn.shared.config.latency.mul_f64(more)).await;
            }
            let key = if command == command::KEY_EXCHANGE { &first_key } else { &SESSION_KEY };
            let unreadable = command == book::NOISE;
            let mut packet = ServerFrame { command, code, body }.seal(key);
            if unreadable {
                // Without its last byte there are no whole blocks any more.
                packet.pop();
            }
            socket.send(Message::Binary(packet.into())).await.ok()?;
        }
    }
}

type Answer = (u16, u8, Vec<u8>);

struct Conn {
    shared: Arc<Shared>,
    subscribed: Vec<usize>,
    since: Instant,
    ticks: u64,
    /// The last prices sent, to leave out unchanged sides.
    last: HashMap<usize, (f64, f64)>,
    /// When each symbol moves next, see [`Config::sparse`].
    due: HashMap<usize, Instant>,
    /// The order books that this connection gets, by symbol.
    books: BTreeMap<usize, depth::Told>,
    /// Positions and orders as of the login.
    /// The positions and the whole list, as the login showed them.
    at_login: Option<(Vec<PositionRecord>, Vec<u8>)>,
    id: usize,
    news: broadcast::Receiver<(usize, Vec<Answer>)>,
}

/// Sets stop loss and take profit of a position, 0 for none.
pub fn stops(symbol: &str, ticket: u64, sl: f64, tp: f64) -> TradeRequest {
    TradeRequest {
        action: action::SET_STOPS,
        symbol: symbol.into(),
        position: ticket,
        stop_loss: sl,
        take_profit: tp,
        ..TradeRequest::default()
    }
}

impl Shared {
    /// Tells everybody about pending orders that the market has reached.
    fn trigger(&self) {
        let news = self.book.lock().unwrap().trigger(&|name| self.price(name), self.now() as u32);
        if !news.is_empty() {
            let _ = self.news.send((0, news));
        }
    }

    fn foreign_order(&self, op: &TradeRequest) {
        let mut book = self.book.lock().unwrap();
        let news = book.foreign(op, &|name| self.price(name), self.now() as u32);
        let _ = self.news.send((0, news));
    }

    fn now(&self) -> i64 {
        unix_now() + self.clock.load(Relaxed)
    }

    /// Bid and ask.
    fn price(&self, name: &str) -> Option<(f64, f64)> {
        let i = self.config.symbols.iter().position(|s| s.name == name)?;
        let (bid, ask) = self.quote(i);
        let unit = 10f64.powi(self.config.symbols[i].digits as i32);
        Some((bid / unit, ask / unit))
    }

    /// The same as whole numbers.
    fn quote(&self, i: usize) -> (f64, f64) {
        let symbol = &self.config.symbols[i];
        let unit = 10f64.powi(symbol.digits as i32);
        let fixed = self.fixed.lock().unwrap().get(&symbol.name).copied();
        fixed.map_or_else(|| prices::quote(symbol, i, self.now()), |(b, a)| ((b * unit).round(), (a * unit).round()))
    }
}

impl Conn {
    fn now(&self) -> i64 {
        self.shared.now()
    }

    /// Unchanged sides are sent as 0, as real servers do.
    fn quotes(&mut self, all: bool) -> Vec<QuoteRecord> {
        if self.since.elapsed() < self.shared.config.quiet {
            return vec![];
        }
        let now = self.now();
        self.ticks += 1;
        if self.shared.config.sparse {
            return self.sparse_quotes(all);
        }
        let extra = if self.shared.config.busy { (self.ticks % 7) as f64 } else { 0.0 };
        let mut out = Vec::new();
        for &i in &self.subscribed {
            let (bid, ask) = self.shared.quote(i);
            // It is still traded at a price that stays.
            let all = all || self.shared.fixed.lock().unwrap().contains_key(&self.shared.config.symbols[i].name);
            let (bid, ask) = (bid + extra, ask + extra);
            let old = self.last.insert(i, (bid, ask)).filter(|_| !all);
            let changed = |new, old: Option<f64>| if old == Some(new) { 0.0 } else { new };
            let sent = (changed(bid, old.map(|o| o.0)), changed(ask, old.map(|o| o.1)));
            if sent == (0.0, 0.0) {
                continue;
            }
            out.push(quote_record(i, now, sent));
        }
        out
    }

    /// `new`: right after subscribing.
    fn sparse_quotes(&mut self, new: bool) -> Vec<QuoteRecord> {
        let (time, now) = (self.now(), Instant::now());
        if new {
            self.due.retain(|i, _| self.subscribed.contains(i));
            self.last.retain(|i, _| self.subscribed.contains(i));
        }
        let mut out = Vec::new();
        for &i in &self.subscribed {
            let chance = (prices::noise(self.ticks as i64 * 131 + i as i64) + 1.0) / 2.0;
            let pause = match chance {
                c if c < 0.6 => 1,
                c if c < 0.88 => 3,
                c if c < 0.98 => 8,
                _ => 36,
            };
            let pause = self.shared.config.tick_every * pause;
            let (bid, ask) = self.shared.quote(i);
            // What it was before is known here, but not told.
            let old = *self.last.entry(i).or_insert((bid, ask));
            let due = self.due.entry(i).or_insert(now + pause);
            if new || *due > now {
                continue;
            }
            *due = now + pause;
            let fixed = self.shared.fixed.lock().unwrap().contains_key(&self.shared.config.symbols[i].name);
            let side = (chance * 1e3) as u32 % 4;
            let (mut b, mut a) = (side != 0 && (fixed || bid != old.0), side != 1 && (fixed || ask != old.1));
            // Never a bid above the ask.
            if (b && bid > old.1) || (a && ask < old.0) {
                (b, a) = (true, true);
            }
            self.last.insert(i, (if b { bid } else { old.0 }, if a { ask } else { old.1 }));
            if b || a {
                out.push(quote_record(i, time, (if b { bid } else { 0.0 }, if a { ask } else { 0.0 })));
            }
        }
        out
    }

    /// `None` closes the connection.
    fn handle(&mut self, first_key: &Key, packet: &[u8]) -> Option<Vec<Answer>> {
        let first = ClientFrame::open(first_key, packet).ok();
        if first.is_some_and(|f| f.command == command::KEY_EXCHANGE && f.body.len() == 64) {
            return Some(vec![(command::KEY_EXCHANGE, 0, key_answer(&SESSION_KEY))]);
        }
        let frame = ClientFrame::open(&SESSION_KEY, packet).ok()?;
        let body = &frame.body[..];
        let config = &self.shared.config;
        let answer = match frame.command {
            command::LOGIN => {
                self.shared.logins.fetch_add(1, Relaxed);
                let form = LoginForm::read(body).ok()?;
                let mode = *self.shared.login.lock().unwrap();
                if mode == LoginMode::HangUp {
                    return None;
                }
                if mode == LoginMode::Refuse || form.account != config.login || *form.password != config.password {
                    // How a real server refuses is not known; any other answer
                    // than the login command counts as a refusal.
                    return Some(vec![(command::HEARTBEAT, 1, vec![])]);
                }
                let book = self.shared.book.lock().unwrap();
                let positions = book.position_list(&|name| self.shared.price(name), true);
                let list = book.list(&positions, true);
                self.at_login = Some((positions, list));
                self.news = self.shared.news.subscribe();
                vec![0; 168]
            }
            command::ACCOUNT => AccountRecord {
                kind: *self.shared.account_kind.lock().unwrap(),
                flags: config.account_flags,
                balance: self.shared.book.lock().unwrap().told_balance(),
                currency: "EUR".into(),
                leverage: 30,
                margin_mode: config.margin_mode,
                ..AccountRecord::default()
            }
            .write()
            .to_vec(),
            command::SYMBOLS => {
                if let Some(op) = self.shared.meanwhile.lock().unwrap().take() {
                    self.shared.foreign_order(&op);
                }
                symbols(&config.symbols)
            }
            command::TERMS => {
                let symbol = self.symbol(*read_terms_question(body).ok()?.first()?);
                let silent = self.shared.book.lock().unwrap().rules.no_details.clone();
                if silent.is_some() && silent.as_ref() == symbol.map(|s| &s.name) {
                    return Some(vec![]);
                }
                write_terms(&symbol.map(|s| self.terms(s)).into_iter().collect::<Vec<_>>())
            }
            command::SUBSCRIBE_QUOTES => {
                // Every command replaces the set.
                let ids = read_subscription(body).ok()?;
                self.subscribed =
                    ids.iter().filter(|id| self.symbol(**id).is_some()).map(|id| *id as usize - 1).collect();
                let quotes = self.quotes(true);
                let answer = (command::QUOTES, 0, write_quotes(&quotes));
                return Some(if quotes.is_empty() { vec![] } else { vec![answer] });
            }
            command::SUBSCRIBE_DEPTH => {
                let ids = read_subscription(body).ok()?;
                let mode = *self.shared.depth.lock().unwrap();
                let wanted = ids.iter().filter(|id| self.symbol(**id).is_some()).map(|id| *id as usize - 1).collect();
                self.shared.depth_asked.lock().unwrap().push(ids);
                match mode {
                    DepthMode::Normal => self.watch_depth(wanted),
                    DepthMode::Silent => self.books.clear(),
                    DepthMode::HangUp => return None,
                }
                return Some(self.depth_news().map(|d| (command::DEPTH, 0, d)).into_iter().collect());
            }
            command::BARS => self.candles(body)?,
            command::HEARTBEAT => vec![],
            command::OPEN_LIST => {
                let book = self.shared.book.lock().unwrap();
                match &self.at_login {
                    _ if book.rules.list_garbled => vec![1; 100],
                    Some((positions, _)) if book.rules.live_list == LiveList::OldPositions => {
                        book.list(positions, false)
                    }
                    Some((_, list)) if book.rules.live_list == LiveList::Old => list.clone(),
                    _ => book.list(&book.position_list(&|name| self.shared.price(name), false), false),
                }
            }
            command::HISTORY => {
                let asked = HistoryQuestion::read(body)?;
                self.shared.book.lock().unwrap().history(asked.from.into(), asked.to.into())
            }
            command::TRADE => {
                let mut book = self.shared.book.lock().unwrap();
                let answers = book.trade(body, &|name| self.shared.price(name), self.now() as u32);
                // Without an answer the others still hear of it.
                let mut news = answers.clone().unwrap_or_default();
                news.extend(book.news());
                news.retain(|(command, ..)| *command != command::TRADE);
                let _ = self.shared.news.send((self.id, news));
                // `None` closes the connection without an answer.
                return answers;
            }
            _ => return Some(vec![]),
        };
        Some(vec![(frame.command, 0, answer)])
    }

    /// A symbol by its number.
    fn symbol(&self, id: u32) -> Option<&Symbol> {
        self.shared.config.symbols.get((id as usize).checked_sub(1)?)
    }

    fn candles(&self, body: &[u8]) -> Option<Vec<u8>> {
        let asked = BarQuestion::read(body)?;
        let tf = Timeframe::ALL.into_iter().find(|t| t.number() == asked.timeframe)?;
        let config = &self.shared.config;
        let from = i64::from(asked.from).max(config.history_start);
        let i = config.symbols.iter().position(|s| s.name == *asked.symbol);
        let candles = |i: usize| prices::candles(&config.symbols[i], i, tf, from, asked.to.into(), self.now());
        Some(i.map_or_else(Vec::new, candles))
    }

    fn terms(&self, symbol: &Symbol) -> TermsRecord {
        let rules = &self.shared.book.lock().unwrap().rules;
        TermsRecord {
            symbol: symbol.name.as_str().into(),
            profit_currency: symbol.currency().into(),
            point: 10f64.powi(-(symbol.digits as i32)),
            contract_size: symbol.contract(),
            calculation: if symbol.is_forex() { 0 } else { 2 },
            trading: 4,
            execution: rules.execution,
            fillings: rules.fillings,
            instant_volume: units(100.0),
            volume_min: units(0.01),
            volume_max: units(100.0),
            volume_step: units(0.01),
            ..TermsRecord::default()
        }
    }
}

/// A side of 0 did not change.
fn quote_record(i: usize, time: i64, (bid, ask): (f64, f64)) -> QuoteRecord {
    let fields = u32::from(bid != 0.0) | u32::from(ask != 0.0) << 1;
    QuoteRecord { symbol: i as u32 + 1, time: time as i32, fields, bid, ask, ..QuoteRecord::default() }
}

fn symbols(symbols: &[Symbol]) -> Vec<u8> {
    let record = |(number, s): (u32, &Symbol)| SymbolRecord {
        name: s.name.as_str().into(),
        description: s.description.as_str().into(),
        digits: s.digits,
        number,
        path: s.path.as_str().into(),
    };
    Symbols::write(&(1..).zip(symbols).map(record).collect::<Vec<_>>())
}
