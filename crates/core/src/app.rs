use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lumenview_api as api;
use lumenview_archive::Archive;
use serde::Serialize;
use tokio::sync::{Notify, broadcast};
use tokio::time::{MissedTickBehavior, interval, sleep, timeout};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::candles::{Bar, CLOCK_HEADROOM, Forming, Source, Tick, history};
use crate::clock::{self, Clock};
use crate::connection::Connection;
use crate::depth::Depths;
use crate::diagnosis;
use crate::dotenv::EnvLogin;
use crate::error::{CertificateNotice, Error, Result};
use crate::ids::AccountKey;
use crate::journal::Journal;
use crate::mt5::{self, CertificateFacts, Client, Directory, Heard, Place, Roots, Timeframe};
use crate::portfolio::{Checking, Portfolio};
use crate::pulse::Beat;
use crate::store::{Remembered, Settings, Store, Trusted, create_dir, server_key};
use crate::stream::{Mailbox, Quote, Stream};
use crate::trading::{Gate, Stops};

const LOGIN_LIMIT: Duration = Duration::from_secs(60);
/// How long a logout waits for orders that are on their way.
const LEAVE_LIMIT: Duration = Duration::from_secs(5);
const MAX_WATCHLIST: usize = 200;
/// Symbols that are only recorded.
const MAX_RECORDED: usize = 50;
const CLOCK_EVERY_MS: i64 = 60_000;
const DEFAULT_WATCHLIST: [&str; 8] = ["EURUSD", "GBPUSD", "USDJPY", "XAUUSD", "US500", "NAS100", "GER40", "BTCUSD"];
const STALE_AFTER_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    LoggedOut,
    Connecting,
    Online,
    Reconnecting,
    /// Reconnecting was given up.
    Failed,
}

/// An account in the list to choose from. The number stays in the program.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KnownAccount {
    /// The same as in the rest of the interface.
    pub id: String,
    pub server: String,
    /// The last digits of the number.
    pub ending: String,
}

/// The connection as shown to the user.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub phase: Phase,
    pub server: String,
    /// Unix milliseconds of the last change of the phase.
    pub since: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<&'static str>,
    pub simulation: bool,
    /// How many seconds the server's clock is ahead of UTC, measured from
    /// live ticks.
    pub clock_offset: Option<i64>,
    /// The login data came from the environment or `.env`.
    pub from_env: bool,
    /// Waits for confirmation, only for such a login: nobody else could show
    /// it to the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<CertificateNotice>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SymbolInfo {
    pub name: Arc<str>,
    pub description: String,
    pub path: String,
    pub digits: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Broker {
    pub company: String,
    pub servers: Vec<String>,
}

/// The only server there is when the program runs with invented prices.
#[derive(Debug, Clone)]
pub struct Simulator {
    pub server: String,
    pub address: String,
}

/// The usual [`Options::keep_depth`]. Whole books were seen about every 31 s.
pub const KEEP_DEPTH: Duration = Duration::from_secs(40);

/// The default is a program that remembers nothing.
#[derive(Clone)]
pub struct Options {
    pub config_dir: Option<PathBuf>,
    pub simulator: Option<Simulator>,
    /// Another file than the usual ones for the connection parameters, for tests.
    pub connection: Option<PathBuf>,
    pub roots: Roots,
    /// How often candles are compared with the server.
    pub sync_interval: Duration,
    /// How long all ticks must agree that the server's clock went back.
    pub clock_settle: Duration,
    /// How soon after asking for order books a broken connection counts as
    /// their fault. `None`: as the client has it.
    pub depth_risk: Option<Duration>,
    /// How long the server goes on telling an order book that nobody looks at
    /// any more. Every new list makes all books unknown until they are told
    /// again as a whole. So while others are looked at, such a book only leaves
    /// together with the next change, if it rested for so long. Zero: at once.
    pub depth_rest: Duration,
    /// Shows the other books on while the list changes, but for so long at most
    /// without a whole one. Measured with one broker, which goes on. If
    /// a server leaves something out, a book is wrong until it is told as a whole
    /// again, about 31 s, and so is its past. That happens once in a login: from
    /// then on every new list makes all books unknown, as without this option.
    pub keep_depth: Option<Duration>,
    /// Gets the diagnosis instead of the file in `config_dir`.
    pub diagnosis: Option<diagnosis::Sink>,
    /// Only for measuring. The program itself keeps no raw data.
    pub unreadable: Option<diagnosis::RawSink>,
    /// Gets every message about order books, also only for measuring.
    pub raw_depth: Option<diagnosis::RawSink>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            config_dir: None,
            simulator: None,
            connection: None,
            roots: Roots::default(),
            sync_interval: Duration::from_secs(10),
            clock_settle: Duration::from_secs(60),
            depth_risk: None,
            depth_rest: Duration::from_secs(60),
            keep_depth: Some(KEEP_DEPTH),
            diagnosis: None,
            unreadable: None,
            raw_depth: None,
        }
    }
}

#[derive(Clone)]
struct Credentials {
    server: String,
    login: u64,
    password: Zeroizing<String>,
}

pub(crate) type ChartKey = (Arc<str>, Timeframe);

/// One followed chart, shared by everybody who shows it.
struct Chart {
    forming: Forming,
    sync: Arc<Notify>,
    streams: HashSet<u64>,
    watchers: usize,
    _cancel: tokio_util::sync::DropGuard,
}

/// Lets a session send again that did not end after all.
struct Leaving {
    app: Weak<Inner>,
    session: u64,
}

impl Drop for Leaving {
    fn drop(&mut self) {
        let Some(app) = self.app.upgrade().map(App) else { return };
        if let Some(s) = app.shared().session.as_mut().filter(|s| s.id == self.session) {
            s.leaving = false;
        }
    }
}

