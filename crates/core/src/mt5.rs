//! The only place that touches the client for the broker, `lv_mt5`. Everything
//! else in this crate uses what is in here, so another version of the client
//! concerns this file alone.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lv_mt5::model::{Instrument, NewOrder, Outcome};
use lv_mt5::{Listener, Observer, Terminal};

pub use lv_mt5::model::{
    Account, AccountKind, Bar as Candle, Calculation, Deal, DealEntry, DealKind, Holdings, MarginMode,
    NewOrder as Order, OrderPrice, PendingKind, PendingOrder, Position, Side, Stop, Terms, Timeframe, TradingMode,
    Verdict,
};
pub use lv_mt5::transport::Address;
pub use lv_mt5::{
    Access, CertificateFacts, Company, DepthState, Directory, DirectoryIdentity, Error, Key, Place, Result, Roots, wire,
};

/// Key of the first exchange with a simulator, invented. `crates/sim` has the same.
pub const SIMULATOR_KEY: Key = Key::new([0x24; 32]);

/// Codes of the server that need a name here.
pub mod code {
    pub const PLACED: u32 = 10_008;
    pub const PARTLY: [u32; 2] = [10_010, 11_001];
    /// The server gave up, did something else, or lost its connection. Whether
    /// something was executed is open.
    pub const OPEN: [u32; 3] = [10_011, 10_012, 10_031];
}

/// A symbol of the broker. Copies are cheap.
#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub name: Arc<str>,
    pub description: Arc<str>,
    pub path: Arc<str>,
    pub digits: u32,
    /// Valid for the current login only.
    number: u32,
}

impl From<Instrument> for Symbol {
    fn from(i: Instrument) -> Self {
        Self {
            name: i.name.into(),
            description: i.description.into(),
            path: i.path.into(),
            digits: i.digits,
            number: i.number,
        }
    }
}

/// The latest prices of a symbol. A side is `None` until the server sent it.
#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    pub symbol: Arc<str>,
    pub digits: u32,
    pub bid: Option<f64>,
    pub ask: Option<f64>,
    /// Seconds on the server's clock.
    pub server_time: i64,
    /// Unix milliseconds by this computer's clock.
    pub received: i64,
}

/// An order book. There are levels only if it is live.
#[derive(Debug, Clone, PartialEq)]
pub struct Depth {
    pub symbol: String,
    pub state: DepthState,
    /// Price and size, the best one first. The size is counted like volumes of
    /// orders. Nobody confirmed that these are lots.
    pub bids: Vec<(f64, f64)>,
    pub asks: Vec<(f64, f64)>,
    /// Unix milliseconds on the server's clock.
    pub time: i64,
    /// Unix milliseconds by this computer's clock.
    pub received: i64,
    pub corrected: u32,
}

/// What the client tells by itself.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Quote(Quote),
    /// The order book of this symbol is another one.
    Depth(String),
    /// The connection broke. The client connects again.
    Down,
    /// There is another connection: the old one broke, or it was replaced to be
    /// certain about the positions. Prices and candles in between are missing.
    Up,
    /// There will be no other connection.
    Failed(Error),
    /// Something on the account changed.
    Trade,
}

