//! The client: one login that is kept alive.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{OwnedMutexGuard, mpsc, oneshot, watch};
use tokio::time::{Instant, sleep, timeout, timeout_at};
use zeroize::Zeroizing;

use crate::book::{Depth, DepthState};
use crate::calendar::{DAY, unix_ms};
use crate::certificate::{CertificateDecision, Roots};
use crate::directory::Directory;
use crate::error::{Error, Result};
use crate::ledger::KnownStops;
use crate::model::{Account, Bar, Deal, Holdings, Instrument, MarginMode, Quote, Terms, Timeframe};
use crate::session::{
    Catalog, DEPTH_BLAME, Event, Hub, Listener, Observer, Session, Unanswered, no_connection,
};
use crate::transport::{Address, Dial, Link, WebSocketDialer};
use crate::wire::{
    AccountRecord, BarQuestion, ClientFrame, History, HistoryQuestion, Key, LoginForm, OpenList,
    ServerFrame, Symbols, command, key_question, read_bars, read_key_answer, read_terms,
    terms_question,
};

const ANSWER: Duration = Duration::from_secs(20);
const BARS_ANSWER: Duration = Duration::from_secs(45);
/// How long reading waits for a connection to return.
const RETURN: Duration = Duration::from_secs(45);
const LONGEST_PAUSE: Duration = Duration::from_secs(30);
/// Unusable contract details are not asked for again before this time.
const TERMS_PAUSE: Duration = Duration::from_secs(60);
/// How long a difference may be one that is still on its way.
const ON_ITS_WAY: Duration = Duration::from_secs(2);

/// Where to connect to.
#[derive(Clone)]
pub enum Place {
    /// Look the server up by its name.
    Directory(Directory),
    /// Use this address and no directory.
    Fixed(Address),
}

/// Everything that is needed to log in.
pub struct Access {
    /// Name of the server.
    pub server: String,
    /// Account number.
    pub account: u64,
    /// Password. It is wiped when the client ends.
    pub password: Zeroizing<String>,
    /// Where to connect to.
    pub place: Place,
    /// Key of the first exchange.
    pub connection_key: Key,
    /// Decides about the certificate, on every connection.
    pub certificate: CertificateDecision,
    /// Trusted authorities.
    pub roots: Roots,
    /// Time to connect to one address.
    pub connect_limit: Duration,
    /// Longest pause between two attempts to connect again. The pauses grow from
    /// 1 s up to it, and start anew after a connection that lasted longer.
    pub longest_pause: Duration,
    /// If the connection breaks this soon after the first depth subscription of a
    /// symbol, that symbol is not subscribed again.
    pub depth_blame: Duration,
    /// Keeps the books of symbols that stay when [`Terminal::follow_depth`] changes
    /// the list, as long as the connection holds. Only right for a server that goes
    /// on sending their changes without a gap. Otherwise a book can be wrong until
    /// its next full state. If off, all books start anew with every change.
    pub keep_depth: bool,
    /// Watches the raw traffic.
    pub observer: Option<Arc<dyn Observer>>,
    /// Replaces the network, for tests and simulators.
    pub dialer: Option<Arc<dyn Dial>>,
}

impl Access {
    /// Access with the usual key, public authorities, 15 s for each address, 30 s
    /// for [`Self::longest_pause`], 35 s for [`Self::depth_blame`], without
    /// [`Self::keep_depth`] and without an observer.
    pub fn new(
        server: impl Into<String>,
        account: u64,
        password: Zeroizing<String>,
        place: Place,
        certificate: CertificateDecision,
    ) -> Self {
        Self {
            server: server.into(),
            account,
            password,
            place,
            connection_key: crate::defaults::CONNECTION_KEY,
            certificate,
            roots: Roots::Public,
            connect_limit: Duration::from_secs(15),
            longest_pause: LONGEST_PAUSE,
            depth_blame: DEPTH_BLAME,
            keep_depth: false,
            observer: None,
            dialer: None,
        }
    }
}

impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Access")
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

/// The state of the connection, for everybody who waits for it.
#[derive(Clone)]
enum Phase {
    Online(Arc<Session>),
    Down,
    Ended(Error),
}

enum Order {
    /// Break the connection and connect again.
    Break,
    /// Replace the login to read the positions anew.
    Renew {
        id: u64,
        turn: OwnedMutexGuard<()>,
        done: oneshot::Sender<()>,
    },
    Close,
}

/// How often the login may be replaced to clear up the positions.
#[derive(Default)]
struct Renewals {
    recent: VecDeque<Instant>,
    last: Option<Instant>,
    /// Renewals in a row that did not help.
    in_vain: u32,
}

impl Renewals {
    const WINDOW: Duration = Duration::from_secs(5 * 60);
    const MOST: usize = 4;
    const PAUSE: Duration = Duration::from_secs(60);