/// One login. It is replaced as a whole.
pub(crate) struct Session {
    pub id: u64,
    pub client: Client,
    pub account_id: String,
    /// The name of server and account in the archive.
    pub source: Arc<str>,
    /// When the archive last heard of the clock, in milliseconds.
    clock_told: i64,
    pub events: broadcast::Sender<api::Event>,
    quotes: HashMap<Arc<str>, Quote>,
    pub beat: Beat,
    clock: Clock,
    charts: HashMap<ChartKey, Chart>,
    /// Symbols wanted by [`api::Core::watch`], with the number of watchers.
    watched: HashMap<Arc<str>, usize>,
    pub depths: Depths,
    /// Symbols of the open positions, and those that convert currencies.
    pub held: BTreeSet<Arc<str>>,
    pub converters: BTreeSet<Arc<str>>,
    pub portfolio: Option<Portfolio>,
    /// Asks for reading the account again.
    pub refresh: Arc<Notify>,
    /// Tickets with a change that is not settled yet.
    pub busy: HashSet<u64>,
    /// The user is about to log out, so nothing new may be sent.
    pub leaving: bool,
    /// Positions that the server confirmed to us and did not list yet.
    pub expected: Vec<Checking>,
    /// Stop loss and take profit as last confirmed to this program, by ticket.
    pub stops: HashMap<u64, Stops>,
    pub cancel: CancellationToken,
}

pub(crate) struct Shared {
    pub state: State,
    pub session: Option<Session>,
    /// Shown to the user, may be confirmed.
    pending: Option<CertificateNotice>,
    /// From the environment, until the user decides on the certificate.
    held: Option<Credentials>,
    streams: HashMap<u64, Arc<Mailbox>>,
    last_id: u64,
    clock_settle: Duration,
}

pub(crate) struct Inner {
    pub(crate) options: Options,
    store: Store,
    pub journal: Journal,
    pub archive: Archive,
    /// Held from the check for unclear orders to the answer of the new one.
    pub placing: api::Queue,
    /// Asked before every new order.
    pub gate: OnceLock<Arc<dyn Gate>>,
    pub diagnosis: Option<diagnosis::Sink>,
    key: AccountKey,
    /// Remembers what it found, as long as the parameters stay the same.
    directory: Mutex<Option<(Connection, Directory)>>,
    shared: Mutex<Shared>,
    /// Held as long as the program runs.
    _lock: Option<File>,
}