/// What the server says about the account, for the diagnosis.
pub enum Heard<'a> {
    /// A new login has its list of positions and orders.
    Listed(&'a [u8]),
    /// Nobody asked for this message. With its command.
    Pushed(u16, &'a [u8]),
    /// The answer to a login: command and code.
    LoggedIn(u16, u8),
    /// Why the positions are not certain.
    Doubted(&'a str),
}

/// Hears it on the task of the connection.
pub struct Ear<F>(pub F);

impl<F: Fn(Heard<'_>) + Send + Sync> Observer for Ear<F> {
    fn unrequested(&self, command: u16, _: u8, body: &[u8]) {
        (self.0)(Heard::Pushed(command, body));
    }

    fn login_answer(&self, command: u16, code: u8) {
        (self.0)(Heard::LoggedIn(command, code));
    }

    fn first_list(&self, body: &[u8]) {
        (self.0)(Heard::Listed(body));
    }

    fn not_certain(&self, reason: &str) {
        (self.0)(Heard::Doubted(reason));
    }
}

/// What became of a request that was sent. It is never sent again.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Accepted(Verdict),
    /// Certainly nothing was executed.
    Refused(Verdict),
    /// Perhaps it was executed, with the reason why nobody knows.
    Unknown(String),
}

impl From<Outcome> for Reply {
    /// Only what is certainly one of the two counts as such, whatever the client
    /// makes of a code.
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Verdict(v) if code::OPEN.contains(&v.code) => Self::Unknown(unclear(v.code)),
            Outcome::Verdict(v) if v.is_success() => Self::Accepted(v),
            Outcome::Verdict(v) if v.is_refusal() => Self::Refused(v),
            Outcome::Verdict(v) => Self::Unknown(unclear(v.code)),
            Outcome::Unknown { reason } => Self::Unknown(reason),
        }
    }
}

fn unclear(code: u32) -> String {
    format!("the server answered with code {code}, which does not tell the outcome")
}

/// A last look at the positions, right before something is sent.
pub type Still = Box<dyn FnOnce(&Holdings) -> bool + Send>;

pub trait StopExt {
    fn price(self) -> Option<f64>;
    /// The outer `None`: nobody knows.
    fn known(self) -> Option<Option<f64>>;
    fn of(price: Option<f64>) -> Self;
}

impl StopExt for Stop {
    fn price(self) -> Option<f64> {
        if let Self::At(price) = self { Some(price) } else { None }
    }

    fn known(self) -> Option<Option<f64>> {
        match self {
            Self::At(price) => Some(Some(price)),
            Self::None => Some(None),
            Self::Unknown | Self::Missing => None,
        }
    }

    fn of(price: Option<f64>) -> Self {
        price.map_or(Self::None, Self::At)
    }
}

#[derive(Default)]
struct Symbols {
    all: Arc<[Symbol]>,
    by_name: HashMap<Arc<str>, usize>,
}

/// A comparison that comes sooner after a new list may have been on its way
/// already, so it says nothing about what the server left out because of the list.
const ON_ITS_WAY: Duration = Duration::from_secs(1);

/// Whether order books that stayed in a new list can still be shown.
#[derive(Default)]
struct Kept {
    /// How long they are shown without a whole book. `None`: the client begins
    /// every book anew, so nothing has to be decided here.
    limit: Option<Duration>,
    /// When the list changed last.
    changed: Option<Instant>,
    /// When a whole book came last, by the number of the symbol.
    wholes: HashMap<u32, Instant>,
    /// A whole book was not what was shown until then. This server leaves
    /// something out, so from then on nothing is shown without a whole book.
    wrong: bool,
}

impl Kept {
    fn hear(&mut self, body: &[u8], now: Instant) {
        let settled = self.changed.is_none_or(|at| now.duration_since(at) >= ON_ITS_WAY);
        let whole = |r: &wire::DepthRecord| match r.state {
            // Only a new start clears the book first. Otherwise it is a comparison at a full second.
            wire::STATE_FIRST => settled || r.levels.first().is_some_and(|l| l.side == wire::SIDE_CLEAR),
            wire::STATE_CHECK => settled,
            _ => false,
        };
        // What cannot be read makes all books unknown, which the client does.
        for r in wire::DepthRecord::read_all(body).unwrap_or_default().iter().filter(|r| whole(r)) {
            self.wholes.insert(r.symbol, now);
        }
    }

    /// `corrected`: how often a whole book was another one than expected.
    fn holds(&mut self, number: u32, corrected: u64, now: Instant) -> bool {
        self.wrong |= corrected > 0;
        let (Some(limit), Some(changed)) = (self.limit, self.changed) else { return true };
        let whole = self.wholes.get(&number).is_some_and(|at| *at >= changed);
        whole || !self.wrong && now.duration_since(changed) < limit
    }
}