    /// `suspected`: something unreadable is the reason. A server that sends such
    /// messages often must not cause one login after the other.
    fn allow(&mut self, suspected: bool) -> bool {
        self.recent.retain(|at| at.elapsed() < Self::WINDOW);
        // The first may follow at once. If it did not help, 1, 2, 4, 8 minutes.
        let pause = match self.in_vain {
            0 if suspected => Self::PAUSE,
            0 => Duration::ZERO,
            tries => Self::PAUSE * (1 << (tries - 1).min(3)),
        };
        if self.recent.len() >= Self::MOST || self.last.is_some_and(|last| last.elapsed() < pause) {
            return false;
        }
        self.recent.push_back(Instant::now());
        self.last = Some(Instant::now());
        self.in_vain += 1;
        true
    }

    fn helped(&mut self) {
        self.in_vain = 0;
    }
}

pub(crate) struct Core {
    account: u64,
    password: Mutex<Option<Zeroizing<String>>>,
    place: Place,
    key: Key,
    dialer: Arc<dyn Dial>,
    connect_limit: Duration,
    longest_pause: Duration,
    depth_blame: Duration,
    /// As the directory writes it, once it is known.
    server: Mutex<String>,
    last_address: Mutex<Option<Address>>,
    pub(crate) hub: Arc<Hub>,
    phase: watch::Sender<Phase>,
    /// The current login, or the last one while there is none.
    latest: Mutex<Option<Arc<Session>>>,
    orders: mpsc::UnboundedSender<Order>,
    known_stops: Mutex<KnownStops>,
    /// Closing deals in the history that was read last.
    known_closes: Mutex<HashSet<u64>>,
    next_id: AtomicU64,
    terms: Mutex<HashMap<String, KnownTerms>>,
    /// Only one trade request is under way, and no login is replaced meanwhile.
    pub(crate) turn: Arc<tokio::sync::Mutex<()>>,
    renewals: Mutex<Renewals>,
    checks_begun: AtomicU64,
    last_check: tokio::sync::Mutex<(u64, Result<Holdings>)>,
}

struct KnownTerms {
    /// Login in which it was asked for.
    login: u64,
    at: Instant,
    /// `None` if the answer was not usable.
    terms: Option<Terms>,
}

/// Why connecting did not work.
enum Failed {
    /// The server hung up without an answer to the login.
    Dropped,
    /// The server left the login unanswered.
    Ignored,
    Other(Error),
}

impl From<Failed> for Error {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::Dropped => Self::LoginDropped,
            Failed::Ignored => Self::NoAnswer,
            Failed::Other(error) => error,
        }
    }
}

impl From<Error> for Failed {
    fn from(error: Error) -> Self {
        Self::Other(error)
    }
}

/// One login to a trading server.
///
/// Copies share it. It ends with [`Terminal::close`] or with the last copy.
#[derive(Clone)]
pub struct Terminal {
    pub(crate) core: Arc<Core>,
    _owner: Arc<Owner>,
}

struct Owner(Arc<Core>);

impl Drop for Owner {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Terminal {
    /// Logs in and loads everything. Fails without a second login, because a
    /// wrong password sent again and again can lock the account.
    ///
    /// The listener gets the events from then on and must not block.
    pub async fn open(access: Access, listener: Listener) -> Result<Self> {
        let key = access.connection_key;
        let dialer = access.dialer.unwrap_or_else(|| {
            Arc::new(WebSocketDialer {
                decide: access.certificate,
                roots: access.roots,
            })
        });
        let (orders, inbox) = mpsc::unbounded_channel();
        let core = Arc::new(Core {
            account: access.account,
            password: Mutex::new(Some(access.password)),
            place: access.place,
            key,
            dialer,
            connect_limit: access.connect_limit,
            longest_pause: access.longest_pause,
            depth_blame: access.depth_blame,
            server: Mutex::new(access.server),
            last_address: Mutex::default(),
            hub: Arc::new(Hub::new(listener, access.observer, access.keep_depth)),
            phase: watch::Sender::new(Phase::Down),
            latest: Mutex::default(),
            orders,
            known_stops: Mutex::default(),
            known_closes: Mutex::default(),
            next_id: AtomicU64::new(1),
            terms: Mutex::default(),
            turn: Arc::default(),
            renewals: Mutex::default(),
            checks_begun: AtomicU64::new(0),
            last_check: tokio::sync::Mutex::new((0, Ok(Holdings::default()))),
        });
        // From here on the password is wiped even if this future is dropped.
        let owner = Arc::new(Owner(core.clone()));
        let session = core.connect().await?;
        core.go_online(&session);
        tokio::spawn(core.clone().keep_alive(session, inbox));
        Ok(Self {
            core,
            _owner: owner,
        })
    }

    /// Ends for good. Everything that waits returns [`Error::Closed`]; a trade
    /// request that was sent already returns "outcome unknown".
    pub fn close(&self) {
        self.core.close();
    }

    /// Breaks the connection on purpose. A new one follows at once.
    pub fn reconnect(&self) {
        let _ = self.core.orders.send(Order::Break);
    }