/// The running application. Clones share it.
#[derive(Clone)]
pub struct App(pub(crate) Arc<Inner>);

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Two programs would log in twice and write the same files.
fn only_one(dir: &Path) -> Result<File> {
    create_dir(dir)?;
    let file = File::create(dir.join("lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Error::Running),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

impl App {
    pub fn new(options: Options) -> Result<Self> {
        let dir = options.config_dir.as_deref();
        let lock = dir.map(only_one).transpose()?;
        let store = Store::open(dir)?;
        let key = dir.map_or_else(|| Ok(AccountKey::temporary()), AccountKey::open)?;
        let journal = Journal::open(dir)?;
        let archive = Archive::open(dir.map(|d| d.join("archive")).as_deref());
        let diagnosis = options.diagnosis.clone().or_else(|| dir.map(diagnosis::file));
        let state = State {
            phase: Phase::LoggedOut,
            server: String::new(),
            since: now_ms(),
            error: None,
            simulation: options.simulator.is_some(),
            clock_offset: None,
            from_env: false,
            certificate: None,
        };
        let clock_settle = options.clock_settle;
        let shared = Shared {
            state,
            session: None,
            pending: None,
            held: None,
            streams: HashMap::new(),
            last_id: 0,
            clock_settle,
        };
        Ok(Self(Arc::new(Inner {
            options,
            store,
            journal,
            archive,
            placing: api::Queue::default(),
            gate: OnceLock::new(),
            diagnosis,
            key,
            directory: Mutex::default(),
            shared: Mutex::new(shared),
            _lock: lock,
        })))
    }

    /// Every new order has to pass `gate` from now on. To be set once, before
    /// the first login.
    pub fn set_gate(&self, gate: Arc<dyn Gate>) {
        assert!(self.0.gate.set(gate).is_ok(), "there is a gate already");
    }

    pub(crate) fn shared(&self) -> MutexGuard<'_, Shared> {
        self.0.shared.lock().unwrap()
    }

    /// Reads the file every time, so that nobody has to restart the program after
    /// filling it in.
    fn directory(&self) -> Result<(Connection, Directory)> {
        let now = self.0.options.connection.as_deref().map_or_else(Connection::load, Connection::from)?;
        let mut kept = self.0.directory.lock().unwrap();
        if let Some(same) = kept.as_ref().filter(|(connection, _)| *connection == now) {
            return Ok(same.clone());
        }
        let directory = now.directory()?;
        Ok(kept.insert((now, directory)).clone())
    }

    /// Finds brokers and their server names.
    pub async fn search(&self, query: &str) -> Result<Vec<Broker>> {
        let query = query.trim();
        if !(2..=100).contains(&query.len()) {
            return Err(Error::Input);
        }
        if let Some(sim) = &self.0.options.simulator {
            let found = sim.server.to_lowercase().contains(&query.to_lowercase());
            let broker = Broker { company: "Simulation (erfundene Kurse)".into(), servers: vec![sim.server.clone()] };
            return Ok(if found { vec![broker] } else { vec![] });
        }
        let found = self.directory()?.1.search(query).await?;
        let names = |b: mt5::Company| b.servers.into_iter().map(|s| s.name).collect();
        Ok(found.into_iter().map(|mut b| Broker { company: std::mem::take(&mut b.name), servers: names(b) }).collect())
    }

    /// Connects to a server. The password stays in memory only, for
    /// reconnecting. [`Error::Certificate`] comes before it is sent. The login
    /// goes on even if the caller gives up.
    pub async fn login(&self, server: &str, login: u64, password: Zeroizing<String>) -> Result<()> {
        self.start_login(Credentials { server: server.trim().into(), login, password }, false).await
    }

    /// The accounts that the user wanted to keep, the latest first.
    pub fn known_accounts(&self) -> Vec<KnownAccount> {
        let shown = |a: Remembered| {
            let number = a.login.to_string();
            // Of a short number half is enough to tell it apart.
            let ending = number[number.len() - (number.len() / 2).min(4)..].to_owned();
            KnownAccount { id: self.0.key.account_id(&a.server, a.login), server: a.server, ending }
        };
        self.0.store.accounts().into_iter().map(shown).collect()
    }

    /// For [`App::known_accounts`]. Only server and number, never the password.
    pub fn remember_account(&self, server: &str, login: u64) -> Result<()> {
        let id = self.0.key.account_id(server, login);
        let new = Remembered { server: server.trim().into(), login };
        Ok(self.0.store.set_accounts(|all| {
            all.retain(|a| self.0.key.account_id(&a.server, a.login) != id);
            all.insert(0, new);
        })?)
    }

    pub fn forget_account(&self, id: &str) -> Result<()> {
        Ok(self.0.store.set_accounts(|all| all.retain(|a| self.0.key.account_id(&a.server, a.login) != id))?)
    }

    pub async fn login_known(&self, id: &str, password: Zeroizing<String>) -> Result<()> {
        let known = self.0.store.accounts().into_iter().find(|a| self.0.key.account_id(&a.server, a.login) == id);
        let Remembered { server, login } = known.ok_or(Error::Input)?;
        self.login(&server, login, password).await?;
        // It moves to the front. Without that it would only be further down.
        let _ = self.remember_account(&server, login);
        Ok(())
    }

    /// The one automatic attempt of this start. Failures are in the state.
    pub fn login_from_env(&self, env: EnvLogin) {
        if let EnvLogin { server: Some(server), login: Some(login), password: Some(password), .. } = env {
            let app = self.clone();
            tokio::spawn(async move { app.start_login(Credentials { server, login, password }, true).await });
        }
    }

    /// Repeats that attempt after the user confirmed the certificate.
    pub async fn resume_env_login(&self) -> Result<()> {
        let held = self.shared().held.take().ok_or(Error::Input)?;
        self.start_login(held, true).await
    }

    async fn start_login(&self, c: Credentials, from_env: bool) -> Result<()> {
        if c.server.is_empty() || c.login == 0 || c.password.is_empty() {
            return Err(Error::Input);
        }
        {
            let mut shared = self.shared();
            if shared.session.is_some() || shared.state.phase == Phase::Connecting {
                return Err(Error::Busy);
            }
            shared.pending = None;
            shared.held = None;
            shared.state.server = c.server.clone();
            shared.state.clock_offset = None;
            shared.state.from_env = from_env;
            shared.set_phase(Phase::Connecting, None);
        }
        let app = self.clone();
        tokio::spawn(async move { app.run_login(c, from_env).await }).await.unwrap_or(Err(Error::LoggedOut))
    }

    async fn run_login(&self, c: Credentials, from_env: bool) -> Result<()> {
        let id = {
            let mut shared = self.shared();
            shared.next_id()
        };
        let target = match &self.0.options.simulator {
            Some(sim) => {
                mt5::Address::parse(&sim.address).map(|a| (Place::Fixed(a), mt5::SIMULATOR_KEY)).map_err(Error::from)
            }
            None => self.directory().map(|(connection, directory)| (Place::Directory(directory), connection.key())),
        };
        let (place, key) = match target {
            Ok(target) => target,
            Err(e) => {
                self.shared().set_phase(Phase::LoggedOut, Some(e.code()));
                return Err(e);
            }
        };
        let weak = Arc::downgrade(&self.0);
        let server = c.server.clone();
        let verify =
            Arc::new(move |cert: &CertificateFacts| weak.upgrade().is_some_and(|i| App(i).verify(&server, cert)));
        let held = from_env.then(|| c.clone());
        let raw = self.0.options.unreadable.clone();
        let raw_depth = self.0.options.raw_depth.clone();
        let sink = self.0.diagnosis.clone();
        let weak = Arc::downgrade(&self.0);
        let connect = async {
            let mut access = mt5::Access::new(c.server.clone(), c.login, c.password, place, key, verify);
            access.roots = self.0.options.roots.clone();
            if self.0.options.simulator.is_some() {
                // Nobody locks an account here, however often it logs in.
                access.longest_pause = Duration::from_secs(2);
            }
            access.depth_blame = self.0.options.depth_risk.unwrap_or(access.depth_blame);
            if let Some(sink) = sink {
                access.observer = Some(Arc::new(mt5::Ear(move |what: Heard<'_>| {
                    if let (Some(raw), Heard::Pushed(mt5::wire::command::DEPTH, body)) = (&raw_depth, &what) {
                        raw(body);
                    }
                    diagnosis::heard(&sink, raw.as_ref(), &what);
                })));
            }
            let listener = move |event| {
                if let Some(inner) = Weak::upgrade(&weak) {
                    App(inner).on_event(id, event);
                }
            };
            Client::open(access, self.0.options.keep_depth, listener).await
        };
        let result = timeout(LOGIN_LIMIT, connect).await.unwrap_or(Err(mt5::Error::NoAnswer));

        let mut shared = self.shared();
        let client = match result {
            Ok(client) => client,
            Err(mt5::Error::CertificateRefused(cert)) => {
                let notice = self.notice(&c.server, *cert);
                shared.pending = Some(notice.clone());
                shared.held = held;
                shared.state.certificate = from_env.then(|| notice.clone());
                shared.set_phase(Phase::LoggedOut, Some("certificate"));
                return Err(Error::Certificate(Box::new(notice)));
            }
            Err(e) => {
                let e = Error::from(e);
                shared.set_phase(Phase::LoggedOut, Some(e.code()));
                return Err(e);
            }
        };
        // It may already have broken again. The client is working on it then
        // and will report its success.
        let phase = if client.is_connected() { Phase::Online } else { Phase::Reconnecting };
        let account_id = self.0.key.account_id(&c.server, c.login);
        let source: Arc<str> = source(&c.server, &account_id).into();
        // Nobody listened since the last time.
        self.0.archive.interrupt(&source);
        // Executed orders whose position was not listed last time.
        let expected = self.0.journal.awaited(&account_id).into_iter().filter_map(Checking::awaited).collect();
        shared.session = Some(Session {
            id,
            account_id,
            source,
            clock_told: 0,
            client,
            events: broadcast::channel(4096).0,
            quotes: HashMap::new(),
            beat: Beat::default(),
            clock: Clock::default(),
            charts: HashMap::new(),
            watched: HashMap::new(),
            depths: Depths::default(),
            held: BTreeSet::new(),
            converters: BTreeSet::new(),
            portfolio: None,
            refresh: Arc::default(),
            busy: HashSet::new(),
            leaving: false,
            expected,
            stops: HashMap::new(),
            cancel: CancellationToken::new(),
        });
        shared.set_phase(phase, None);
        if let Some(s) = &shared.session {
            let work = self.clone().follow_account(id, s.client.clone());
            tokio::spawn(s.cancel.clone().run_until_cancelled_owned(work));
            tokio::spawn(s.cancel.clone().run_until_cancelled_owned(self.clone().follow_answers(id, s.client.clone())));
            s.refresh.notify_one();
            // Perhaps the program ended while an order was on its way.
            let open = self.0.journal.unclear(&s.account_id);
            if !open.is_empty() {
                let app = self.clone();
                tokio::spawn(async move { app.look_for(id, open) });
            }
        }
        let _ = self.0.store.update(|s| s.server = c.server);
        self.resubscribe(&shared);
        // The windows want the same as before.
        self.follow_depths(&mut shared);
        Ok(())
    }

    /// Accepts a certificate that is valid for the address, or that the user
    /// confirmed for this server.
    fn verify(&self, server: &str, cert: &CertificateFacts) -> bool {
        let known = self.0.store.trusted(server);
        if cert.trusted {
            return known.public || self.0.store.trust(server, Trusted { public: true, ..known }).is_ok();
        }
        !known.sha256.is_empty() && known.sha256 == cert.fingerprint
    }

    fn notice(&self, server: &str, cert: CertificateFacts) -> CertificateNotice {
        let known = self.0.store.trusted(server);
        CertificateNotice {
            server: server.into(),
            address: cert.address,
            sha256: cert.fingerprint,
            subject: cert.subject,
            issuer: cert.issuer,
            not_after: cert.valid_until,
            valid_for: Some(cert.other_names).filter(|names| !names.is_empty()),
            changed: known.public || !known.sha256.is_empty(),
        }
    }

    /// Confirms the certificate that the last login reported.
    pub fn trust(&self, server: &str, sha256: &str) -> Result<()> {
        let mut shared = self.shared();
        let shown = shared.pending.take().is_some_and(|p| p.server == server && p.sha256 == sha256);
        if !shown {
            return Err(Error::Input);
        }
        shared.state.certificate = None;
        Ok(self.0.store.trust(server, Trusted { sha256: sha256.into(), public: false })?)
    }

    /// Like [`App::logout`], but first waits for orders and changes that are
    /// on their way, whoever sent them: without the connection nobody would
    /// hear what became of them. [`Error::Busy`] if that takes too long, or if
    /// the outcome of one stays unknown. The session goes on then.
    pub async fn leave(&self) -> Result<()> {
        let (id, account) = {
            let mut shared = self.shared();
            match shared.session.as_mut() {
                None => (0, String::new()),
                Some(s) if s.leaving => return Err(Error::Busy),
                Some(s) => {
                    s.leaving = true;
                    (s.id, s.account_id.clone())
                }
            }
        };
        // Also if the caller gives up.
        let _stays = Leaving { app: Arc::downgrade(&self.0), session: id };
        let unclear = self.0.journal.unclear(&account).len();
        let settled = || {
            let changes = self.shared().session.as_ref().is_some_and(|s| s.id == id && !s.busy.is_empty());
            !changes && self.0.journal.under_way(&account).is_empty()
        };
        let start = tokio::time::Instant::now();
        while !settled() {
            if start.elapsed() > LEAVE_LIMIT {
                return Err(Error::Busy);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if self.0.journal.unclear(&account).len() > unclear {
            return Err(Error::Busy);
        }
        self.logout();
        Ok(())
    }

    /// Ends the session at once and forgets the password.
    pub fn logout(&self) {
        let mut shared = self.shared();
        shared.held = None;
        shared.pending = None;
        if shared.state.phase == Phase::Connecting {
            return;
        }
        let session = shared.session.take();
        if session.is_none() && !shared.state.from_env {
            return;
        }
        shared.state.clock_offset = None;
        shared.state.from_env = false;
        shared.state.certificate = None;
        shared.set_phase(Phase::LoggedOut, None);
        drop(shared);
        if let Some(s) = session {
            let _ = s.events.send(api::Event::Connection(api::ConnectionState::Disconnected));
            s.cancel.cancel();
            s.client.close();
            // Often the program ends right after it.
            let archive = self.0.archive.clone();
            // The disk may take its time. What does not run any more at the end of the program is written when the
            // last clone goes.
            match tokio::runtime::Handle::try_current() {
                Ok(runtime) => drop(runtime.spawn_blocking(move || archive.flush())),
                Err(_) => archive.flush(),
            }
        }
    }

    /// Writes what was recorded and is not on the disk yet. It also waits for
    /// others who are writing.
    pub fn write_records(&self) {
        self.0.archive.flush();
    }

    /// Replaces the connection of this session.
    pub fn reconnect(&self) -> Result<()> {
        self.client()?.drop_connection();
        Ok(())
    }

    pub(crate) fn client(&self) -> Result<Client> {
        self.shared().session.as_ref().map(|s| s.client.clone()).ok_or(Error::LoggedOut)
    }

    pub fn state(&self) -> State {
        self.shared().state.clone()
    }

    pub fn settings(&self) -> Settings {
        self.0.store.settings()
    }

    pub fn is_simulation(&self) -> bool {
        self.0.options.simulator.is_some()
    }

    /// Where the program keeps its files, `None` if it remembers nothing.
    pub fn config_dir(&self) -> Option<PathBuf> {
        self.0.options.config_dir.clone()
    }

    /// Not part of the settings, because they can be large.
    pub fn layouts(&self) -> Option<serde_json::Value> {
        self.0.store.layouts()
    }

    pub fn set_layouts(&self, value: Option<serde_json::Value>) -> Result<()> {
        Ok(self.0.store.set_layouts(value)?)
    }

    pub fn set_pine(&self, value: Option<serde_json::Value>) -> Result<()> {
        Ok(self.0.store.update(|s| s.pine = value)?)
    }

    pub fn set_appearance(&self, value: Option<serde_json::Value>) -> Result<()> {
        Ok(self.0.store.update(|s| s.appearance = value)?)
    }

    /// Whether lines that the user moved on this account are sent at once.
    pub fn set_without_confirmation(&self, account: &str, without: bool) -> Result<()> {
        Ok(self.0.store.set_without_confirmation(account, without)?)
    }

    pub fn set_analysis(&self, value: Option<serde_json::Value>) -> Result<()> {
        Ok(self.0.store.update(|s| s.analysis = value)?)
    }

    /// All symbols of the broker by name.
    pub fn symbols(&self) -> Result<Vec<SymbolInfo>> {
        let symbols = self.client()?.symbols();
        let info = |s: &mt5::Symbol| SymbolInfo {
            name: s.name.clone(),
            description: s.description.to_string(),
            path: s.path.to_string(),
            digits: s.digits,
        };
        let mut out: Vec<_> = symbols.iter().map(info).collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// The remembered symbols of the current server that the broker knows, or
    /// a small default.
    pub fn watchlist(&self) -> Result<Vec<String>> {
        self.client().map(|c| self.known_watchlist(&c))
    }

    fn known_watchlist(&self, client: &Client) -> Vec<String> {
        let mut saved = self.0.store.settings().watchlist;
        let names = saved
            .remove(&server_key(&client.server()))
            .map_or_else(|| DEFAULT_WATCHLIST.map(String::from).to_vec(), Option::unwrap_or_default);
        names.into_iter().filter(|n| client.symbol(n).is_some()).collect()
    }

    /// All lists of the current server as the user interface stored them.
    pub fn watchlists(&self) -> Result<Option<serde_json::Value>> {
        let client = self.client()?;
        Ok(self.0.store.settings().watchlists.remove(&server_key(&client.server())))
    }

    pub fn set_watchlist(&self, names: Vec<String>) -> Result<()> {
        self.set_watchlists(names, None)
    }

    /// `names` are the symbols of the list that is shown. `all` stays as it is if missing.
    pub fn set_watchlists(&self, names: Vec<String>, all: Option<serde_json::Value>) -> Result<()> {
        let client = self.client()?;
        let unique: HashSet<_> = names.iter().collect();
        if names.len() > MAX_WATCHLIST || unique.len() < names.len() || names.iter().any(|n| client.symbol(n).is_none())
        {
            return Err(Error::Input);
        }
        self.0.store.update(|s| {
            let server = server_key(&client.server());
            s.watchlist.insert(server.clone(), Some(names));
            if let Some(all) = all {
                s.watchlists.insert(server, all);
            }
        })?;
        self.resubscribe(&self.shared());
        Ok(())
    }

    /// Sends the symbols that anybody needs. The caller holds the lock, which
    /// keeps the sets in order.
    pub(crate) fn resubscribe(&self, shared: &Shared) {
        let Some(s) = &shared.session else { return };
        let wanted = self.wanted(s);
        self.0.archive.follow(&s.source, |symbol| wanted.contains(symbol));
        s.client.subscribe(&wanted);
    }

    /// The symbols whose prices come.
    pub(crate) fn wanted(&self, s: &Session) -> BTreeSet<Arc<str>> {
        let mut wanted: BTreeSet<Arc<str>> = self.known_watchlist(&s.client).into_iter().map(Arc::from).collect();
        wanted.extend(s.charts.keys().map(|(symbol, _)| symbol.clone()));
        wanted.extend(s.watched.keys().chain(s.depths.asked()).cloned());
        wanted.extend(s.held.iter().chain(&s.converters).cloned());
        // What the user wants recorded although nothing shows it.
        let extra = self.0.archive.chosen(&s.source).into_iter().filter(|(_, on)| *on);
        wanted.extend(extra.take(MAX_RECORDED).filter_map(|(name, _)| s.client.symbol(&name)).map(|s| s.name));
        wanted
    }

    /// See [`history`].
    pub async fn history(&self, symbol: &str, tf: Timeframe, before: i64, count: i64) -> Result<Vec<Bar>> {
        let client = self.client()?;
        if client.symbol(symbol).is_none() {
            return Err(Error::Input);
        }
        Ok(self.bars(&client, symbol, tf, before, count).await?)
    }

    /// What the server has. Beyond its oldest candle go those that the archive kept.
    pub(crate) async fn bars(
        &self,
        client: &Client,
        symbol: &str,
        tf: Timeframe,
        before: i64,
        count: i64,
    ) -> mt5::Result<Vec<Bar>> {
        let asked = Asked { app: self, client, symbol, tf };
        let bars = history(&asked, tf, before, count, now_ms() / 1000).await?;
        let Some((source, _)) = self.source(client).filter(|_| bars.is_empty() && before > 0) else { return Ok(bars) };
        let (archive, symbol, count) = (self.0.archive.clone(), symbol.to_owned(), count.clamp(1, 5000) as usize);
        let read = move || archive.candles_before(&source, &symbol, crate::api::timeframe(tf), before * 1000, count);
        let kept = tokio::task::spawn_blocking(read).await.ok().and_then(std::io::Result::ok).unwrap_or_default();
        Ok(kept.into_iter().map(kept_bar).collect())
    }

    /// The archive's name for the session of this client, and the earliest time that it can be on its clock.
    pub(crate) fn source(&self, client: &Client) -> Option<(Arc<str>, i64)> {
        let shared = self.shared();
        let s = shared.session.as_ref().filter(|s| s.client.is_same(client))?;
        Some((s.source.clone(), now_ms() / 1000 + shared.state.clock_offset.unwrap_or(-clock::MAX_OFFSET)))
    }

    /// Keeps candles that the server sent as all those that begin from `from` to `to`, in seconds.
    fn keep(&self, client: &Client, symbol: &str, tf: Timeframe, from: i64, to: i64, bars: &[Bar]) {
        let Some((source, clock)) = self.source(client) else { return };
        let Some(info) = client.symbol(symbol) else { return };
        // The newest ones can still change or be missing in the answer.
        let end = (to + 1).min(clock - tf.seconds());
        let candle = |b: &Bar| api::Candle {
            time: b.time * 1000,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
            tick_volume: b.volume.try_into().unwrap_or(0),
            closed: true,
        };
        let candles = bars.iter().filter(|b| tf.next(b.time) <= clock).map(candle).collect();
        let tf = crate::api::timeframe(tf);
        self.0.archive.told(&source, symbol, tf, info.digits, (from * 1000, end * 1000), candles);
    }

    fn on_event(&self, id: u64, event: mt5::Event) {
        let mut shared = self.shared();
        if shared.session.as_ref().is_none_or(|s| s.id != id) {
            return;
        }
        match event {
            mt5::Event::Quote(q) => shared.on_quote(q, &self.0.archive),
            mt5::Event::Depth(symbol) => shared.publish_depth(&symbol),
            mt5::Event::Down => {
                shared.session.iter().for_each(|s| self.0.archive.interrupt(&s.source));
                shared.set_phase(Phase::Reconnecting, None);
                shared.publish_depths();
            }
            mt5::Event::Up => {
                // Also after a connection that was replaced without a word before.
                shared.session.iter().for_each(|s| self.0.archive.interrupt(&s.source));
                shared.set_phase(Phase::Online, None);
                shared.publish_depths();
                for chart in shared.session.iter().flat_map(|s| s.charts.values()) {
                    chart.sync.notify_one();
                }
                shared.session.iter().for_each(|s| s.refresh.notify_one());
            }
            mt5::Event::Failed(e) => shared.set_phase(Phase::Failed, Some(Error::from(e).code())),
            mt5::Event::Trade => shared.session.iter().for_each(|s| s.refresh.notify_one()),
        }
    }

    /// A stream begins with the state and all known quotes.
    pub fn open_stream(&self) -> Stream {
        let mut shared = self.shared();
        let id = shared.next_id();
        let mailbox = Arc::<Mailbox>::default();
        mailbox.push_state(&shared.state);
        for q in shared.session.iter().flat_map(|s| s.quotes.values()) {
            mailbox.push_quote(q);
        }
        if let Some(s) = &shared.session {
            // It may be old if nobody looked.
            s.refresh.notify_one();
            s.portfolio.iter().for_each(|p| mailbox.push_portfolio(p));
        }
        shared.streams.insert(id, mailbox.clone());
        drop(shared);
        Stream { app: self.clone(), id, mailbox }
    }

    pub(crate) fn close_stream(&self, stream: &Stream) {
        self.close_chart(stream);
        let mut shared = self.shared();
        shared.streams.remove(&stream.id);
        self.follow_depths(&mut shared);
    }

    pub(crate) fn show_chart(&self, stream: &Stream, symbol: &str, tf: Timeframe, background: bool) -> Result<()> {
        let mut shared = self.shared();
        let session = shared.session.as_mut().ok_or(Error::LoggedOut)?;
        let key = (session.client.symbol(symbol).ok_or(Error::Input)?.name, tf);
        let old = stream.mailbox.set_chart(Some(key.clone()), background);
        let chart = self.chart(session, &key);
        chart.streams.insert(stream.id);
        if let Some(last) = chart.forming.last {
            stream.mailbox.push_bars(&key, &[last]);
            chart.sync.notify_one();
        }
        if let Some(old) = old.filter(|old| *old != key) {
            session.release_chart(&old, |c| _ = c.streams.remove(&stream.id));
        }
        self.resubscribe(&shared);
        // A background stream shows no order books any more.
        self.follow_depths(&mut shared);
        drop(shared);
        if !background {
            let _ = self.0.store.update(|s| (s.symbol, s.timeframe) = (symbol.into(), tf.name().into()));
        }
        Ok(())
    }

    pub(crate) fn close_chart(&self, stream: &Stream) {
        let mut shared = self.shared();
        let Some(old) = stream.mailbox.set_chart(None, false) else { return };
        if let Some(s) = &mut shared.session {
            s.release_chart(&old, |c| _ = c.streams.remove(&stream.id));
        }
        self.resubscribe(&shared);
    }

    /// The followed chart, started if nobody follows it yet.
    fn chart<'a>(&self, session: &'a mut Session, key: &ChartKey) -> &'a mut Chart {
        session.charts.entry(key.clone()).or_insert_with(|| {
            let cancel = session.cancel.child_token();
            let sync = Arc::<Notify>::default();
            let run = self.clone().follow(session.id, session.client.clone(), key.clone(), sync.clone());
            tokio::spawn(cancel.clone().run_until_cancelled_owned(run));
            Chart {
                forming: Forming::new(key.1),
                sync,
                streams: HashSet::new(),
                watchers: 0,
                _cancel: cancel.drop_guard(),
            }
        })
    }

    /// Compares the candles with the server: at once, regularly, when a new
    /// candle begins and after every reconnect.
    async fn follow(self, id: u64, client: Client, key: ChartKey, sync: Arc<Notify>) {
        let every = self.0.options.sync_interval;
        let mut tick = interval(every);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                () = sync.notified() => {
                    // A new candle begins with a tick. Give the server a
                    // moment to close the old one.
                    sleep((every / 10).min(Duration::from_secs(1))).await;
                }
            }
            let Some(last) = self.with_chart(id, &key, |chart| {
                chart.forming.begin_sync();
                chart.forming.last
            }) else {
                return;
            };
            let bars = match last {
                // From the candle before the last one, so that its final
                // values and everything missed during an outage are included.
                Some(last) => {
                    let from = last.time - key.1.seconds();
                    let to = (now_ms() / 1000).max(last.time) + CLOCK_HEADROOM;
                    Asked { app: &self, client: &client, symbol: &key.0, tf: key.1 }.fetch(from, to).await
                }
                None => self.bars(&client, &key.0, key.1, 0, 2).await,
            };
            let mut shared = self.shared();
            let Some(session) = shared.session.as_mut().filter(|s| s.id == id) else { return };
            let Some(chart) = session.charts.get_mut(&key) else { return };
            let bars = chart.forming.end_sync(bars.unwrap_or_default());
            shared.publish(&key, &bars);
        }
    }

    fn with_chart<T>(&self, id: u64, key: &ChartKey, f: impl FnOnce(&mut Chart) -> T) -> Option<T> {
        let mut shared = self.shared();
        shared.session.as_mut().filter(|s| s.id == id)?.charts.get_mut(key).map(f)
    }

    /// Adds symbols until the returned guard is dropped.
    pub(crate) fn watch_symbols(&self, account: &str, names: &[String]) -> api::Result<api::Watch> {
        let mut shared = self.shared();
        let session = shared.account_mut(account)?;
        let symbols = names.iter().map(|n| known(&session.client, n)).collect::<api::Result<Vec<_>>>()?;
        for s in &symbols {
            *session.watched.entry(s.clone()).or_default() += 1;
        }
        let (id, client) = (session.id, session.client.clone());
        // Contract details become part of the symbol list.
        let asked = symbols.clone();
        tokio::spawn(session.cancel.clone().run_until_cancelled_owned(async move {
            for s in asked {
                let _ = client.spec(&s).await;
            }
        }));
        self.resubscribe(&shared);
        let app = Arc::downgrade(&self.0);
        Ok(api::Watch::new(Release { app, id, what: Watched::Quotes(symbols) }))
    }

    pub(crate) fn watch_chart(&self, account: &str, symbol: &str, tf: Timeframe) -> api::Result<api::Watch> {
        let mut shared = self.shared();
        let session = shared.account_mut(account)?;
        let key = (known(&session.client, symbol)?, tf);
        let chart = self.chart(session, &key);
        chart.watchers += 1;
        chart.sync.notify_one();
        let id = session.id;
        self.resubscribe(&shared);
        let app = Arc::downgrade(&self.0);
        Ok(api::Watch::new(Release { app, id, what: Watched::Chart(key) }))
    }

    /// Adds order books until the returned guard is dropped.
    pub(crate) fn watch_books(&self, account: &str, names: &[String]) -> api::Result<api::Watch> {
        let (id, symbols) = self.hold_depth(account, names)?;
        let app = Arc::downgrade(&self.0);
        Ok(api::Watch::new(Release { app, id, what: Watched::Depth(symbols) }))
    }
}