/// Hears of whole order books, and passes everything on.
struct Wholes {
    kept: Arc<Mutex<Kept>>,
    next: Option<Arc<dyn Observer>>,
}

impl Observer for Wholes {
    fn unrequested(&self, command: u16, code: u8, body: &[u8]) {
        if command == wire::command::DEPTH {
            self.kept.lock().unwrap().hear(body, Instant::now());
        }
        self.next.iter().for_each(|o| o.unrequested(command, code, body));
    }

    fn login_answer(&self, command: u16, code: u8) {
        self.next.iter().for_each(|o| o.login_answer(command, code));
    }

    fn unusual_code(&self, command: u16, code: u8) {
        self.next.iter().for_each(|o| o.unusual_code(command, code));
    }

    fn first_list(&self, body: &[u8]) {
        self.next.iter().for_each(|o| o.first_list(body));
    }

    fn not_certain(&self, reason: &str) {
        self.next.iter().for_each(|o| o.not_certain(reason));
    }
}

struct Local {
    listener: Arc<dyn Fn(Event) + Send + Sync>,
    kept: Arc<Mutex<Kept>>,
    /// Read again after every login.
    symbols: Mutex<Option<Arc<Symbols>>>,
}

/// One login. Clones share it.
#[derive(Clone)]
pub struct Client {
    terminal: Terminal,
    local: Arc<Local>,
}