    /// Whether there is a connection right now.
    pub fn online(&self) -> bool {
        self.core.current().is_ok()
    }

    /// How fast the server answers, if that was measured lately.
    pub fn response_time(&self) -> Option<Duration> {
        self.core.current().ok()?.view().response_time()
    }

    /// Code in the answer to the latest login, for diagnosis. Normally 0.
    ///
    /// The answer to a refused login goes to [`Observer::login_answer`].
    pub fn login_code(&self) -> Option<u8> {
        Some(self.core.latest()?.login_code)
    }

    /// Sends any question and returns code and body of the answer, for diagnosis.
    ///
    /// It is sent once, on the current connection. Commands that trade, log in,
    /// subscribe or are never answered are [`Error::InvalidInput`]. What a
    /// command does that is not in [`command`] is not known.
    pub async fn ask_raw(&self, command: u16, body: Vec<u8>) -> Result<(u8, Vec<u8>)> {
        if matches!(
            command,
            command::KEY_EXCHANGE
                | command::SUBSCRIBE_QUOTES
                | command::QUOTES
                | command::CHANGES
                | command::TRADE
                | command::TRADE_RESULT
                | command::SUBSCRIBE_DEPTH
                | command::DEPTH
                | command::LOGIN
                | command::HEARTBEAT
        ) {
            return Err(Error::InvalidInput("this command is not a question".into()));
        }
        match self.core.current()?.ask(command, body, ANSWER).await {
            Ok(frame) => Ok((frame.code, frame.body)),
            Err(Unanswered::TimedOut) => Err(Error::NoAnswer),
            Err(Unanswered::Lost) => Err(self.core.current().err().unwrap_or_else(no_connection)),
        }
    }

    /// Name of the server.
    pub fn server_name(&self) -> String {
        self.core.server.lock().unwrap().clone()
    }

    /// Whether both are copies of the same login.
    pub fn same_login(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.core, &other.core)
    }

    /// The account as it is known. The balance follows every deal.
    pub fn account(&self) -> Option<Account> {
        self.core.latest()?.view().account.clone()
    }

    /// Asks the server for the account.
    pub async fn refresh_account(&self) -> Result<Account> {
        let (_, frame) = self
            .core
            .read(command::ACCOUNT, ANSWER, |_| Ok(Vec::new()))
            .await?;
        Ok(AccountRecord::from_answer(&frame.body)?.into())
    }

    /// All symbols, in the order of the server.
    pub fn instruments(&self) -> Vec<Instrument> {
        self.core
            .latest()
            .map_or_else(Vec::new, |session| session.catalog().all.clone())
    }

    /// One symbol.
    pub fn instrument(&self, name: &str) -> Option<Instrument> {
        self.core.latest()?.catalog().named(name).cloned()
    }

    /// Replaces the list of symbols whose quotes are reported. Names that the
    /// server does not know are left out.
    ///
    /// Symbols of open positions are followed anyway, without reports. If such a
    /// symbol is new in the list, its latest quote is reported at once, unless it
    /// is older than a minute.
    pub fn follow<S: Into<String>>(&self, names: impl IntoIterator<Item = S>) {
        self.core.hub.wants.lock().unwrap().followed = names.into_iter().map(Into::into).collect();
        self.core.sync();
    }

    /// The latest quote. It is there only for symbols that are followed.
    pub fn price(&self, name: &str) -> Option<Quote> {
        let session = self.core.latest()?;
        let instrument = session.catalog().named(name)?;
        session.view().quote(instrument)
    }

    /// Waits until bid and ask are known, however long that takes.
    pub async fn await_price(&self, name: &str) -> Result<Quote> {
        let _need = self.core.need(name);
        let mut quoted = self.core.hub.quoted.subscribe();
        loop {
            let session = self.core.online(None).await?;
            let instrument = session
                .catalog()
                .named(name)
                .ok_or_else(|| Error::UnknownSymbol(name.to_string()))?;
            quoted.borrow_and_update();
            let quote = session.view().quote(instrument);
            if let Some(quote) = quote.filter(|quote| quote.bid.is_some() && quote.ask.is_some()) {
                return Ok(quote);
            }
            tokio::select! {
                _ = quoted.changed() => {}
                _ = session.ended() => {}
            }
        }
    }

    /// Candles that begin between `from` and `to`, both inclusive and in
    /// seconds on the server clock, oldest first. Candles whose prices are not
    /// numbers are left out.
    ///
    /// The server clock is usually ahead of UTC. To get the newest candles, add
    /// a day to the current time.
    pub async fn bars(&self, name: &str, frame: Timeframe, from: i64, to: i64) -> Result<Vec<Bar>> {
        if from > to {
            return Err(Error::InvalidInput("the time range is empty".into()));
        }
        let clamp = |time: i64| time.clamp(0, i32::MAX.into()) as i32;
        let (first, last) = (clamp(from), clamp(to));
        let (_, answer) = self
            .core
            .read(command::BARS, BARS_ANSWER, |session| {
                let instrument = session
                    .catalog()
                    .named(name)
                    .ok_or_else(|| Error::UnknownSymbol(name.to_string()))?;
                Ok(BarQuestion {
                    symbol: instrument.name.as_str().into(),
                    timeframe: frame.number(),
                    from: first,
                    to: last,
                }
                .write())
            })
            .await?;
        // The last one of two with the same time wins.
        let bars: std::collections::BTreeMap<i64, Bar> = read_bars(&answer.body)?
            .into_iter()
            .filter(|bar| (first..=last).contains(&bar.time))
            .filter_map(|bar| Some((bar.time.into(), Bar::read(&bar)?)))
            .collect();
        Ok(bars.into_values().collect())
    }