pub(crate) fn known(client: &Client, symbol: &str) -> api::Result<Arc<str>> {
    let unknown = || api::ApiError::new(api::ErrorCode::UnknownSymbol, format!("unknown symbol {symbol:?}"));
    client.symbol(symbol).map(|s| s.name).ok_or_else(unknown)
}

fn source(server: &str, account_id: &str) -> String {
    format!("{}/{account_id}", server_key(server))
}

fn kept_bar(k: api::Candle) -> Bar {
    let volume = k.tick_volume.try_into().unwrap_or(i64::MAX);
    Bar { time: k.time / 1000, open: k.open, high: k.high, low: k.low, close: k.close, volume }
}

pub(crate) struct Asked<'a> {
    pub app: &'a App,
    pub client: &'a Client,
    pub symbol: &'a str,
    pub tf: Timeframe,
}

impl Source for Asked<'_> {
    type Error = mt5::Error;
    async fn fetch(&self, from: i64, to: i64) -> mt5::Result<Vec<Bar>> {
        let got = self.client.candles(self.symbol, self.tf, from, to).await?;
        let bars: Vec<Bar> = got.into_iter().map(Bar::from).collect();
        self.app.keep(self.client, self.symbol, self.tf, from, to, &bars);
        Ok(bars)
    }
}