impl Client {
    /// Logs in with a single attempt. The listener must not block. `keep_depth`:
    /// how long order books that stay in a new list are shown without a whole one.
    pub async fn open(
        mut access: Access,
        keep_depth: Option<Duration>,
        listener: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self> {
        let kept = Arc::new(Mutex::new(Kept { limit: keep_depth, ..Kept::default() }));
        access.keep_depth = keep_depth.is_some();
        if access.keep_depth {
            access.observer = Some(Arc::new(Wholes { kept: kept.clone(), next: access.observer.take() }));
        }
        let local = Arc::new(Local { listener: Arc::new(listener), kept, symbols: Mutex::default() });
        let for_events = local.clone();
        let events: Listener = Arc::new(move |event| for_events.heard(event));
        Ok(Self { terminal: Terminal::open(access, events).await?, local })
    }

    pub fn close(&self) {
        self.terminal.close();
    }

    /// Replaces the connection.
    pub fn drop_connection(&self) {
        self.terminal.reconnect();
    }

    pub fn is_connected(&self) -> bool {
        self.terminal.online()
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.terminal.same_login(&other.terminal)
    }

    pub fn server(&self) -> String {
        self.terminal.server_name()
    }

    pub fn answer_time(&self) -> Option<Duration> {
        self.terminal.response_time()
    }

    fn catalog(&self) -> Arc<Symbols> {
        let mut kept = self.local.symbols.lock().unwrap();
        let read = || {
            let all: Arc<[Symbol]> = self.terminal.instruments().into_iter().map(Symbol::from).collect();
            let mut by_name = HashMap::with_capacity(all.len());
            for (at, s) in all.iter().enumerate() {
                by_name.entry(s.name.clone()).or_insert(at);
            }
            Arc::new(Symbols { all, by_name })
        };
        kept.get_or_insert_with(read).clone()
    }

    pub fn symbols(&self) -> Arc<[Symbol]> {
        self.catalog().all.clone()
    }

    pub fn symbol(&self, name: &str) -> Option<Symbol> {
        let catalog = self.catalog();
        catalog.by_name.get(name).map(|at| catalog.all[*at].clone())
    }

    /// Replaces the symbols whose prices come.
    pub fn subscribe(&self, names: &BTreeSet<Arc<str>>) {
        self.terminal.follow(names.iter().map(|n| &**n));
    }

    /// Candles that begin from `from` to `to`, in seconds of the server's clock.
    pub async fn candles(&self, symbol: &str, tf: Timeframe, from: i64, to: i64) -> Result<Vec<Candle>> {
        self.terminal.bars(symbol, tf, from, to).await
    }

    /// Contract details. `None`: the server does not tell anything usable.
    pub async fn spec(&self, symbol: &str) -> Result<Option<Terms>> {
        match self.terminal.terms(symbol).await {
            Ok(terms) => Ok(Some(terms)),
            Err(Error::UnexpectedAnswer(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn cached_spec(&self, symbol: &str) -> Option<Terms> {
        self.terminal.known_terms(symbol)
    }

    pub fn cached_account(&self) -> Option<Account> {
        self.terminal.account()
    }

    /// Fails if the server tells no amounts, as nothing certain can be shown then.
    pub async fn account(&self) -> Result<Account> {
        let account = self.terminal.refresh_account().await?;
        if account.balance.is_none() || account.credit.is_none() {
            return Err(Error::UnexpectedAnswer("the balance or the credit is not a number".into()));
        }
        Ok(account)
    }

    /// Positions and orders after a comparison with the server.
    pub async fn positions(&self) -> Result<Holdings> {
        self.terminal.holdings().await
    }

    /// Positions and orders as of now. Fails if they are not certain.
    pub fn positions_now(&self) -> Result<Holdings> {
        self.terminal.holdings_now()
    }

    /// Between two seconds of the server's clock.
    pub async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>> {
        self.terminal.deals(from, to).await
    }

    /// Deals and finished orders as the server tells them, for checks alone.
    pub async fn past(&self, from: i64, to: i64) -> Result<wire::History> {
        let limit = |at: i64| at.clamp(0, u32::MAX.into()) as u32;
        let question = wire::HistoryQuestion { from: limit(from), to: limit(to) };
        let (_, body) = self.terminal.ask_raw(wire::command::HISTORY, question.write()).await?;
        Ok(wire::History::read(&body)?)
    }

    pub fn watch_depth(&self, names: &BTreeSet<Arc<str>>) {
        self.local.kept.lock().unwrap().changed = Some(Instant::now());
        self.terminal.follow_depth(names.iter().map(|n| &**n));
    }

    /// `None`: nobody asked for it.
    pub fn depth(&self, symbol: &str) -> Option<Depth> {
        let levels = |all: Vec<lv_mt5::Level>| {
            all.into_iter().map(|l| (l.price, l.amount as f64 / wire::UNITS_PER_LOT)).collect()
        };
        let mut d = self.terminal.depth(symbol)?;
        if d.state == DepthState::Live {
            let number = self.symbol(symbol)?.number;
            if !self.local.kept.lock().unwrap().holds(number, d.corrected, Instant::now()) {
                d.state = DepthState::Unknown;
                d.bids.clear();
                d.asks.clear();
            }
        }
        Some(Depth {
            symbol: d.symbol,
            // Without its times a book cannot be shown as a current one.
            state: match d.state {
                DepthState::Live if d.time.is_none() || d.received_at.is_none() => DepthState::Unknown,
                state => state,
            },
            bids: levels(d.bids),
            asks: levels(d.asks),
            time: d.time.unwrap_or_default(),
            received: d.received_at.unwrap_or_default(),
            corrected: d.corrected.try_into().unwrap_or(u32::MAX),
        })
    }

    // An error of these means that nothing was sent.

    pub async fn place(&self, order: &NewOrder) -> Result<Reply> {
        self.terminal.submit(order).await.map(Reply::from)
    }

    pub async fn close_position(&self, p: &Position, lots: f64) -> Result<Reply> {
        self.terminal.close_out(p, Some(lots), None).await.map(Reply::from)
    }

    /// `still`: it is sent only if this holds at the last moment.
    pub async fn modify_position(
        &self,
        p: &Position,
        sl: Option<f64>,
        tp: Option<f64>,
        still: Option<Still>,
    ) -> Result<Reply> {
        let check = still.map(|still| -> lv_mt5::LastCheck {
            Box::new(move |now| if still(now) { Ok(()) } else { Err("it has just changed".into()) })
        });
        self.terminal.set_stops(p, sl, tp, check).await.map(Reply::from)
    }

    /// Changes the order to these values.
    pub async fn modify_order(&self, new: &PendingOrder) -> Result<Reply> {
        self.terminal.revise_exactly(new).await.map(Reply::from)
    }

    pub async fn cancel_order(&self, o: &PendingOrder) -> Result<Reply> {
        self.terminal.withdraw(o).await.map(Reply::from)
    }
}

impl Local {
    fn heard(&self, event: lv_mt5::Event) {
        use lv_mt5::Event as E;
        let event = match event {
            E::Quote(q) => Event::Quote(Quote {
                symbol: q.symbol.into(),
                digits: q.digits,
                bid: q.bid,
                ask: q.ask,
                server_time: q.time,
                received: q.received_at,
            }),
            E::Depth { symbol } => Event::Depth(symbol),
            E::Lost { .. } => Event::Down,
            E::Back | E::Replaced => {
                // The new login has its own list.
                *self.symbols.lock().unwrap() = None;
                Event::Up
            }
            E::GaveUp { reason } => Event::Failed(reason),
            E::AccountChanged => Event::Trade,
        };
        (self.listener)(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_that_stayed_needs_a_whole_one_in_time() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let record =
            |symbol, state| wire::DepthRecord { symbol, time: 5, milliseconds: 0, state, flags: 0, levels: vec![] };
        let hear = |kept: &mut Kept, symbol, state, s| {
            kept.hear(&wire::DepthRecord::write_all(&[record(symbol, state)]), at(s));
        };
        let mut kept = Kept { limit: Some(Duration::from_secs(40)), ..Kept::default() };
        hear(&mut kept, 1, wire::STATE_FIRST, 0);
        kept.changed = Some(at(10));
        assert!(kept.holds(1, 0, at(49)) && !kept.holds(1, 0, at(50)));
        // Nor does one that was on its way when the list changed.
        hear(&mut kept, 1, wire::STATE_CHECK, 10);
        hear(&mut kept, 1, wire::STATE_FIRST, 10);
        assert!(!kept.holds(1, 0, at(50)));
        // A change proves nothing, and neither does the book of another symbol.
        hear(&mut kept, 1, wire::STATE_CHANGE, 20);
        hear(&mut kept, 2, wire::STATE_CHECK, 20);
        assert!(!kept.holds(1, 0, at(50)) && kept.holds(2, 0, at(50)));
        hear(&mut kept, 1, wire::STATE_CHECK, 51);
        assert!(kept.holds(1, 0, at(500)));
        // One that was wrong ends it for all, until each has a whole one again.
        assert!(kept.holds(1, 1, at(500)));
        kept.changed = Some(at(600));
        assert!(!kept.holds(1, 0, at(601)) && !kept.holds(2, 0, at(601)));
        hear(&mut kept, 2, wire::STATE_FIRST, 602);
        assert!(!kept.holds(1, 0, at(603)) && kept.holds(2, 0, at(603)));
    }

    #[test]
    fn only_clear_codes_tell_the_outcome() {
        let reply = |code| {
            let verdict = Verdict { code, ticket: None, deal: None, lots: None, price: None, comment: String::new() };
            Reply::from(Outcome::Verdict(verdict))
        };
        for code in [10_008, 10_009, 10_010, 11_001] {
            assert!(matches!(reply(code), Reply::Accepted(_)), "{code}");
        }
        for code in [10_004, 10_006, 10_013, 10_019, 10_030, 10_036] {
            assert!(matches!(reply(code), Reply::Refused(_)), "{code}");
        }
        for code in [0, 1, 10_001, 10_005, 10_011, 10_012, 10_028, 10_031, 10_037, 12_345, u32::MAX] {
            assert!(matches!(reply(code), Reply::Unknown(_)), "{code}");
        }
        assert_eq!(Reply::from(Outcome::Unknown { reason: "x".into() }), Reply::Unknown("x".into()));
    }
}