    /// Contract details. The server is asked once in each login.
    pub async fn terms(&self, name: &str) -> Result<Terms> {
        if let Some(terms) = self.core.remembered_terms(name) {
            return terms;
        }
        let (session, answer) = self
            .core
            .read(command::TERMS, ANSWER, |session| terms_body(session, name))
            .await?;
        self.core.keep_terms(&session, name, &answer)
    }

    /// Contract details, if they were loaded before.
    pub fn known_terms(&self, name: &str) -> Option<Terms> {
        self.core.terms.lock().unwrap().get(name)?.terms.clone()
    }

    /// Positions and pending orders, compared with the server first.
    ///
    /// If they do not fit together, the login is replaced once. If that does not
    /// help, the answer is [`Error::NotCertain`] and never an old list.
    pub async fn holdings(&self) -> Result<Holdings> {
        self.core.certain().await
    }

    /// Positions and pending orders from memory, without asking the server.
    pub fn holdings_now(&self) -> Result<Holdings> {
        let session = self.core.current()?;
        let view = session.view();
        match view.ledger.uncertainty() {
            Some(why) => Err(Error::NotCertain(why)),
            None => Ok(view.holdings(session.catalog())),
        }
    }

    /// Deals between `from` and `to`, in seconds on the server clock.
    pub async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>> {
        if from > to {
            return Err(Error::InvalidInput("the time range is empty".into()));
        }
        let (_, answer) = self
            .core
            .read(command::HISTORY, ANSWER, |_| Ok(history_question(from, to)))
            .await?;
        Ok(read_history(&answer)?
            .deals
            .into_iter()
            .map(Deal::from)
            .collect())
    }

    /// Replaces the list of symbols whose market depth is followed.
    ///
    /// The first state arrives only after a moment; see [`DepthState`]. Books of
    /// symbols that stay in the list start anew as well, unless
    /// [`Access::keep_depth`] is set.
    pub fn follow_depth<S: Into<String>>(&self, names: impl IntoIterator<Item = S>) {
        self.core.hub.wants.lock().unwrap().depth = names.into_iter().map(Into::into).collect();
        self.core.sync();
    }

    /// Market depth of a symbol, or `None` if it is not followed.
    pub fn depth(&self, name: &str) -> Option<Depth> {
        let refused = {
            let wants = self.core.hub.wants.lock().unwrap();
            if !wants.depth.iter().any(|wanted| wanted == name) {
                return None;
            }
            wants.depth_refused.contains(name)
        };
        if refused {
            return Some(Depth::empty(name, DepthState::Refused));
        }
        let Ok(session) = self.core.current() else {
            return Some(Depth::empty(name, DepthState::Unknown));
        };
        let depth = session
            .catalog()
            .named(name)
            .and_then(|instrument| session.view().depth(instrument));
        Some(depth.unwrap_or_else(|| Depth::empty(name, DepthState::Waiting)))
    }
}

fn history_question(from: i64, to: i64) -> Vec<u8> {
    let clamp = |time: i64| time.clamp(0, u32::MAX.into()) as u32;
    HistoryQuestion {
        from: clamp(from),
        to: clamp(to),
    }
    .write()
}

fn read_history(answer: &ServerFrame) -> Result<History> {
    let history = History::read(&answer.body)?;
    history.check()?;
    Ok(history)
}

fn terms_body(session: &Session, name: &str) -> Result<Vec<u8>> {
    let instrument = session
        .catalog()
        .named(name)
        .ok_or_else(|| Error::UnknownSymbol(name.to_string()))?;
    Ok(terms_question(instrument.number))
}

/// Keeps a symbol subscribed as long as it lives.
pub(crate) struct Need {
    core: Arc<Core>,
    name: String,
}

impl Drop for Need {
    fn drop(&mut self) {
        {
            let mut wants = self.core.hub.wants.lock().unwrap();
            if let Some(count) = wants.needed.get_mut(&self.name) {
                *count -= 1;
                if *count == 0 {
                    wants.needed.remove(&self.name);
                }
            }
        }
        self.core.sync();
    }
}

impl Core {
    fn close(&self) {
        // Before anything else, so that whoever wakes up sees the reason.
        self.phase.send_if_modified(|phase| {
            let open = !matches!(phase, Phase::Ended(_));
            if open {
                *phase = Phase::Ended(Error::Closed);
            }
            open
        });
        self.password.lock().unwrap().take();
        let _ = self.orders.send(Order::Close);
    }