enum Watched {
    Quotes(Vec<Arc<str>>),
    Chart(ChartKey),
    Depth(BTreeSet<Arc<str>>),
}

/// Ends a subscription when dropped.
struct Release {
    app: Weak<Inner>,
    id: u64,
    what: Watched,
}

impl Drop for Release {
    fn drop(&mut self) {
        let Some(app) = self.app.upgrade().map(App) else { return };
        let mut shared = app.shared();
        let Some(session) = shared.session.as_mut().filter(|s| s.id == self.id) else { return };
        match &self.what {
            Watched::Quotes(symbols) => {
                for s in symbols {
                    if let Some(n) = session.watched.get_mut(s) {
                        *n -= 1;
                        if *n == 0 {
                            session.watched.remove(s);
                        }
                    }
                }
            }
            Watched::Chart(key) => session.release_chart(key, |c| c.watchers -= 1),
            Watched::Depth(symbols) => {
                session.depths.release(symbols);
                return app.follow_depths(&mut shared);
            }
        }
        app.resubscribe(&shared);
    }
}

impl Session {
    fn release_chart(&mut self, key: &ChartKey, release: impl FnOnce(&mut Chart)) {
        if let Some(chart) = self.charts.get_mut(key) {
            release(chart);
            if chart.streams.is_empty() && chart.watchers == 0 {
                self.charts.remove(key);
            }
        }
    }