    fn latest(&self) -> Option<Arc<Session>> {
        self.latest.lock().unwrap().clone()
    }

    fn sync(&self) {
        if let Ok(session) = self.current() {
            session.sync();
        }
    }

    pub(crate) fn need(self: &Arc<Self>, name: &str) -> Need {
        *self
            .hub
            .wants
            .lock()
            .unwrap()
            .needed
            .entry(name.to_string())
            .or_default() += 1;
        self.sync();
        Need {
            core: self.clone(),
            name: name.to_string(),
        }
    }

    /// The connection of this moment, without waiting for one.
    pub(crate) fn current(&self) -> Result<Arc<Session>> {
        match &*self.phase.borrow() {
            Phase::Online(session) if !session.has_ended() => Ok(session.clone()),
            Phase::Ended(error) => Err(error.clone()),
            _ => Err(no_connection()),
        }
    }

    /// Waits for a connection, at most until `deadline`.
    async fn online(&self, deadline: Option<Instant>) -> Result<Arc<Session>> {
        let mut phase = self.phase.subscribe();
        let usable = phase.wait_for(|phase| match phase {
            Phase::Online(session) => !session.has_ended(),
            Phase::Ended(_) => true,
            Phase::Down => false,
        });
        let found = match deadline {
            Some(deadline) => timeout_at(deadline, usable)
                .await
                .map_err(|_| no_connection())?,
            None => usable.await,
        };
        match found.as_deref() {
            Ok(Phase::Online(session)) => Ok(session.clone()),
            Ok(Phase::Ended(error)) => Err(error.clone()),
            _ => Err(Error::Closed),
        }
    }

    /// Asks a question that changes nothing. If the connection breaks, it is
    /// asked again on the next one.
    async fn read(
        &self,
        command: u16,
        limit: Duration,
        body: impl Fn(&Session) -> Result<Vec<u8>>,
    ) -> Result<(Arc<Session>, ServerFrame)> {
        let deadline = Instant::now() + RETURN;
        loop {
            let session = self.online(Some(deadline)).await?;
            match session.ask(command, body(&session)?, limit).await {
                Ok(frame) => return Ok((session, frame)),
                Err(Unanswered::TimedOut) => return Err(Error::NoAnswer),
                // The phase follows a moment later.
                Err(Unanswered::Lost) => {
                    session.ended().await;
                }
            }
        }
    }

    // Contract details.

    fn remembered_terms(&self, name: &str) -> Option<Result<Terms>> {
        let login = self.latest()?.id;
        let known = self.terms.lock().unwrap();
        let known = known.get(name).filter(|known| known.login == login)?;
        match &known.terms {
            Some(terms) => Some(Ok(terms.clone())),
            None if known.at.elapsed() < TERMS_PAUSE => Some(Err(unusable_terms())),
            None => None,
        }
    }

    fn keep_terms(&self, session: &Session, name: &str, answer: &ServerFrame) -> Result<Terms> {
        let terms = read_terms(&answer.body)
            .ok()
            .flatten()
            .filter(|record| record.symbol.as_str() == name)
            .map(Terms::from);
        let known = KnownTerms {
            login: session.id,
            at: Instant::now(),
            terms: terms.clone(),
        };
        self.terms.lock().unwrap().insert(name.to_string(), known);
        terms.ok_or_else(unusable_terms)
    }

    /// Contract details for an order, from this very connection.
    pub(crate) async fn terms_for_order(&self, session: &Session, name: &str) -> Result<Terms> {
        if let Some(terms) = self.remembered_terms(name) {
            return terms;
        }
        match session
            .ask(command::TERMS, terms_body(session, name)?, ANSWER)
            .await
        {
            Ok(answer) => self.keep_terms(session, name, &answer),
            Err(Unanswered::TimedOut) => Err(Error::NoAnswer),
            Err(Unanswered::Lost) => Err(self.current().err().unwrap_or_else(no_connection)),
        }
    }

    // Connecting.

    async fn connect(&self) -> std::result::Result<Arc<Session>, Failed> {
        let (addresses, remembered) = self.addresses().await?;
        let (mut failure, tried) = match self.connect_one_of(addresses).await {
            Ok(session) => return Ok(session),
            Err(failed) => failed,
        };
        // None could be reached. Perhaps they have changed.
        if let (Some(tried), true, Place::Directory(directory)) = (tried, remembered, &self.place) {
            directory.forget(&self.server.lock().unwrap().clone());
            let (addresses, _) = self.addresses().await?;
            let new: Vec<Address> = addresses
                .into_iter()
                .filter(|address| !tried.contains(address))
                .collect();
            if !new.is_empty() {
                match self.connect_one_of(new).await {
                    Ok(session) => return Ok(session),
                    Err((again, _)) => failure = again,
                }
            }
        }
        Err(failure)
    }