    pub fn quote(&self, symbol: &str) -> Option<&Quote> {
        self.quotes.get(symbol)
    }
}

impl Shared {
    fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    /// Whether anybody shows the account.
    pub(crate) fn is_watched(&self) -> bool {
        !self.streams.is_empty() || self.session.as_ref().is_some_and(|s| s.events.receiver_count() > 0)
    }

    pub(crate) fn push_portfolio(&self) {
        let Some(p) = self.session.as_ref().and_then(|s| s.portfolio.as_ref()) else { return };
        self.streams.values().for_each(|m| m.push_portfolio(p));
    }

    pub(crate) fn push_order(&self, result: &api::OrderResult) {
        self.streams.values().for_each(|m| m.push_order(result));
    }

    /// The order books that any window shows.
    pub(crate) fn shown_depths(&self) -> BTreeSet<String> {
        self.streams.values().flat_map(|m| m.wanted_depth()).collect()
    }

    pub(crate) fn push_depth(&self, depth: &api::Depth) {
        self.streams.values().for_each(|m| m.push_depth(depth));
    }

    fn push_state(&self) {
        for m in self.streams.values() {
            m.push_state(&self.state);
        }
    }

    fn set_phase(&mut self, phase: Phase, error: Option<&'static str>) {
        self.state.phase = phase;
        self.state.error = error;
        self.state.since = now_ms();
        if error != Some("certificate") {
            self.state.certificate = None;
        }
        self.push_state();
        if let Some(s) = &self.session {
            let _ = s.events.send(api::Event::Connection(self.connection()));
        }
    }