    /// Addresses to try, and whether they were only remembered.
    async fn addresses(&self) -> Result<(Vec<Address>, bool)> {
        let directory = match &self.place {
            Place::Fixed(address) => return Ok((vec![address.clone()], false)),
            Place::Directory(directory) => directory,
        };
        let name = self.server.lock().unwrap().clone();
        let (listed, remembered) = directory.find_remembered(&name).await?;
        let mut addresses: Vec<Address> = listed
            .addresses
            .iter()
            .filter_map(|text| Address::parse(text).ok())
            .collect();
        if addresses.is_empty() {
            return Err(Error::DirectoryUnavailable(
                "it lists no address for the server".into(),
            ));
        }
        *self.server.lock().unwrap() = listed.name;
        if let Some(last) = &*self.last_address.lock().unwrap() {
            // The one that worked before goes first.
            addresses.sort_by_key(|address| address != last);
        }
        Ok((addresses, remembered))
    }

    /// Tries one address after the other. The error comes with those tried if
    /// none could be reached, so that no login was sent.
    async fn connect_one_of(
        &self,
        addresses: Vec<Address>,
    ) -> std::result::Result<Arc<Session>, (Failed, Option<Vec<Address>>)> {
        let mut failure = no_connection();
        for address in &addresses {
            match self.reach(address).await {
                Ok((link, key)) => {
                    let session = self.log_in(link, key).await;
                    if session.is_ok() {
                        *self.last_address.lock().unwrap() = Some(address.clone());
                    }
                    return session.map_err(|failed| (failed, None));
                }
                Err(error @ Error::ConnectionFailed(_)) => failure = error,
                Err(error) => return Err((error.into(), None)),
            }
        }
        Err((failure.into(), Some(addresses)))
    }

    /// Connects and exchanges the key. The login has not been sent then.
    async fn reach(&self, address: &Address) -> Result<(Link, Key)> {
        let attempt = async {
            let mut link = self.dialer.dial(address).await?;
            let broken = || Error::ConnectionFailed("the key exchange failed".into());
            link.outgoing
                .send(key_question().seal(&self.key))
                .map_err(|_| broken())?;
            let packet = link.incoming.recv().await.ok_or_else(broken)?;
            let key = ServerFrame::open(&self.key, &packet)
                .and_then(|frame| read_key_answer(&frame))
                .map_err(|_| broken())?;
            Ok((link, key))
        };
        timeout(self.connect_limit, attempt)
            .await
            .map_err(|_| Error::ConnectionFailed("the server did not answer in time".into()))?
    }

    async fn log_in(&self, mut link: Link, key: Key) -> std::result::Result<Arc<Session>, Failed> {
        let packet = {
            let server = self.server.lock().unwrap().clone();
            let password = self.password.lock().unwrap();
            let password = password.as_ref().ok_or(Error::Closed)?;
            let body = LoginForm::build(self.account, password, &server)
                .map_err(|error| Error::InvalidInput(error.0))?;
            ClientFrame::new(command::LOGIN, body).seal(&key)
        };
        link.outgoing.send(packet).map_err(|_| Failed::Dropped)?;
        let answer = timeout(ANSWER, link.incoming.recv())
            .await
            .map_err(|_| Failed::Ignored)?
            .ok_or(Failed::Dropped)?;
        let answer = ServerFrame::open(&key, &answer).map_err(Error::from)?;
        let code = answer.code;
        self.hub.observe(|o| o.login_answer(answer.command, code));
        if answer.command != command::LOGIN {
            return Err(Error::LoginRefused.into());
        }
        if code != 0 {
            self.hub.observe(|o| o.unusual_code(command::LOGIN, code));
        }

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let session = Arc::new(Session::start(id, code, link, key, self.hub.clone()));
        let account = ask(&session, command::ACCOUNT).await;
        let account = account.and_then(|frame| Ok(AccountRecord::from_answer(&frame.body)?));
        if let Err(error) = account {
            return Err(match code {
                0 => error.into(),
                // Perhaps a wrong password, so it must not be sent again.
                _ => Error::LoginRefused.into(),
            });
        }
        let symbols =
            Symbols::read(&ask(&session, command::SYMBOLS).await?.body).map_err(Error::from)?;
        session.set_catalog(Catalog::new(
            symbols.into_iter().map(Instrument::from).collect(),
        ));
        session.sync();
        let list = ask(&session, command::OPEN_LIST).await?;
        self.hub.observe(|o| o.first_list(&list.body));
        let known = |name: &str| session.catalog().named(name).is_some();
        let list = OpenList::read(&list.body).and_then(|list| list.check(&known).map(|()| list));
        {
            let mut view = session.view();
            let closes = self.known_closes.lock().unwrap().clone();
            view.ledger.set_earlier_closes(closes);
            match list {
                Ok(list) => view.ledger.start(list, &self.known_stops.lock().unwrap()),
                // Prices and candles still work, so this does not end the login.
                Err(error) => view.ledger.distrust(&error.0),
            }
        }
        // Prices of the positions.
        session.sync();
        Ok(session)
    }

    fn go_online(&self, session: &Arc<Session>) {
        *self.latest.lock().unwrap() = Some(session.clone());
        self.phase.send_if_modified(|phase| {
            // Closing in the meantime wins.
            let open = !matches!(phase, Phase::Ended(_));
            if open {
                *phase = Phase::Online(session.clone());
            }
            open
        });
        // The wishes may have changed while connecting.
        session.sync();
    }

    /// Follows the connection and replaces it, until the client is closed.
    async fn keep_alive(
        self: Arc<Self>,
        mut session: Arc<Session>,
        mut orders: mpsc::UnboundedReceiver<Order>,
    ) {
        let mut pause = Duration::ZERO;
        loop {
            let since = Instant::now();
            let mut renewal = None;
            let mut on_request = false;
            let reason = loop {
                tokio::select! {
                    reason = session.ended() => break reason,
                    order = orders.recv() => match order {
                        Some(Order::Break) => {
                            on_request = true;
                            break "reconnecting on request".to_string();
                        }
                        Some(Order::Renew { id, turn, done }) => {
                            if id == session.id {
                                renewal = Some((turn, done));
                                break String::new();
                            }
                            // Replaced already.
                            drop(turn);
                            let _ = done.send(());
                        }
                        Some(Order::Close) | None => return self.stop(&session),
                    },
                }
            };
            if !self.stand_down(&session) {
                return self.stop(&session);
            }
            if renewal.is_none() {
                self.hub.report(Event::Lost { reason });
            }
            let quiet = renewal.is_some();
            // Ends the old login before the new one begins.
            session.disconnect().await;
            drop(session);

            // Only a connection that lasted starts the pauses anew.
            if since.elapsed() > self.longest_pause || quiet || on_request {
                pause = Duration::ZERO;
            }
            let mut told = !quiet;
            session = loop {
                let attempt = async {
                    sleep(pause).await;
                    self.connect().await
                };
                let result = tokio::select! {
                    result = attempt => result,
                    order = next_break_or_close(&mut orders) => match order {
                        Order::Close => {
                            self.phase.send_replace(Phase::Ended(Error::Closed));
                            return;
                        }
                        _ => { pause = Duration::ZERO; continue }
                    },
                };
                let error = match result {
                    Ok(session) => break session,
                    // This login worked before. A server that restarts hangs up
                    // or stays silent as well, so only an answer is final.
                    Err(failed) => Error::from(failed),
                };
                // The wait belongs to a real interruption now: orders must fail
                // at once instead of waiting for their turn.
                renewal = None;
                if !told {
                    self.hub.report(Event::Lost {
                        reason: error.to_string(),
                    });
                    told = true;
                }
                if matches!(
                    error,
                    Error::LoginRefused | Error::CertificateRefused(_) | Error::Closed
                ) {
                    return self.give_up(error);
                }
                pause = (pause * 2)
                    .max(Duration::from_secs(1))
                    .min(self.longest_pause);
            };
            self.go_online(&session);
            if told {
                pause = (pause * 2)
                    .max(Duration::from_secs(1))
                    .min(self.longest_pause);
            }
            if told {
                self.hub.report(Event::Back);
            } else {
                self.hub.report(Event::Replaced);
                self.hub.report(Event::AccountChanged);
            }
            self.hub.changed.send_modify(|tick| *tick += 1);
            if let Some((turn, done)) = renewal {
                drop(turn);
                let _ = done.send(());
            }
        }
    }

    /// Marks the connection as gone and keeps what the next login needs.
    /// Returns false if the client was closed.
    fn stand_down(&self, session: &Session) -> bool {
        {
            let view = session.view();
            if view.ledger.has_started() {
                *self.known_stops.lock().unwrap() = view.ledger.stops();
            }
        }
        if session.has_ended() {
            self.hub.wants.lock().unwrap().blame_depth(self.depth_blame);
        }
        self.phase.send_if_modified(|phase| {
            let open = !matches!(phase, Phase::Ended(_));
            if open {
                *phase = Phase::Down;
            }
            open
        })
    }

    fn stop(&self, session: &Session) {
        self.password.lock().unwrap().take();
        session.hang_up();
    }

    fn give_up(&self, error: Error) {
        self.password.lock().unwrap().take();
        let open = self.phase.send_if_modified(|phase| {
            let open = !matches!(phase, Phase::Ended(_));
            if open {
                *phase = Phase::Ended(error.clone());
            }
            open
        });
        if open {
            self.hub.report(Event::GaveUp { reason: error });
        }
    }

    // Knowing the true positions.

    /// Makes sure that the positions are right. Callers at the same time share
    /// one comparison, as long as it began after they asked.
    async fn certain(&self) -> Result<Holdings> {
        let asked = self.checks_begun.load(Ordering::SeqCst);
        let mut last = self.last_check.lock().await;
        if last.0 > asked {
            return last.1.clone();
        }
        let number = self.checks_begun.fetch_add(1, Ordering::SeqCst) + 1;
        let result = self.compare_or_renew().await;
        *last = (number, result.clone());
        result
    }