    fn on_quote(&mut self, q: mt5::Quote, archive: &Archive) {
        let Some(s) = &mut self.session else { return };
        let old = s.quotes.get(&q.symbol);
        // After a reconnect the first update can carry one side only. Keep
        // the old other side, and its age, until both are fresh.
        let half = q.bid.is_none() || q.ask.is_none();
        let next = Quote {
            symbol: q.symbol.clone(),
            bid: q.bid.or(old.map(|o| o.bid)).unwrap_or(0.0),
            ask: q.ask.or(old.map(|o| o.ask)).unwrap_or(0.0),
            digits: q.digits,
            server_time: q.server_time,
            received: if half { old.map_or(0, |o| o.received) } else { q.received },
        };
        let priced = |q: &Quote| q.bid > 0.0 && q.ask > 0.0;
        // Until now the equity was unknown for want of this price.
        let first = s.held.contains(&q.symbol) && priced(&next) && !old.is_some_and(priced);
        s.quotes.insert(q.symbol.clone(), next.clone());
        let filled = s.converters.contains(&q.symbol) && s.fill_values();
        s.beat.ticked(&q.symbol, q.received);
        let ahead = s.clock.tick(&q.symbol, q.server_time, q.received, self.state.clock_offset, self.clock_settle);
        if ahead.is_some() {
            // The archive hears of it with the next tick. While a smaller offset was not certain, nothing was recorded.
            s.clock_told = 0;
            if ahead < self.state.clock_offset {
                archive.interrupt(&s.source);
            }
            self.state.clock_offset = ahead;
            self.push_state();
        }
        if !half {
            self.record(&next, archive);
        }
        for m in self.streams.values() {
            m.push_quote(&next);
        }
        let Some(s) = &mut self.session else { return };
        if s.events.receiver_count() > 0
            && let Some(quote) = self.state.api_quote(&next)
        {
            let _ = s.events.send(api::Event::Quote(quote));
        }
        if filled {
            self.push_portfolio();
        }
        if let Some(s) = self.session.as_ref().filter(|s| (filled || first) && s.events.receiver_count() > 0) {
            if filled {
                let _ = s.events.send(api::Event::PositionsChanged);
            }
            let _ = s.events.send(api::Event::Account(self.account_info(s)));
        }
        let Some(s) = &mut self.session else { return };
        let Some(bid) = q.bid else { return };
        let mut changed = Vec::new();
        for (key, chart) in s.charts.iter_mut().filter(|(key, _)| key.0 == q.symbol) {
            let effect = chart.forming.add(Tick { time: q.server_time, bid });
            changed.extend(effect.changed.map(|bar| (key.clone(), bar)));
            if effect.sync {
                chart.sync.notify_one();
            }
        }
        for (key, bar) in changed {
            self.publish(&key, &[bar]);
        }
    }