    async fn compare_or_renew(&self) -> Result<Holdings> {
        let deadline = Instant::now() + RETURN;
        let mut renewed = false;
        loop {
            let session = self.online(Some(deadline)).await?;
            let why = match self.compare_for_a_while(&session).await {
                Ok(holdings) => {
                    self.renewals.lock().unwrap().helped();
                    return Ok(holdings);
                }
                Err(None) => {
                    session.ended().await;
                    continue;
                }
                Err(Some(why)) => why,
            };
            self.hub.observe(|o| o.not_certain(&why));
            let suspected = session.view().ledger.is_suspected();
            if renewed || !self.renewals.lock().unwrap().allow(suspected) {
                return Err(Error::NotCertain(why));
            }
            renewed = true;
            // Waits for an order that is under way, and keeps new ones out.
            let turn = self.turn.clone().lock_owned().await;
            let (done, finished) = oneshot::channel();
            let order = Order::Renew {
                id: session.id,
                turn,
                done,
            };
            self.orders.send(order).map_err(|_| Error::Closed)?;
            // An error means that the connection has to be waited for.
            let _ = finished.await;
        }
    }

    /// A difference may still be on its way, so it is looked at again for a
    /// moment. `Err(None)` means that the connection broke.
    async fn compare_for_a_while(
        &self,
        session: &Session,
    ) -> std::result::Result<Holdings, Option<String>> {
        let mut changed = self.hub.changed.subscribe();
        let until = Instant::now() + ON_ITS_WAY;
        loop {
            changed.borrow_and_update();
            if let Some(why) = {
                let ledger = &session.view().ledger;
                ledger
                    .is_distrusted()
                    .then(|| ledger.uncertainty())
                    .flatten()
            } {
                return Err(Some(why));
            }
            let why = match self.compare(session).await {
                Ok(Ok(holdings)) => return Ok(holdings),
                Ok(Err(why)) => why,
                Err(Unanswered::Lost) => return Err(None),
                Err(Unanswered::TimedOut) => {
                    return Err(Some("the server did not answer in time".into()));
                }
            };
            if Instant::now() >= until {
                return Err(Some(why));
            }
            let again = Duration::from_millis(250);
            let _ = timeout_at(until.min(Instant::now() + again), changed.changed()).await;
        }
    }

    /// Asks for history and list and compares both with the ledger. The inner
    /// error names a difference.
    async fn compare(
        &self,
        session: &Session,
    ) -> std::result::Result<std::result::Result<Holdings, String>, Unanswered> {
        let now = unix_ms() / 1000;
        let suspicions = session.view().ledger.suspicions();
        // Every open position is known or was opened after the login.
        let login = session.started;
        let oldest = session
            .view()
            .ledger
            .oldest()
            .map_or(login, |oldest| oldest.min(login));
        // The clock of the server can differ from UTC by most of a day.
        let question = history_question(oldest - 2 * DAY, now + DAY);
        let history = session.ask(command::HISTORY, question, ANSWER).await?;
        let list = session.ask(command::OPEN_LIST, Vec::new(), ANSWER).await?;

        let known = |name: &str| session.catalog().named(name).is_some();
        let history = match read_history(&history) {
            Ok(history) => history,
            Err(error) => return Ok(Err(error.to_string())),
        };
        let list = OpenList::read(&list.body).and_then(|list| list.check(&known).map(|()| list));
        let list = match list {
            Ok(list) => list,
            Err(error) => return Ok(Err(error.0)),
        };
        *self.known_closes.lock().unwrap() = history
            .deals
            .iter()
            .filter(|deal| deal.closes())
            .map(|deal| deal.ticket)
            .collect();
        let mut view = session.view();
        let mode = view.account.as_ref().map(|account| account.margin_mode);
        let hedging = mode == Some(MarginMode::Hedging);
        let same = view.ledger.compare(hedging, &history, &list);
        let same = same.and_then(|()| view.ledger.clear(suspicions));
        Ok(same.map(|()| view.holdings(session.catalog())))
    }
}

fn unusable_terms() -> Error {
    Error::UnexpectedAnswer("the contract details are not usable".into())
}

/// Asks something while a login is loading.
async fn ask(session: &Session, command: u16) -> Result<ServerFrame> {
    session
        .ask(command, Vec::new(), ANSWER)
        .await
        .map_err(|reason| match reason {
            Unanswered::Lost => {
                Error::ConnectionFailed("the connection broke while loading".into())
            }
            Unanswered::TimedOut => Error::NoAnswer,
        })
}

/// While connecting, only these two matter. A renewal is under way anyway.
async fn next_break_or_close(orders: &mut mpsc::UnboundedReceiver<Order>) -> Order {
    loop {
        match orders.recv().await {
            Some(Order::Renew { .. }) => {}
            Some(order) => return order,
            None => return Order::Close,
        }
    }
}