    /// Not before the clock is known: the first price after subscribing can be from last Friday.
    fn record(&mut self, q: &Quote, archive: &Archive) {
        let Some(offset) = self.state.clock_offset else { return };
        if self.state.is_stale(q) {
            return;
        }
        let Some(s) = &mut self.session else { return };
        // After the end of summer time the offset is wrong until enough ticks agree on the smaller one.
        let fits = (q.server_time - q.received / 1000 - offset).abs() < 5 * 60;
        if fits && !(s.clock_told..s.clock_told + CLOCK_EVERY_MS).contains(&q.received) {
            s.clock_told = q.received;
            archive.measured(&s.source, offset * 1000);
        }
        let tick = api::Tick {
            time: q.server_time * 1000,
            at: q.received,
            bid: q.bid,
            ask: q.ask,
            last: None,
            volume: None,
            gap: None,
        };
        archive.tick(&s.source, &q.symbol, q.digits, tick);
    }

    /// Hands changed bars, ascending, to everybody who follows the chart.
    fn publish(&self, key: &ChartKey, bars: &[Bar]) {
        let Some(s) = &self.session else { return };
        let Some(chart) = s.charts.get(key).filter(|_| !bars.is_empty()) else { return };
        for m in chart.streams.iter().filter_map(|id| self.streams.get(id)) {
            m.push_bars(key, bars);
        }
        if chart.watchers > 0 {
            for candle in self.state.api_candles(key.1, bars) {
                let (symbol, timeframe) = (key.0.to_string(), crate::api::timeframe(key.1));
                let _ = s.events.send(api::Event::Candle { symbol, timeframe, candle });
            }
        }
    }
}

impl State {
    /// Whether a quote no longer shows the market.
    fn is_stale(&self, q: &Quote) -> bool {
        let now = now_ms();
        // The first quote after subscribing can be from last Friday.
        let tick_age = self.clock_offset.map_or(0, |o| now + (o - q.server_time) * 1000);
        self.phase != Phase::Online || q.received < self.since || (now - q.received).max(tick_age) > STALE_AFTER_MS
    }

    /// `None` until both sides are known.
    pub(crate) fn api_quote(&self, q: &Quote) -> Option<api::Quote> {
        (q.bid > 0.0 && q.ask > 0.0).then(|| api::Quote {
            symbol: q.symbol.to_string(),
            bid: q.bid,
            ask: q.ask,
            time: q.server_time * 1000,
            received_at: q.received,
            stale: self.is_stale(q),
        })
    }

    /// `bars` are ascending.
    pub(crate) fn api_candles(&self, tf: Timeframe, bars: &[Bar]) -> Vec<api::Candle> {
        let clock = now_ms() / 1000 + self.clock_offset.unwrap_or(-clock::MAX_OFFSET);
        let candle = |(i, b): (usize, &Bar)| api::Candle {
            time: b.time * 1000,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
            tick_volume: b.volume.try_into().unwrap_or(0),
            closed: i + 1 < bars.len() || tf.next(b.time) <= clock,
        };
        bars.iter().enumerate().map(candle).collect()
    }
}
