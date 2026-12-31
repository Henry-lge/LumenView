//! Goes through everything that can happen to an order on a demo account, with
//! the smallest size, over the same core as the program. It only touches what
//! it opened itself and tidies up in any case.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lumenview_api::{
    Actor, ApiError, Change, Core, Deal, DealEntry, DepthState, ErrorCode, Event, MarginMode, Modify, OrderKind,
    OrderRequest, OrderResult, OrderStatus, PendingOrder, Position, Quote, Side, SymbolInfo,
};
use lumenview_core::diagnosis::{past, result_line};
use lumenview_core::{App, EnvLogin, Error, KEEP_DEPTH, Options, Phase, Simulator, Timeframe, config_dir};
use tokio::time::sleep;
use zeroize::Zeroizing;

use crate::newlist::Follower;
use crate::{Flags, Result, login};

const LOTS: f64 = 0.01;
/// Only for closing a part of it.
const DOUBLE: f64 = 0.02;
const MAX_OPEN: usize = 3;
/// New orders and changes. Tidying up does not count.
const MAX_SENT: u32 = 40;
const UNCLEAR: &str = "a result stayed unclear, nothing more is sent except to tidy up";
/// From the core, if another order of this run is not settled yet.
const LOCKED: &str = "an earlier order is not settled, nothing more is sent except to tidy up";
const SHOWS_UP: Duration = Duration::from_secs(10);
/// After a login the server tells only new prices, and often one side at a time.
const PRICE: Duration = Duration::from_secs(60);
const RECONCILE: Duration = Duration::from_secs(60);
const TRIGGERS: Duration = Duration::from_secs(300);
/// The client tries to connect again by itself, with longer and longer pauses.
/// After this long nothing more is tried, so that no server sees many logins.
const OFFLINE: Duration = Duration::from_secs(45);
const WHOLE: Duration = Duration::from_secs(75);
/// How often the list of order books is changed.
const ROUNDS: u32 = 4;
/// How far back payments are looked for.
const PAYMENTS: i64 = 90 * 86_400;

const ACCOUNT: &str = "Login, account and symbols";
const PRICES: &str = "Prices";
const CANDLES: &str = "Candles";
const DEPTH: &str = "Market depth";
const NEW_LIST: &str = "Market depth while the list of symbols changes (measured, takes minutes)";
const CHANGES: &str = "1. Buy with SL and TP, then change";
const SEVERAL: &str = "2. and 3. Several positions, then a new login";
const PENDING: &str = "4. Orders far from the market";
const TRIGGER: &str = "5. Let an order be triggered";
const PART: &str = "6. Close a part";
const CLOSE: &str = "7. Close";
const REFUSAL: &str = "8. An order that the broker has to refuse";
const KEEPING: &str = "Market depth that goes on while the list changes (a new login, only reads)";
const TIDY: &str = "Tidying up, then the list after a new login";
const HISTORY: &str = "History with deals, deleted orders and payments";
/// Everything that the list at the end of a demo test tells, in order.
const ALL: [&str; 15] = [
    ACCOUNT, PRICES, CANDLES, DEPTH, NEW_LIST, CHANGES, SEVERAL, PENDING, TRIGGER, PART, CLOSE, REFUSAL, TIDY, HISTORY,
    KEEPING,
];

/// How long to wait between logins, and for the market.
#[derive(Clone, Copy)]
struct Pace {
    logins: Duration,
    triggers: Duration,
    /// For the core to find out what became of an order without an answer.
    unclear: Duration,
    /// Pips from the market to an order that it should reach.
    near: f64,
    /// How long the connection may be gone before the run ends.
    offline: Duration,
    /// The longest wait for a whole order book. It comes about every 31 s.
    whole: Duration,
    /// The longest wait for an exchange rate.
    rate: Duration,
}

const REAL: Pace = Pace {
    logins: Duration::from_secs(30),
    triggers: TRIGGERS,
    unclear: RECONCILE,
    near: 1.0,
    offline: OFFLINE,
    whole: WHOLE,
    rate: PRICE,
};

/// What only a demo test has.
struct Whole {
    follower: Follower,
    /// Logs in after the first one has ended, and goes on showing books while
    /// the list changes.
    second: Second,
}

struct Second {
    app: App,
    follower: Follower,
    server: String,
    number: u64,
    password: Zeroizing<String>,
    /// Fingerprint of the certificate that the first login accepted.
    pin: Option<String>,
}

impl Second {
    fn new(
        options: Options,
        server: &str,
        number: u64,
        password: Zeroizing<String>,
        pin: Option<String>,
    ) -> Result<Self> {
        let follower = Follower::default();
        let raw_depth = Some(follower.sink());
        let app = App::new(Options { raw_depth, depth_rest: Duration::ZERO, keep_depth: Some(KEEP_DEPTH), ..options })?;
        Ok(Self { app, follower, server: server.into(), number, password, pin })
    }
}

/// A single login. The certificate comes before the password.
async fn enter(app: &App, server: &str, number: u64, password: &Zeroizing<String>, pin: Option<&String>) -> Result {
    match app.login(server, number, password.clone()).await {
        Err(Error::Certificate(c)) if pin == Some(&c.sha256) => {
            app.trust(server, &c.sha256)?;
            Ok(app.login(server, number, password.clone()).await?)
        }
        Err(Error::Certificate(c)) => Err(format!("certificate not confirmed, fingerprint {}", c.sha256).into()),
        done => Ok(done?),
    }
}

/// What came out of one part of the run.
#[derive(Default, Clone, Copy)]
struct Tally {
    ok: u32,
    failed: u32,
    unseen: u32,
}

struct Check {
    app: App,
    a: String,
    symbol: String,
    pip: f64,
    digits: u32,
    pace: Pace,
    /// Tickets that this run opened.
    own: Mutex<BTreeSet<String>>,
    /// What was there before.
    before: BTreeSet<String>,
    /// Ends the comments of the orders of this run.
    run: String,
    /// Orders of this run that are certainly deleted.
    deleted: Mutex<BTreeSet<String>>,
    /// Comments of orders that may exist, but nobody told their ticket.
    lost: Mutex<BTreeSet<String>>,
    ids: AtomicU32,
    sent: AtomicU32,
    logins: Arc<AtomicU32>,
    last_login: Mutex<Instant>,
    stop: Arc<AtomicBool>,
    say: lumenview_core::diagnosis::Sink,
    failed: AtomicU32,
    /// What the market gave no chance to see.
    unseen: AtomicU32,
    /// The part that runs, and what came out of each.
    part: Mutex<&'static str>,
    tallies: Mutex<BTreeMap<&'static str, Tally>>,
}

/// `whole`: a demo test, which also reads everything and ends with a list.
pub async fn run(flags: &Flags, env: EnvLogin, whole: bool) -> Result {
    if !flags.confirmed {
        return Err("no order is sent without --confirm-demo-order".into());
    }
    let server = flags.server.as_deref().ok_or("--server is missing")?;
    let simulator = flags.host.as_deref().map(|address| here(server, address)).transpose()?;
    // Two programs on one account would only confuse each other.
    let lock = config_dir().filter(|_| simulator.is_none()).and_then(|d| File::open(d.join("lock")).ok());
    let _lock = lock.map(only_one).transpose()?;
    let name = if whole { "demo-test.txt" } else { "broker-test.txt" };
    let path = flags.raw.clone().unwrap_or_else(|| name.into());
    let file = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path)?;
    let file = Mutex::new(file);
    let start = Instant::now();
    let logins = Arc::new(AtomicU32::new(0));
    let count = logins.clone();
    let say: lumenview_core::diagnosis::Sink = Arc::new(move |line: &str| {
        if line == "Logged in again" {
            count.fetch_add(1, Relaxed);
        }
        let line = format!("[{:6.1} s] {line}", start.elapsed().as_secs_f64());
        println!("{line}");
        let _ = writeln!(file.lock().unwrap(), "{line}");
    });

    let (number, password) = login::credentials(env)?;
    let unreadable = config_dir().map(|dir| keep_unreadable(dir, say.clone()));
    let follower = Follower::default();
    let app = App::new(Options {
        simulator: simulator.clone(),
        diagnosis: Some(say.clone()),
        unreadable,
        raw_depth: Some(follower.sink()),
        // Every change has to reach the server at once.
        depth_rest: Duration::ZERO,
        // Measures how long a book is unknown without it.
        keep_depth: None,
        ..Options::default()
    })?;
    let second = Options { simulator, diagnosis: Some(say.clone()), ..Options::default() };
    let second = Second::new(second, server, number, password.clone(), flags.pin.clone())?;
    if let Err(e) = enter(&app, server, number, &password, flags.pin.as_ref()).await {
        say(&format!("[ERROR] The login did not work: {e}. It is not tried again."));
        return Err(e);
    }

    let stop = Arc::new(AtomicBool::new(false));
    let wanted = stop.clone();
    tokio::spawn(async move {
        while tokio::signal::ctrl_c().await.is_ok() {
            println!("This stops after the current step and tidies up.");
            wanted.store(true, Relaxed);
        }
    });
    let done =
        check(app.clone(), &flags.symbol, whole.then_some(Whole { follower, second }), REAL, say, logins, stop).await;
    app.logout();
    println!("Log: {}", path.display());
    done
}

/// A simulator, which can only be on this computer.
fn here(server: &str, address: &str) -> Result<Simulator> {
    if !address.starts_with("127.0.0.1:") {
        return Err("--host is only for a simulator at 127.0.0.1".into());
    }
    Ok(Simulator { server: server.into(), address: address.into() })
}

/// Ends the login if the connection does not come back.
async fn give_up(app: App, limit: Duration, say: lumenview_core::diagnosis::Sink) {
    let mut gone: Option<Instant> = None;
    loop {
        sleep(Duration::from_millis(200)).await;
        match app.state().phase {
            Phase::LoggedOut => return,
            Phase::Online => gone = None,
            Phase::Failed => {
                say("[ERROR] The server refused a new login. It is not tried again.");
                app.logout();
                return;
            }
            _ if gone.get_or_insert_with(Instant::now).elapsed() < limit => {}
            _ => {
                say(&format!("[ERROR] No connection for {} s. No login is tried any more.", limit.as_secs()));
                app.logout();
                return;
            }
        }
    }
}

/// Keeps the first list of each length that nobody can read, as the server sent
/// it, for this user alone. It has amounts of money in it, so it must not lie
/// in the folder of the source.
fn keep_unreadable(dir: PathBuf, say: lumenview_core::diagnosis::Sink) -> lumenview_core::diagnosis::RawSink {
    let kept = Mutex::new(BTreeSet::new());
    Arc::new(move |body| {
        if !kept.lock().unwrap().insert(body.len()) {
            return;
        }
        let path = dir.join(format!("unreadable-list-{}-{}.bin", crate::now(), body.len()));
        let written = std::fs::create_dir_all(&dir)
            .and_then(|()| OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path))
            .and_then(|mut file| file.write_all(body));
        match written {
            Ok(()) => say(&format!("Raw data of the list saved on this computer only: {}", path.display())),
            Err(e) => say(&format!("The raw data of the list could not be saved: {e}")),
        }
    })
}

fn only_one(lock: File) -> Result<File> {
    lock.try_lock().map_err(|_| "LumenView is still running. Please close it first, then start again.")?;
    Ok(lock)
}

async fn check(
    app: App,
    symbol: &str,
    // Only in a demo test.
    demo: Option<Whole>,
    pace: Pace,
    say: lumenview_core::diagnosis::Sink,
    logins: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
) -> Result {
    let account = app.accounts().await?.into_iter().next().ok_or("no account")?;
    if account.is_demo != Some(true) || account.margin_mode != Some(MarginMode::Hedging) {
        return Err("according to the server no demo account with hedging, no order is sent".into());
    }
    let a = account.account_id;
    let info: Vec<SymbolInfo> = Core::symbols(&app, &a).await?;
    let info = info.into_iter().find(|s| s.name == symbol).ok_or("this symbol does not exist here")?;
    let _watch = app.watch(&a, &[symbol.into()]).await?;
    tokio::spawn(give_up(app.clone(), pace.offline, say.clone()));
    let mut c = Check {
        app,
        a,
        symbol: symbol.into(),
        pip: 10f64.powi(1 - info.digits as i32),
        digits: info.digits,
        pace,
        own: Mutex::default(),
        before: BTreeSet::new(),
        run: format!("{:08x}", rand::random::<u32>()),
        deleted: Mutex::default(),
        lost: Mutex::default(),
        ids: AtomicU32::new(0),
        sent: AtomicU32::new(0),
        logins,
        last_login: Mutex::new(Instant::now()),
        stop,
        say,
        failed: AtomicU32::new(0),
        unseen: AtomicU32::new(0),
        part: Mutex::new(ACCOUNT),
        tallies: Mutex::default(),
    };
    let begun = crate::now();
    if let Some(w) = &demo
        && let Err(e) = c.reading(&w.follower).await
    {
        c.fail(&format!("Stopped before any order: {e}"));
        c.summary(true);
        return Err(e);
    }
    c.quote().await.map_err(|e| format!("{symbol} cannot be traded now, nothing was sent: {e}"))?;
    let (positions, orders) = c.read().await.map_err(|e| format!("Nothing was sent: {e}"))?;
    c.before = positions.iter().map(|p| p.ticket.clone()).chain(orders.iter().map(|o| o.ticket.clone())).collect();
    (c.say)(&format!("Open before and not to be touched: {} entries {:?}", c.before.len(), c.before));

    let steps = c.steps().await;
    if let Err(e) = &steps {
        c.fail(&format!("Stopped: {e}"));
    }
    let tidy = c.tidy_up().await;
    if let Err(e) = &tidy {
        c.fail(&format!("TIDYING UP IS INCOMPLETE, please look in MetaTrader: {e}"));
        c.tell_what_is_left().await;
    }
    if let Some(w) = demo {
        if let Err(e) = c.history(begun).await {
            c.fail(&format!("The history cannot be read: {e}"));
        }
        // Whatever is still open needs the user more than this.
        if tidy.is_ok()
            && steps.is_ok()
            && let Err(e) = c.keeping(w.second).await
        {
            c.fail(&format!("The books could not be followed: {e}"));
        }
        c.summary(tidy.is_ok());
    }
    let (failed, sent) = (c.failed.load(Relaxed), c.sent.load(Relaxed));
    (c.say)(&format!(
        "Done: {sent} orders and changes, {} logins, {failed} deviations, {} not checked",
        c.logins.load(Relaxed),
        c.unseen.load(Relaxed)
    ));
    tidy?;
    steps?;
    if failed > 0 { Err(format!("{failed} deviations, see above").into()) } else { Ok(()) }
}

type Read = (Vec<Position>, Vec<PendingOrder>);

impl Check {
    fn title(&self, text: &'static str) -> Result {
        if self.stop.load(Relaxed) {
            return Err("stopped by you".into());
        }
        self.begin(text);
        Ok(())
    }

    fn begin(&self, text: &'static str) {
        *self.part.lock().unwrap() = text;
        (self.say)(&format!("=== {text}"));
    }

    fn count(&self, add: impl Fn(&mut Tally)) {
        let part = *self.part.lock().unwrap();
        add(self.tallies.lock().unwrap().entry(part).or_default());
    }

    fn not_seen(&self, what: &str) {
        self.unseen.fetch_add(1, Relaxed);
        self.count(|t| t.unseen += 1);
        (self.say)(&format!("[not checked] {what}"));
    }

    fn expect(&self, what: &str, ok: bool) {
        if ok {
            self.count(|t| t.ok += 1);
            (self.say)(&format!("[ok] {what}"));
        } else {
            self.fail(what);
        }
    }

    fn fail(&self, what: &str) {
        self.failed.fetch_add(1, Relaxed);
        self.count(|t| t.failed += 1);
        (self.say)(&format!("[DEVIATION] {what}"));
    }

    fn round(&self, price: f64) -> f64 {
        let scale = 10f64.powi(self.digits as i32);
        (price * scale).round() / scale
    }

    fn is_own(&self, ticket: &str) -> bool {
        self.own.lock().unwrap().contains(ticket)
    }

    async fn quote(&self) -> Result<Quote> {
        let start = Instant::now();
        loop {
            match self.app.quote(&self.a, &self.symbol).await {
                Ok(q) if !q.stale => return Ok(q),
                Err(e) if e.code != ErrorCode::NoQuote => return Err(e.into()),
                _ if start.elapsed() > PRICE => return Err("no current price".into()),
                _ => sleep(Duration::from_millis(100)).await,
            }
        }
    }

    /// Waits while the connection is replaced.
    async fn read(&self) -> Result<Read> {
        let start = Instant::now();
        loop {
            let read = async {
                Ok::<_, ApiError>((self.app.positions(&self.a).await?, self.app.pending_orders(&self.a).await?))
            };
            match read.await {
                Ok(read) => return Ok(read),
                Err(e) if e.code == ErrorCode::Unconfirmed => {
                    let why = "The app no longer understands for certain what the server says about open positions and orders";
                    return Err(format!("{why} ({})", e.message).into());
                }
                Err(e) if e.code != ErrorCode::NotConnected || start.elapsed() > Duration::from_secs(30) => {
                    return Err(e.into());
                }
                Err(_) => sleep(Duration::from_millis(200)).await,
            }
        }
    }

    /// Reads until something is true, and tells how long that took.
    async fn until(&self, what: &str, limit: Duration, ok: impl Fn(&Read) -> bool) -> Result<Read> {
        let (start, logins) = (Instant::now(), self.logins.load(Relaxed));
        loop {
            let read = self.read().await?;
            let right = ok(&read);
            if right || start.elapsed() > limit || self.stop.load(Relaxed) {
                let more = self.logins.load(Relaxed) - logins;
                let ms = start.elapsed().as_millis();
                self.expect(&format!("{what} ({ms} ms, new logins for it: {more})"), right && more == 0);
                return Ok(read);
            }
            sleep(Duration::from_millis(100)).await;
        }
    }

    /// Waits for the market to reach one of these orders. If it stays away, that
    /// says nothing about the program. If it was there, there has to be a position.
    async fn triggered(&self, tickets: &[&String]) -> Result {
        const WHAT: &str = "an order was triggered and is a position now";
        let mut events = self.app.events(&self.a)?;
        let mut quotes = vec![self.quote().await?];
        (self.say)(&format!("Waiting up to {} s for the price", self.pace.triggers.as_secs()));
        let (start, logins) = (Instant::now(), self.logins.load(Relaxed));
        let mut limits: Vec<PendingOrder> = vec![];
        let mut reached: Option<Instant> = None;
        let known = self.own.lock().unwrap().clone();
        loop {
            if self.stop.load(Relaxed) {
                return Err("stopped by you".into());
            }
            let read = self.read().await?;
            if tickets.iter().any(|t| find(&read, t).is_some()) {
                let more = self.logins.load(Relaxed) - logins;
                let ms = start.elapsed().as_millis();
                self.expect(&format!("{WHAT} ({ms} ms, new logins for it: {more})"), more == 0);
                return Ok(());
            }
            // Nobody else deletes them, so the market took the one that is gone.
            if tickets.iter().any(|t| read.1.iter().all(|o| o.ticket != **t)) {
                reached.get_or_insert_with(Instant::now);
            }
            if limits.is_empty() {
                limits = read.1.iter().filter(|o| tickets.contains(&&o.ticket)).cloned().collect();
            }
            loop {
                use tokio::sync::broadcast::error::TryRecvError;
                match events.try_recv() {
                    Ok(Event::Quote(q)) if q.symbol == self.symbol => quotes.push(q),
                    Ok(_) | Err(TryRecvError::Lagged(_)) => {}
                    Err(_) => break,
                }
            }
            let there = |o: &PendingOrder, q: &Quote| match o.side {
                Side::Buy => q.ask <= o.price,
                Side::Sell => q.bid >= o.price,
            };
            if quotes.drain(..).any(|q| limits.iter().any(|o| there(o, &q))) {
                reached.get_or_insert_with(Instant::now);
            }
            if reached.is_some_and(|at| at.elapsed() > SHOWS_UP) {
                self.adopt(&read).await;
                let other = read
                    .0
                    .iter()
                    .find(|p| p.comment.as_deref().is_some_and(|c| self.is_marked(c) && !known.contains(&p.ticket)));
                match other {
                    Some(p) => self
                        .fail(&format!("the order was triggered, but the position has another ticket: {}", p.ticket)),
                    None => self.fail("the price reached an order, but there is no position"),
                }
                return Ok(());
            }
            if reached.is_none() && start.elapsed() > self.pace.triggers {
                self.not_seen(&format!("{WHAT}: the price did not come to the orders"));
                return Ok(());
            }
            sleep(Duration::from_millis(100)).await;
        }
    }

    /// Counts what is sent. Nothing goes out twice: what is unclear is only
    /// looked up, and if that does not help either, the run ends.
    async fn send(&self, work: impl Future<Output = lumenview_api::Result<OrderResult>>) -> Result<OrderResult> {
        if self.stop.load(Relaxed) {
            return Err("stopped by you".into());
        }
        if self.sent.fetch_add(1, Relaxed) >= MAX_SENT {
            return Err("too many orders".into());
        }
        let done = self.settled(work).await?;
        if done.status == OrderStatus::Unknown { Err(UNCLEAR.into()) } else { Ok(done) }
    }

    /// Still unknown if nobody could tell in time.
    async fn settled(&self, work: impl Future<Output = lumenview_api::Result<OrderResult>>) -> Result<OrderResult> {
        let mut events = self.app.events(&self.a)?;
        let mut done = match work.await {
            Err(e) if e.code == ErrorCode::UnclearOrder => return Err(LOCKED.into()),
            done => done?,
        };
        if done.status == OrderStatus::Unknown {
            (self.say)("Result unclear, nothing is sent again, it is only looked up");
            let same = |r: &OrderResult| {
                r.status != OrderStatus::Unknown
                    && if done.client_order_id.is_some() {
                        r.client_order_id == done.client_order_id
                    } else {
                        r.ticket == done.ticket
                    }
            };
            let wait = async {
                loop {
                    match events.recv().await {
                        Ok(Event::Order(r)) if same(&r) => return Some(r),
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                        _ => {}
                    }
                }
            };
            let Some(found) = tokio::time::timeout(self.pace.unclear, wait).await.ok().flatten() else {
                return Ok(done);
            };
            done = found;
            (self.say)(&format!("Settled: {}", result_line(&done)));
        }
        Ok(done)
    }

    async fn place(&self, order: OrderRequest) -> Result<String> {
        let done = self.try_place(order).await?;
        if !matches!(done.status, OrderStatus::Filled | OrderStatus::Placed) {
            return Err(format!("order not filled: {}", result_line(&done)).into());
        }
        done.ticket.ok_or_else(|| "order without a ticket".into())
    }

    /// Near the market it may be too late for a price. A refused order certainly
    /// does not exist, so there is another one then, a little further away.
    async fn place_near(&self, side: Side) -> Result<String> {
        for attempt in 0..4 {
            let q = self.quote().await?;
            let near = (self.pace.near + 0.5 * f64::from(attempt)) * self.pip;
            let price = if side == Side::Buy { q.ask - near } else { q.bid + near };
            let done = self.try_place(self.order(side, OrderKind::Limit, Some(price), price)).await?;
            match (done.status, done.ticket) {
                (OrderStatus::Placed | OrderStatus::Filled, Some(ticket)) => return Ok(ticket),
                (OrderStatus::Rejected, _) => {}
                _ => break,
            }
        }
        Err("order near the market not accepted".into())
    }

    async fn try_place(&self, mut order: OrderRequest) -> Result<OrderResult> {
        let (positions, orders) = self.read().await?;
        let open = positions.iter().filter(|p| self.is_own(&p.ticket)).count();
        if order.kind == OrderKind::Market && open >= MAX_OPEN {
            return Err("too many open positions".into());
        }
        if orders.iter().filter(|o| self.is_own(&o.ticket)).count() >= MAX_OPEN {
            return Err("too many open orders".into());
        }
        let mark = format!("{}-{}", self.run, self.ids.fetch_add(1, Relaxed));
        order.comment = Some(mark.clone());
        let work = async {
            self.lost.lock().unwrap().insert(mark.clone());
            let done = self.app.place_order(&self.a, &Actor::User, order).await;
            if done.is_err() {
                // Certainly nothing was sent.
                self.lost.lock().unwrap().remove(&mark);
            }
            done
        };
        let done = self.send(work).await?;
        // Whatever it is, it belongs to this run.
        self.own.lock().unwrap().extend(done.ticket.clone());
        if done.ticket.is_some() || done.status == OrderStatus::Rejected {
            self.lost.lock().unwrap().remove(&mark);
        }
        Ok(done)
    }

    fn order(&self, side: Side, kind: OrderKind, price: Option<f64>, from: f64) -> OrderRequest {
        let way = if side == Side::Buy { 1.0 } else { -1.0 };
        let id = format!("test-{}-{}", crate::now(), self.ids.fetch_add(1, Relaxed));
        OrderRequest {
            client_order_id: id,
            symbol: self.symbol.clone(),
            side,
            kind,
            volume: LOTS,
            price: price.map(|p| self.round(p)),
            stop_limit_price: None,
            sl: Some(self.round(from - way * 50.0 * self.pip)),
            tp: Some(self.round(from + way * 50.0 * self.pip)),
            max_deviation_points: None,
            comment: None,
        }
    }

    /// Buys or sells with stop loss and take profit, and waits for the position.
    async fn open(&self, side: Side, volume: f64) -> Result<String> {
        let q = self.quote().await?;
        let from = if side == Side::Buy { q.bid } else { q.ask };
        let order = OrderRequest { volume, ..self.order(side, OrderKind::Market, None, from) };
        let (sl, tp) = (order.sl, order.tp);
        let ticket = self.place(order).await?;
        let t = ticket.clone();
        let ok = move |r: &Read| find(r, &t).is_some_and(|p| p.volume == volume && (p.sl, p.tp) == (sl, tp));
        self.until(&format!("position {ticket} is in the list with SL and TP"), SHOWS_UP, ok).await?;
        Ok(ticket)
    }

    async fn modify(&self, ticket: &str, change: Modify) -> Result {
        if !self.is_own(ticket) {
            return Err("not a ticket of this run".into());
        }
        let done = self.send(self.app.modify(&self.a, &Actor::User, ticket, change)).await?;
        self.expect("change accepted", matches!(done.status, OrderStatus::Placed | OrderStatus::Filled));
        Ok(())
    }

    async fn close(&self, ticket: &str) -> Result {
        if !self.is_own(ticket) {
            return Err("not a ticket of this run".into());
        }
        // The program itself waits only for some seconds.
        self.quote().await?;
        let done = self.send(self.app.close(&self.a, &Actor::User, ticket, None)).await?;
        self.expect("closing done", done.status == OrderStatus::Filled);
        self.until(&format!("position {ticket} is gone from the list"), SHOWS_UP, |r| find(r, ticket).is_none())
            .await?;
        Ok(())
    }

    /// Compares what was kept up to date by messages with a new login.
    async fn log_in_again(&self) -> Result<Read> {
        self.wait_for_login().await;
        let kept = self.read().await?;
        let new = self.new_login().await?;
        let (a, b) = (essence(&kept), essence(&new));
        self.expect("a new login brings the same state with SL and TP", a == b);
        if a != b {
            if tickets(&kept) == tickets(&new) {
                (self.say)(
                    "  Tickets and lots are right, only prices, SL or TP are not. If SL and TP are missing below under new,",
                );
                (self.say)("  the server does not tell them at a login. It had confirmed them before.");
            }
            (self.say)(&format!("  kept {a:?}\n  new {b:?}"));
        }
        Ok(new)
    }

    async fn wait_for_login(&self) {
        let since = self.last_login.lock().unwrap().elapsed();
        sleep(self.pace.logins.saturating_sub(since)).await;
    }

    async fn new_login(&self) -> Result<Read> {
        let logins = self.logins.load(Relaxed);
        self.app.reconnect()?;
        let start = Instant::now();
        while self.logins.load(Relaxed) == logins {
            if start.elapsed() > Duration::from_secs(60) {
                return Err("no new login".into());
            }
            sleep(Duration::from_millis(100)).await;
        }
        *self.last_login.lock().unwrap() = Instant::now();
        self.read().await
    }

    /// Everything that needs no order.
    async fn reading(&self, follower: &Follower) -> Result {
        self.title(ACCOUNT)?;
        let account = self.app.account(&self.a).await?;
        self.expect("the account has a balance, a currency and a leverage", {
            account.balance.is_some() && !account.currency.is_empty() && account.leverage > 0
        });
        let symbols = Core::symbols(&self.app, &self.a).await?;
        let names: BTreeSet<_> = symbols.iter().map(|s| &s.name).collect();
        self.expect(&format!("{} symbols, none twice", symbols.len()), names.len() == symbols.len());
        let start = Instant::now();
        let contract = loop {
            let contract = self.app.contract(&self.symbol).await?;
            // The value of a move needs an exchange rate, which comes with the first prices.
            if contract.unit_value.is_some() || start.elapsed() > self.pace.rate {
                break contract;
            }
            sleep(Duration::from_millis(100)).await;
        };
        let missing: Vec<_> = [
            ("the smallest volume", contract.volume_min),
            ("the step of the volume", contract.volume_step),
            ("the price step", contract.tick_size),
            ("the value of a move, for which an exchange rate is needed", contract.unit_value),
        ]
        .into_iter()
        .filter(|(_, v)| !v.is_some_and(|v| v > 0.0))
        .map(|(name, _)| name)
        .collect();
        let after = start.elapsed().as_secs_f64();
        if missing.is_empty() {
            self.expect(
                &format!("contract with volumes, price steps and the value of a move, complete after {after:.1} s"),
                true,
            );
        } else {
            self.fail(&format!("contract: after {after:.1} s this is still missing: {}", missing.join("; ")));
        }

        self.title(PRICES)?;
        let q = self.quote().await?;
        self.expect("bid and ask are there and fit", q.bid > 0.0 && q.bid <= q.ask && q.ask < q.bid * 1.01);

        self.title(CANDLES)?;
        for tf in [Timeframe::M1, Timeframe::H1, Timeframe::D1] {
            let bars = self.app.history(&self.symbol, tf, 0, 300).await?;
            let whole = bars.iter().all(|b| b.low <= b.open.min(b.close) && b.high >= b.open.max(b.close));
            let rising = bars.is_sorted_by(|a, b| a.time < b.time);
            // The daily candle is the one that is current also on a quiet day.
            let near = bars.last().is_some_and(|b| (b.close / q.bid - 1.0).abs() < 0.03);
            self.expect(&format!("{}: {} candles in order", tf.name(), bars.len()), whole && rising && near);
        }

        self.title(DEPTH)?;
        let _watch = self.app.watch_depth(&self.a, std::slice::from_ref(&self.symbol)).await?;
        let start = Instant::now();
        let book = loop {
            let book = self.app.depth(&self.a, &self.symbol).await?;
            if book.state == DepthState::Live || start.elapsed() > SHOWS_UP {
                break book;
            }
            sleep(Duration::from_millis(100)).await;
        };
        match (book.state, book.bids.first(), book.asks.first()) {
            (DepthState::Live, Some(bid), Some(ask)) => {
                let (n, m) = (book.bids.len(), book.asks.len());
                self.expect(&format!("a book with {n} and {m} levels"), bid.price <= ask.price);
            }
            (DepthState::Waiting | DepthState::Live, ..) => self.not_seen("the broker tells no market depth"),
            (state, ..) => self.fail(&format!("market depth is {state:?}")),
        }

        self.title(NEW_LIST)?;
        if book.state == DepthState::Live {
            self.new_list(follower, symbols.iter().map(|s| s.name.as_str())).await?;
        } else {
            self.not_seen("there is no book to follow");
        }
        Ok(())
    }

    /// Adds a second symbol for a moment, again and again, while the changes of
    /// the first book are still applied.
    async fn new_list(&self, follower: &Follower, names: impl Iterator<Item = &str>) -> Result {
        let Some(second) = self.other_symbol(names) else {
            self.not_seen("there is no second symbol");
            return Ok(());
        };
        let (mut exact, mut gaps, mut anew, mut rounds) = (0, 0, 0, 0);
        for round in 1..=ROUNDS {
            let start = Instant::now();
            while !follower.knows() && start.elapsed() < self.pace.whole {
                sleep(Duration::from_millis(50)).await;
            }
            // Not always at the same distance to the last whole book.
            sleep(self.pace.whole / 30 * round).await;
            let (start, knew) = (Instant::now(), follower.knows());
            let other = self.app.watch_depth(&self.a, std::slice::from_ref(&second)).await?;
            sleep(self.pace.whole / 25).await;
            drop(other);
            let changed = Instant::now();
            let live = async || self.app.depth(&self.a, &self.symbol).await.is_ok_and(|d| d.state == DepthState::Live);
            let mut shown = None;
            while changed.elapsed() < self.pace.whole && (shown.is_none() || follower.since(changed).is_empty()) {
                if shown.is_none() && live().await {
                    shown = Some(changed.elapsed().as_secs_f64());
                }
                sleep(Duration::from_millis(20)).await;
            }
            let books = follower.since(start);
            let told: Vec<_> = books
                .iter()
                .map(|b| {
                    let fits = match b.same {
                        _ if b.anew => "the server begins anew",
                        Some(true) => "fits exactly",
                        Some(false) => "DIFFERS",
                        None => "nothing certain to compare with",
                    };
                    format!("after {:.1} s, {} changes: {fits}", (b.at - start).as_secs_f64(), b.changes)
                })
                .collect();
            let shown = shown.map_or("not".into(), |s: f64| format!("{s:.1} s after the last change of the list"));
            (self.say)(&format!("  round {round}: whole books {told:?}; the app shows it again: {shown}"));
            // A whole book right after the question would hide a gap, and one
            // without changes before it proves nothing.
            rounds += u32::from(knew && !books.is_empty() || books.iter().any(|b| b.same.is_some()));
            // A change that did not fit also leaves nothing to compare with.
            let begins = books.iter().any(|b| b.anew);
            let gap = !begins && books.iter().any(|b| b.same == Some(false))
                || !begins && knew && books.iter().any(|b| b.same.is_none());
            exact += u32::from(knew && !gap && !begins && books.iter().map(|b| b.changes).sum::<u32>() > 0);
            gaps += u32::from(gap);
            anew += u32::from(begins);
        }
        if rounds == 0 {
            self.not_seen("no whole book came to compare with");
        } else {
            let what = format!(
                "measured: {exact} of {ROUNDS} rounds without a gap, {gaps} with a gap, {anew} times the server began anew"
            );
            self.expect(&what, true);
        }
        Ok(())
    }

    fn other_symbol<'a>(&self, names: impl Iterator<Item = &'a str>) -> Option<String> {
        let names: BTreeSet<&str> = names.collect();
        let suffix = self.symbol.get(6..).unwrap_or_default();
        let other = ["GBPUSD", "USDJPY", "EURUSD"].map(|n| format!("{n}{suffix}"));
        other.into_iter().find(|n| *n != self.symbol && names.contains(n.as_str()))
    }

    /// Logs in once more, with a program that goes on showing a book while the
    /// list changes. The next whole book tells whether that was right.
    async fn keeping(&self, second: Second) -> Result {
        self.title(KEEPING)?;
        // Never two connections at once.
        self.app.logout();
        self.wait_for_login().await;
        let Second { app, follower, server, number, password, pin } = second;
        enter(&app, &server, number, &password, pin.as_ref()).await?;
        self.logins.fetch_add(1, Relaxed);
        tokio::spawn(give_up(app.clone(), self.pace.offline, self.say.clone()));
        let done = self.keep_round(&app, &follower).await;
        app.logout();
        done
    }

    async fn keep_round(&self, app: &App, follower: &Follower) -> Result {
        let account = app.accounts().await?.into_iter().next().ok_or("no account")?;
        if account.is_demo != Some(true) {
            return Err("according to the server no demo account".into());
        }
        let a = account.account_id;
        let symbols = Core::symbols(app, &a).await?;
        let Some(other) = self.other_symbol(symbols.iter().map(|s| s.name.as_str())) else {
            self.not_seen("there is no second symbol");
            return Ok(());
        };
        let _watch = app.watch_depth(&a, std::slice::from_ref(&self.symbol)).await?;
        let look = async || app.depth(&a, &self.symbol).await;
        let start = Instant::now();
        while !(follower.knows() && look().await?.state == DepthState::Live) {
            if start.elapsed() > self.pace.whole {
                self.not_seen("there is no book to follow");
                return Ok(());
            }
            sleep(Duration::from_millis(50)).await;
        }

        let (start, corrected) = (Instant::now(), look().await?.corrected);
        let mut added = Some(app.watch_depth(&a, std::slice::from_ref(&other)).await?);
        let mut changed = None;
        // How long the book was not shown.
        let mut hidden = Duration::ZERO;
        let mut last = Instant::now();
        loop {
            if look().await?.state != DepthState::Live {
                hidden += last.elapsed();
            }
            last = Instant::now();
            if added.is_some() && start.elapsed() > self.pace.whole / 25 {
                added = None;
                changed = Some(Instant::now());
            }
            if changed.is_some_and(|c| !follower.since(c).is_empty() || c.elapsed() > self.pace.whole) {
                break;
            }
            sleep(Duration::from_millis(20)).await;
        }
        // The program hears of the book a moment after the follower.
        sleep(Duration::from_millis(200)).await;
        let corrected = look().await?.corrected - corrected;
        let books = follower.since(start);
        let changes: u32 = books.iter().map(|b| b.changes).sum();
        let anew = books.iter().any(|b| b.anew);
        // A new start may differ, as the market went on without being told.
        let differs = books.iter().any(|b| !b.anew && b.same == Some(false));
        (self.say)(&format!(
            "  {} whole books after {changes} changes, begun anew: {anew}, corrected: {corrected}, not shown for {:.1} s",
            books.len(),
            hidden.as_secs_f64()
        ));
        if books.is_empty() {
            self.not_seen("no whole book came to compare with");
            return Ok(());
        }
        self.expect("the book is shown all the time while the list changes", hidden.is_zero());
        const RIGHT: &str = "the next whole book is what was shown until then";
        if corrected > 0 || differs {
            self.fail(&format!("{RIGHT}. It was not, so books must not go on with this broker"));
        } else if changes == 0 && !anew {
            self.not_seen("nothing changed before the next whole book, so it proves nothing");
        } else {
            self.expect(RIGHT, true);
        }
        Ok(())
    }

    /// What this run left in the history, and payments.
    async fn history(&self, begun: i64) -> Result {
        self.begin(HISTORY);
        let own = self.own.lock().unwrap().clone();
        let deals: Vec<_> = self.deals().await?.into_iter().filter(|d| own.contains(&d.position)).collect();
        let (opened, closed): (Vec<_>, Vec<_>) = deals.iter().partition(|d| d.entry == DealEntry::In);
        if own.is_empty() {
            self.not_seen("deals and deleted orders, as this run sent nothing");
        } else {
            let sum = |deals: &[&Deal]| deals.iter().map(|d| d.volume).sum::<f64>();
            let what = format!("{} deals that open and {} that close, with equal lots", opened.len(), closed.len());
            self.expect(&what, !opened.is_empty() && (sum(&opened) - sum(&closed)).abs() < 1e-7);
        }
        // The clock of the server is some hours ahead.
        let recent = past(&self.app, &self.a, begun - 86_400, crate::now() + 86_400).await?;
        let deleted = self.deleted.lock().unwrap().clone();
        if !own.is_empty() && deleted.is_empty() {
            self.not_seen("deleted orders, as none was deleted");
        } else if !deleted.is_empty() {
            let found = deleted.iter().filter(|t| recent.deleted.contains(t)).count();
            self.expect(&format!("{found} of {} deleted orders", deleted.len()), found == deleted.len());
        }
        let long = past(&self.app, &self.a, begun - PAYMENTS, crate::now() + 86_400).await?;
        let days = PAYMENTS / 86_400;
        if long.deposits + long.withdrawals > 0 {
            let what = format!("{} deposits and {} withdrawals in {days} days", long.deposits, long.withdrawals);
            self.expect(&what, true);
        } else {
            self.not_seen(&format!("payments, there was none in {days} days"));
        }
        Ok(())
    }

    fn summary(&self, tidy: bool) {
        (self.say)("=== Result");
        let tallies = self.tallies.lock().unwrap();
        for part in ALL {
            let t = tallies.get(part).copied().unwrap_or_default();
            let word = match t {
                Tally { failed: 1.., .. } => "ERROR",
                Tally { ok: 1.., unseen: 0, .. } => "ok",
                Tally { ok: 1.., .. } => "partly checked",
                _ => "not checked",
            };
            (self.say)(&format!("{word:<15} {part}"));
        }
        (self.say)(if tidy {
            "Nothing of this run is open any more."
        } else {
            "SOMETHING MAY STILL BE OPEN, see above what to do in MetaTrader."
        });
    }

    async fn steps(&self) -> Result {
        let set = |sl: Change, tp: Change| Modify { price: None, sl, tp, only_tighter: false };
        let shift = |v: Option<f64>, pips: f64| self.round(v.unwrap_or_default() + pips * self.pip);

        self.title(CHANGES)?;
        let first = self.open(Side::Buy, LOTS).await?;
        let (positions, _) = self.read().await?;
        let p = positions.into_iter().find(|p| p.ticket == first).ok_or("the position is missing")?;
        let (sl, tp) = (shift(p.sl, 10.0), shift(p.tp, 10.0));
        self.modify(&first, set(Change::Set(sl), Change::Keep)).await?;
        let is = |sl, tp| {
            let t = first.clone();
            move |r: &Read| find(r, &t).is_some_and(|p| (p.sl, p.tp) == (sl, tp))
        };
        self.until("the new SL is in the list, TP unchanged", SHOWS_UP, is(Some(sl), p.tp)).await?;
        self.modify(&first, set(Change::Keep, Change::Set(tp))).await?;
        self.until("the new TP is in the list, SL unchanged", SHOWS_UP, is(Some(sl), Some(tp))).await?;
        self.modify(&first, set(Change::Clear, Change::Keep)).await?;
        self.until("SL is removed", SHOWS_UP, is(None, Some(tp))).await?;
        self.modify(&first, set(Change::Set(sl), Change::Keep)).await?;
        self.until("SL is set again", SHOWS_UP, is(Some(sl), Some(tp))).await?;

        self.title(SEVERAL)?;
        let second = self.open(Side::Sell, LOTS).await?;
        self.log_in_again().await?;
        let third = self.open(Side::Buy, LOTS).await?;

        self.title(PENDING)?;
        let q = self.quote().await?;
        let far = 200.0 * self.pip;
        let limit = self.order(Side::Buy, OrderKind::Limit, Some(q.ask - far), q.ask - far);
        let stop = self.order(Side::Buy, OrderKind::Stop, Some(q.ask + far), q.ask + far);
        let under = q.bid - far;
        let mut both = self.order(Side::Sell, OrderKind::StopLimit, Some(under), under + 10.0 * self.pip);
        both.stop_limit_price = Some(self.round(under + 10.0 * self.pip));
        let mut waiting = vec![];
        for order in [limit, stop, both] {
            let (kind, price, sl, tp) = (order.kind, order.price.unwrap_or_default(), order.sl, order.tp);
            let ticket = self.place(order).await?;
            let is = |price: f64, sl: Option<f64>, tp: Option<f64>| {
                let t = ticket.clone();
                move |r: &Read| {
                    let o = r.1.iter().find(|o| o.ticket == t);
                    o.is_some_and(|o| o.kind == kind && (o.price, o.sl, o.tp) == (price, sl, tp))
                }
            };
            self.until(&format!("{kind:?} is in the list"), SHOWS_UP, is(price, sl, tp)).await?;
            let moved = self.round(price + 5.0 * self.pip);
            // Its limit stays, so the trigger must not pass it.
            self.modify(&ticket, Modify { price: Some(moved), ..Modify::default() }).await?;
            self.until(&format!("{kind:?}: new price"), SHOWS_UP, is(moved, sl, tp)).await?;
            let new_sl = shift(sl, if kind == OrderKind::StopLimit { 5.0 } else { -5.0 });
            self.modify(&ticket, set(Change::Set(new_sl), Change::Clear)).await?;
            self.until(&format!("{kind:?}: new SL, TP removed"), SHOWS_UP, is(moved, Some(new_sl), None)).await?;
            waiting.push(ticket);
        }
        let (positions, orders) = self.log_in_again().await?;
        let own = |t: &String| self.is_own(t);
        let counts =
            (positions.iter().filter(|p| own(&p.ticket)).count(), orders.iter().filter(|o| own(&o.ticket)).count());
        self.expect("three positions and three orders at once after a new login", counts == (3, 3));
        for ticket in &waiting {
            self.cancel(ticket).await?;
        }

        self.title(TRIGGER)?;
        self.close(&second).await?;
        self.close(&third).await?;
        let buy = self.place_near(Side::Buy).await?;
        let sell = self.place_near(Side::Sell).await?;
        self.triggered(&[&buy, &sell]).await?;
        for ticket in [&buy, &sell] {
            self.cancel_or_close(ticket).await?;
        }

        self.title(PART)?;
        let half = self.open(Side::Buy, DOUBLE).await?;
        let done = self.send(self.app.close(&self.a, &Actor::User, &half, Some(LOTS))).await?;
        self.expect("part closed", done.status == OrderStatus::Filled && done.volume == Some(LOTS));
        let rest = |r: &Read| find(r, &half).is_some_and(|p| p.volume == LOTS && p.sl.is_some());
        self.until("the other half stays open with SL", SHOWS_UP, rest).await?;

        self.title(CLOSE)?;
        self.close(&half).await?;
        self.close(&first).await?;

        self.title(REFUSAL)?;
        let q = self.quote().await?;
        let wrong = OrderRequest {
            sl: Some(self.round(q.ask + 50.0 * self.pip)),
            tp: None,
            ..self.order(Side::Buy, OrderKind::Market, None, q.bid)
        };
        match self.try_place(wrong).await {
            Ok(r) => {
                self.expect(&format!("refused with code {:?}", r.retcode), r.status == OrderStatus::Rejected);
            }
            // Anything else than a refusal ends the run.
            Err(e) if !e.is::<ApiError>() => return Err(e),
            Err(e) => self.expect(&format!("The app itself refused it: {e}"), true),
        }
        Ok(())
    }

    /// Looks for orders without a ticket by the comment that only they can have.
    fn find_lost(&self, (positions, orders): &Read) {
        let mut lost = self.lost.lock().unwrap();
        let all = || {
            let positions = positions.iter().map(|p| (&p.ticket, &p.comment));
            positions.chain(orders.iter().map(|o| (&o.ticket, &o.comment)))
        };
        lost.retain(|mark| {
            let is = |c: &str| c.starts_with("TU") && c.split_once(' ').is_some_and(|(_, own)| own == mark);
            let found: Vec<&String> = all()
                .filter(|(t, c)| !self.before.contains(*t) && c.as_deref().is_some_and(is))
                .map(|(t, _)| t)
                .collect();
            let [ticket] = found[..] else { return true };
            (self.say)(&format!("Unsettled order found again by its comment: {ticket}"));
            self.own.lock().unwrap().insert(ticket.clone());
            false
        });
    }

    /// Takes back an order that the market may reach at any moment.
    async fn cancel_or_close(&self, ticket: &str) -> Result {
        if self.read().await?.1.iter().any(|o| o.ticket == ticket) {
            match self.send(self.app.cancel(&self.a, &Actor::User, ticket)).await {
                Ok(done) => {
                    (self.say)(&format!("Deleting: {}", result_line(&done)));
                    if done.status == OrderStatus::Placed {
                        self.deleted.lock().unwrap().insert(ticket.into());
                    }
                }
                Err(e) => (self.say)(&format!("Deleting: {e}")),
            }
        }
        let gone = |r: &Read| r.1.iter().all(|o| o.ticket != ticket);
        self.adopt(&self.read().await?).await;
        let read = self.until(&format!("order {ticket} is gone from the list"), SHOWS_UP, gone).await?;
        // It becomes a position with the same ticket.
        if let Some(p) = find(&read, ticket) {
            self.expect("the triggered position still has its SL", p.sl.is_some());
            self.close(ticket).await?;
        }
        Ok(())
    }

    async fn cancel(&self, ticket: &str) -> Result {
        if !self.is_own(ticket) {
            return Err("not a ticket of this run".into());
        }
        let done = self.send(self.app.cancel(&self.a, &Actor::User, ticket)).await?;
        self.expect("deletion accepted", done.status == OrderStatus::Placed);
        if done.status == OrderStatus::Placed {
            self.deleted.lock().unwrap().insert(ticket.into());
        }
        let gone = |r: &Read| r.1.iter().all(|o| o.ticket != ticket);
        self.until(&format!("order {ticket} is gone from the list"), SHOWS_UP, gone).await?;
        Ok(())
    }

    /// Everything with the mark of this run belongs to it, also under a ticket
    /// that nobody told. So does a position that one of its orders opened.
    async fn adopt(&self, (positions, orders): &Read) {
        let ours = |c: &Option<String>| c.as_deref().is_some_and(|c| self.is_marked(c));
        let positions = positions.iter().map(|p| (&p.ticket, &p.comment));
        let marked = positions.chain(orders.iter().map(|o| (&o.ticket, &o.comment)));
        let mut found: Vec<String> = marked.filter(|(_, c)| ours(c)).map(|(t, _)| t.clone()).collect();
        found.extend(self.by_deals().await.unwrap_or_default().into_keys());
        for ticket in found {
            if !self.before.contains(&ticket) && self.own.lock().unwrap().insert(ticket.clone()) {
                (self.say)(&format!("Also belongs to this run: {ticket}"));
            }
        }
    }

    fn is_marked(&self, comment: &str) -> bool {
        let mark = format!("{}-", self.run);
        comment.starts_with("TU") && comment.split_once(' ').is_some_and(|(_, own)| own.starts_with(&mark))
    }

    /// The positions of this run that are open by the deals, which are current
    /// even if the list is not, each with a description.
    async fn by_deals(&self) -> Result<BTreeMap<String, String>> {
        let deals = self.deals().await?;
        let mut open = BTreeMap::new();
        for d in deals.iter().filter(|d| d.entry == DealEntry::In && !self.before.contains(&d.position)) {
            let marked = d.comment.as_deref().is_some_and(|c| self.is_marked(c));
            if !marked && !self.is_own(&d.order) && !self.is_own(&d.position) {
                continue;
            }
            let sum = |entry| -> f64 {
                deals.iter().filter(|x| x.position == d.position && x.entry == entry).map(|x| x.volume).sum()
            };
            let left = sum(DealEntry::In) - sum(DealEntry::Out);
            if left > 1e-7 {
                let side = if d.side == Side::Buy { "buy" } else { "sell" };
                let text = format!(
                    "{side} {left:.2} lots {} at {:.*}, comment {}",
                    d.symbol,
                    self.digits as usize,
                    d.price,
                    d.comment.as_deref().unwrap_or("-")
                );
                open.insert(d.position.clone(), text);
            }
        }
        Ok(open)
    }

    async fn deals(&self) -> Result<Vec<Deal>> {
        const DAY: i64 = 86_400_000;
        // The clock of the server is some hours ahead.
        let now = crate::now() * 1000;
        Ok(self.app.deals(&self.a, now - 2 * DAY, now + DAY).await?)
    }

    /// For the user, who has to do by hand what is not safe here.
    async fn tell_what_is_left(&self) {
        (self.say)("=== PLEASE DO THIS IN METATRADER NOW, do not start anything again before");
        let open = self.by_deals().await;
        let own = self.own.lock().unwrap().clone();
        let deleted = self.deleted.lock().unwrap().clone();
        match open {
            Ok(open) => {
                for (ticket, what) in &open {
                    (self.say)(&format!("Close position: ticket {ticket}, {what}"));
                }
                if !open.is_empty() {
                    (self.say)("If a ticket is missing there, tell it by comment, lots and opening price.");
                }
                // One with a deal was filled and is either above or closed.
                let filled = self.filled().await;
                for ticket in own.iter().filter(|t| !deleted.contains(*t) && !filled.contains(*t)) {
                    (self.say)(&format!("Delete order if it is still there: ticket {ticket}"));
                }
            }
            Err(e) => {
                (self.say)(&format!("The history cannot be read either ({e}). All of this can still be open:"));
                for ticket in own.iter().filter(|t| !deleted.contains(*t)) {
                    (self.say)(&format!("Close or delete if still there: ticket {ticket}"));
                }
            }
        }
        for mark in self.lost.lock().unwrap().iter() {
            (self.say)(&format!("Look for it and close it if it exists: comment ends with {mark}"));
        }
        (self.say)("Everything else on the account does not belong to this run.");
    }

    /// Orders and positions of this run that have deals.
    async fn filled(&self) -> BTreeSet<String> {
        let deals = self.deals().await.unwrap_or_default();
        deals.into_iter().flat_map(|d| [d.order, d.position]).collect()
    }

    /// Removes everything that this run opened, and proves it with a new login
    /// and with the deals.
    async fn tidy_up(&self) -> Result {
        *self.part.lock().unwrap() = TIDY;
        (self.say)("=== Tidying up, only own tickets");
        let mut trouble = None;
        for round in 0..3 {
            let mut read = self.read().await;
            if read.is_err() {
                (self.say)("The state is not certain, new login");
                self.wait_for_login().await;
                read = self.new_login().await;
            }
            let (positions, orders) = match read {
                Ok(read) => read,
                Err(e) => {
                    trouble = Some(e);
                    sleep(self.pace.logins * round).await;
                    continue;
                }
            };
            let read = (positions, orders);
            self.find_lost(&read);
            self.adopt(&read).await;
            // Orders first, or one could still be filled.
            for o in read.1.iter().filter(|o| self.is_own(&o.ticket)) {
                match self.settled(self.app.cancel(&self.a, &Actor::User, &o.ticket)).await {
                    Ok(done) if done.status == OrderStatus::Placed => {
                        self.deleted.lock().unwrap().insert(o.ticket.clone());
                    }
                    Ok(_) => {}
                    Err(e) => trouble = Some(e),
                }
            }
            for p in read.0.iter().filter(|p| self.is_own(&p.ticket)) {
                let _ = self.quote().await;
                trouble = self.settled(self.app.close(&self.a, &Actor::User, &p.ticket, None)).await.err().or(trouble);
            }
            let after = match self.log_in_again().await {
                Ok(after) => after,
                Err(e) => {
                    trouble = Some(e);
                    continue;
                }
            };
            self.find_lost(&after);
            self.adopt(&after).await;
            let all = after.0.iter().map(|p| &p.ticket).chain(after.1.iter().map(|o| &o.ticket));
            let left = all.filter(|t| self.is_own(t)).count();
            match (left, self.by_deals().await) {
                (0, Ok(open)) if open.is_empty() && self.lost.lock().unwrap().is_empty() => {
                    self.expect("After a new login nothing of this run is left", true);
                    return Ok(());
                }
                (0, Ok(open)) if open.is_empty() => {
                    trouble = Some("an order stayed unsettled and cannot be found, it can be open nevertheless".into());
                }
                (n, Ok(open)) => {
                    trouble = Some(format!("{} own entries are still open", n.max(open.len())).into());
                }
                (_, Err(e)) => trouble = Some(e),
            }
        }
        Err(trouble.unwrap_or_else(|| "unknown reason".into()))
    }
}

/// What there is, without prices.
fn tickets((positions, orders): &Read) -> BTreeSet<(String, String)> {
    let positions = positions.iter().map(|p| (p.ticket.clone(), p.volume.to_string()));
    positions.chain(orders.iter().map(|o| (o.ticket.clone(), o.volume.to_string()))).collect()
}

fn find<'a>(read: &'a Read, ticket: &str) -> Option<&'a Position> {
    read.0.iter().find(|p| p.ticket == ticket)
}

/// Everything but prices of the market and money.
fn essence((positions, orders): &Read) -> BTreeSet<String> {
    let positions = positions.iter().map(|p| format!("{} {} {:?} {:?}", p.ticket, p.volume, p.sl, p.tp));
    let orders = orders
        .iter()
        .map(|o| format!("{} {} {} {:?} {:?} {:?}", o.ticket, o.volume, o.price, o.stop_limit_price, o.sl, o.tp));
    positions.chain(orders).collect()
}

#[cfg(test)]
mod tests {
    use lumenview_core::Simulator;
    use mt5_sim::wire::DealRecord;
    use mt5_sim::{Changes, Config, DepthList, ListLayout, LoginMode, PendingNews, Server, Trading};

    use super::*;

    const WAITS: &str = "Waiting up to";

    async fn demo() -> Arc<Server> {
        let sim = Server::start(Config::demo(1000, "simulation")).await.unwrap();
        // The outcome must not depend on invented prices.
        sim.set_price("EURUSD", 1.128, 1.1281);
        Arc::new(sim)
    }

    /// `hear` gets every line and tells whether to end the run.
    async fn run_with(
        sim: &Server,
        unclear: Duration,
        hear: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> (Result, String) {
        run_all(sim, false, unclear, hear).await
    }

    async fn run_all(
        sim: &Server,
        whole: bool,
        unclear: Duration,
        hear: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> (Result, String) {
        let lines = Arc::new(Mutex::new(vec![]));
        let (sink, logins) = (lines.clone(), Arc::new(AtomicU32::new(0)));
        let count = logins.clone();
        let ended = Arc::new(AtomicBool::new(false));
        let end = ended.clone();
        let say: lumenview_core::diagnosis::Sink = Arc::new(move |l: &str| {
            if hear(l) {
                end.store(true, Relaxed);
            }
            count.fetch_add(u32::from(l == "Logged in again"), Relaxed);
            sink.lock().unwrap().push(l.to_owned());
        });
        let simulator = Some(Simulator { server: "Sim-Demo".into(), address: sim.addr() });
        let follower = Follower::default();
        let dir = tempfile::tempdir().unwrap();
        let unreadable = Some(keep_unreadable(dir.path().join("new"), say.clone()));
        let app = App::new(Options {
            simulator: simulator.clone(),
            diagnosis: Some(say.clone()),
            unreadable,
            raw_depth: Some(follower.sink()),
            depth_rest: Duration::ZERO,
            // Measures how long a book is unknown without it.
            keep_depth: None,
            ..Options::default()
        })
        .unwrap();
        let mut pin = None;
        let login = || app.login("Sim-Demo", 1000, String::from("simulation").into());
        if let Err(Error::Certificate(c)) = login().await {
            app.trust("Sim-Demo", &c.sha256).unwrap();
            pin = Some(c.sha256.clone());
            login().await.unwrap();
        }
        let options = Options { simulator, diagnosis: Some(say.clone()), ..Options::default() };
        let second = Second::new(options, "Sim-Demo", 1000, String::from("simulation").into(), pin).unwrap();
        let pace = Pace {
            logins: Duration::from_millis(200),
            triggers: Duration::from_secs(3),
            unclear,
            near: 1.0,
            offline: Duration::from_secs(6),
            whole: Duration::from_secs(4),
            rate: Duration::from_secs(5),
        };
        let done = check(app, "EURUSD", whole.then_some(Whole { follower, second }), pace, say, logins, ended).await;
        let lines = lines.lock().unwrap().join("\n");
        let kept: Vec<_> = std::fs::read_dir(dir.path().join("new")).into_iter().flatten().flatten().collect();
        // A message about a change can be unreadable too, that is another line.
        assert_eq!(kept.is_empty(), !lines.lines().any(|l| l == "  UNREADABLE"), "{lines}");
        for file in kept {
            let (path, meta) = (file.path(), file.metadata().unwrap());
            assert!(lines.contains(path.to_str().unwrap()) && meta.len() > 0, "{path:?}\n{lines}");
            assert_eq!(std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777, 0o600);
        }
        (done, lines)
    }

    /// From this line on the simulator behaves like this. The price goes to the
    /// orders when the run waits for it.
    async fn from_line(at: &'static str, unclear: Duration, trading: Trading) -> (Result, String, Arc<Server>) {
        let sim = demo().await;
        sim.foreign_position("EURUSD", true, 0.02);
        let same = sim.clone();
        let hear = move |line: &str| {
            if line.contains(at) {
                same.set_trading(trading.clone());
            } else if line.contains("=== Tidying up") {
                same.set_trading(Trading { own_comments: trading.own_comments, ..Trading::default() });
            }
            if line.contains(WAITS) {
                same.set_price("EURUSD", 1.1278, 1.1279);
            }
            false
        };
        let (done, text) = run_with(&sim, unclear, hear).await;
        (done, text, sim)
    }
    const LONG: Duration = Duration::from_secs(20);

    #[tokio::test]
    async fn the_whole_run_against_the_simulator() {
        let (done, text, sim) = from_line("=== 1.", LONG, Trading::default()).await;
        assert!(done.is_ok(), "{done:?}\n{text}");
        assert!(
            text.contains("Open before and not to be touched: 1 entries")
                && text.contains("nothing of this run is left")
        );
        assert!(text.contains("[ok] an order was triggered") && text.contains("0 deviations, 0 not checked"));
        // Neither the balance nor the account.
        let secret = |w: &str| ["1000", "10000", "simulation"].contains(&w);
        assert!(!text.split(|c: char| !c.is_alphanumeric()).any(secret));
        assert!(sim.trades().len() <= MAX_SENT as usize);
    }

    /// A payment from last week, as an account of a broker has one.
    fn with_payments() -> Config {
        let time = (crate::now() - 7 * 86_400) as u32;
        let paid = |ticket, profit| DealRecord { ticket, time, kind: 2, profit, ..DealRecord::default() };
        Config {
            deals: vec![paid(1, 10_000.0), paid(2, -25.0)],
            depth_check: Duration::from_secs(1),
            ..Config::demo(1000, "simulation")
        }
    }

    #[tokio::test]
    async fn the_demo_test_checks_everything_and_ends_with_a_list() {
        let sim = Arc::new(Server::start(with_payments()).await.unwrap());
        sim.set_price("EURUSD", 1.128, 1.1281);
        let foreign = sim.foreign_position("EURUSD", true, 0.02);
        let same = sim.clone();
        let hear = move |line: &str| {
            if line.contains(WAITS) {
                same.set_price("EURUSD", 1.1278, 1.1279);
            }
            false
        };
        let (done, text) = run_all(&sim, true, LONG, hear).await;
        assert!(done.is_ok(), "{done:?}\n{text}");
        let result = text.split("=== Result").nth(1).unwrap();
        for part in ALL {
            assert!(result.contains(&format!("{:<15} {part}", "ok")), "{part}\n{text}");
        }
        assert!(result.contains("Nothing of this run is open any more."));
        assert!(text.contains("1 deposits and 1 withdrawals"), "{text}");
        let secret = |w: &str| ["1000", "10000", "simulation"].contains(&w);
        assert!(!text.split(|c: char| !c.is_alphanumeric()).any(secret));
        let (positions, orders) = sim.open();
        assert!(positions.len() == 1 && positions[0].ticket == foreign && orders.is_empty());
        assert!(sim.trades().len() <= MAX_SENT as usize);
    }

    #[tokio::test]
    async fn it_tells_whether_a_book_may_go_on_while_the_list_changes() {
        for (list, right) in [(DepthList::GoesOn, true), (DepthList::Loses, false)] {
            let config = Config { depth_list: list, tick_every: Duration::from_millis(100), ..with_payments() };
            let sim = Arc::new(Server::start(config).await.unwrap());
            sim.set_price("EURUSD", 1.128, 1.1281);
            let same = sim.clone();
            let hear = move |line: &str| {
                if line.contains(WAITS) {
                    same.set_price("EURUSD", 1.1278, 1.1279);
                }
                false
            };
            let (done, text) = run_all(&sim, true, LONG, hear).await;
            let part = text.split(&format!("=== {KEEPING}")).nth(1).unwrap().split("=== Result").next().unwrap();
            assert_eq!(!part.contains("[DEVIATION]"), right, "{list:?}\n{text}");
            assert_eq!(done.is_ok(), right, "{list:?}\n{text}");
            if right {
                assert!(
                    part.contains("[ok] the book is shown all the time") && part.contains("[ok] the next"),
                    "{part}"
                );
            }
        }
    }

    /// The first prices come late, so the rate for the value of a move does too.
    #[tokio::test]
    async fn it_waits_for_the_rate_and_names_what_is_missing() {
        for (quiet, expected) in [
            (3, "[ok] contract with volumes, price steps and the value of a move, complete after"),
            (3600, "this is still missing: the value of a move, for which an exchange rate is needed"),
        ] {
            let quiet = Duration::from_secs(quiet);
            let sim = Server::start(Config { quiet, ..with_payments() }).await.unwrap();
            let done = tokio::time::timeout(
                Duration::from_secs(12),
                run_all(&sim, true, LONG, |line| line.contains("contract")),
            );
            // Without a price the run would go on waiting.
            if let Ok((_, text)) = done.await {
                assert!(text.contains(expected), "{text}");
            } else {
                panic!("it did not stop: {expected}");
            }
            assert!(sim.trades().is_empty());
        }
    }

    /// A stop right after the reading, so nothing is sent.
    #[tokio::test]
    async fn it_measures_whether_a_new_list_leaves_a_gap() {
        for (list, result) in [
            (DepthList::GoesOn, "4 of 4 rounds without a gap, 0 with a gap, 0 times"),
            (DepthList::Loses, "0 of 4 rounds without a gap, 4 with a gap, 0 times"),
            (DepthList::Fresh, "0 of 4 rounds without a gap, 0 with a gap, 4 times"),
        ] {
            let config = Config { depth_list: list, tick_every: Duration::from_millis(100), ..with_payments() };
            let sim = Server::start(config).await.unwrap();
            let (_, text) = run_all(&sim, true, LONG, |line| line.starts_with("[ok] measured")).await;
            assert!(text.contains(result), "{list:?}\n{text}");
            assert!(sim.trades().is_empty());
        }
    }

    fn flags(sim: &Server, dir: &tempfile::TempDir, pin: Option<String>) -> Flags {
        let args = ["demo-test", "--confirm-demo-order", "--server", "Sim-Demo", "--host", &sim.addr()];
        let mut flags = crate::parse(args.map(Into::into)).unwrap().1;
        (flags.pin, flags.raw) = (pin, Some(dir.path().join("log")));
        flags
    }

    fn env(password: &str) -> EnvLogin {
        EnvLogin { login: Some(1000), password: Some(password.to_owned().into()), ..EnvLogin::default() }
    }

    /// Too many wrong logins could lock an account.
    #[tokio::test]
    async fn a_refused_login_is_tried_once_and_the_password_needs_the_right_certificate() {
        let (sim, dir) = (demo().await, tempfile::tempdir().unwrap());
        let e = run(&flags(&sim, &dir, None), env("simulation"), true).await.unwrap_err().to_string();
        assert_eq!(sim.logins(), 0);
        let pin = e.rsplit(' ').next().unwrap().to_owned();
        assert!(e.contains("not confirmed") && pin.len() == 64, "{e}");
        let known = flags(&sim, &dir, Some(pin));
        run(&known, env("mistyped"), true).await.unwrap_err();
        sleep(Duration::from_secs(3)).await;
        assert_eq!(sim.logins(), 1);
        sim.set_login(LoginMode::HangUp);
        run(&known, env("mistyped"), true).await.unwrap_err();
        sleep(Duration::from_secs(3)).await;
        assert_eq!(sim.logins(), 2);
        assert!(sim.trades().is_empty());
        let log = std::fs::read_to_string(dir.path().join("log")).unwrap();
        assert!(log.contains("The login did not work") && !log.contains("mistyped") && !log.contains("1000"), "{log}");
    }

    /// The first new login of the run fails. An order is open then.
    #[tokio::test]
    async fn after_a_refused_new_login_nothing_more_is_tried_and_the_user_is_told() {
        for (mode, most) in [(LoginMode::Refuse, 2), (LoginMode::HangUp, 6)] {
            let sim = demo().await;
            let same = sim.clone();
            let hear = move |line: &str| {
                if line.contains("=== 2.") {
                    same.set_login(mode);
                }
                false
            };
            let (done, text) = run_all(&sim, true, LONG, hear).await;
            let logins = sim.logins();
            assert!(done.is_err() && (2..=most).contains(&logins), "{logins} logins\n{text}");
            sleep(Duration::from_secs(5)).await;
            assert_eq!(sim.logins(), logins, "a login after the end");
            let result = text.split("=== Result").nth(1).unwrap();
            assert!(result.contains("SOMETHING MAY STILL BE OPEN") && result.contains("not checked"), "{text}");
            for p in sim.open().0 {
                assert!(text.contains(&format!("still there: ticket {}", p.ticket)), "{text}");
            }
        }
    }

    #[tokio::test]
    async fn the_simulator_of_the_command_line_is_on_this_computer() {
        assert!(here("X-Demo", "127.0.0.1:443").is_ok());
        assert!(here("X-Demo", "example.com:443").is_err() && here("X-Demo", "127.0.0.1.example.com:443").is_err());
    }

    /// Pending orders come after two positions, so this has every mixture.
    #[tokio::test]
    async fn the_whole_run_with_every_layout_of_the_list() {
        let one = async |list_layout| {
            let (done, text, _sim) =
                from_line("Logged in again", LONG, Trading { list_layout, ..Trading::default() }).await;
            assert!(done.is_ok(), "{list_layout:?} {done:?}\n{text}");
            assert!(text.contains("0 deviations, 0 not checked"), "{list_layout:?}\n{text}");
            assert!(text.contains("nothing of this run is left") && !text.contains("UNREADABLE"), "{text}");
            assert!(!text.contains("State unclear"), "a login for nothing\n{text}");
            let only = format!("layouts: [{list_layout:?}]");
            assert!(text.contains(&only), "never positions together with orders\n{text}");
        };
        let [a, b, c, d, e] = ListLayout::ALL.map(one);
        tokio::join!(a, b, c, d, e);
    }

    #[tokio::test]
    async fn a_price_that_stays_away_is_no_fault() {
        let sim = demo().await;
        let (done, text) = run_with(&sim, LONG, |_| false).await;
        assert!(done.is_ok() && text.contains("[not checked] an order was triggered"), "{text}");
        assert!(text.contains("0 deviations, 1 not checked") && text.contains("=== 8."), "{text}");
        assert!(text.contains("nothing of this run is left"), "{text}");
    }

    #[tokio::test]
    async fn a_reached_order_without_a_position_is_a_fault() {
        let trading = Trading { never_trigger: true, ..Trading::default() };
        let (done, text, _sim) = from_line(WAITS, LONG, trading).await;
        assert!(done.is_err() && text.contains("[DEVIATION] the price reached an order"), "{text}");
        assert!(text.contains("1 deviations, 0 not checked") && text.contains("=== 8."), "{text}");
        assert!(text.contains("nothing of this run is left"), "{text}");
    }

    #[tokio::test]
    async fn it_waits_for_a_price_after_every_login() {
        let quiet = Duration::from_secs(12);
        let sim = Server::start(Config { quiet, ..Config::demo(1000, "simulation") }).await.unwrap();
        sim.set_price("EURUSD", 1.128, 1.1281);
        let (_, text) = run_with(&sim, LONG, |l| l.contains("=== 6.")).await;
        assert!(text.contains("=== 6.") && text.contains("nothing of this run is left"), "{text}");
        // Only the stop that the test asked for.
        assert_eq!(text.matches("[DEVIATION]").count(), 1, "{text}");
    }

    #[tokio::test]
    async fn it_tidies_up_after_a_stop() {
        // Three positions and an order are open then.
        let sim = demo().await;
        let (done, text) = run_with(&sim, LONG, |l| l.contains("Limit: new price")).await;
        assert!(done.is_err() && text.contains("Stopped") && text.contains("nothing of this run is left"), "{text}");
    }

    #[tokio::test]
    async fn an_order_without_an_answer_is_found_by_its_comment() {
        // The core has no time to find it first.
        let trading = Trading { drop_on_trade: true, ..Trading::default() };
        let (done, text, sim) = from_line("=== 1.", Duration::ZERO, trading).await;
        assert!(done.is_err() && text.contains("found again by its comment"), "{text}");
        assert!(text.contains("nothing of this run is left"), "{text}");
        // One order and its close.
        assert_eq!(sim.trades().len(), 2, "{text}");
    }

    #[tokio::test]
    async fn an_order_that_nobody_finds_is_never_called_tidy() {
        let trading = Trading { drop_on_trade: true, own_comments: true, ..Trading::default() };
        let (done, text, sim) = from_line("=== 1.", Duration::ZERO, trading).await;
        assert!(done.is_err() && text.contains("please look in MetaTrader"), "{text}");
        assert!(!text.contains("nothing of this run is left"), "{text}");
        assert_eq!(sim.trades().len(), 1, "{text}");
    }

    #[tokio::test]
    async fn an_order_that_is_filled_while_it_is_deleted_is_closed() {
        let trading = Trading { fill_on_cancel: true, ..Trading::default() };
        let (done, text, _sim) = from_line("=== 5.", LONG, trading).await;
        assert!(done.is_ok() && text.contains(" 0 deviations"), "{text}");
    }

    /// Whatever a server does in another way than assumed: in the end nothing of
    /// the run is open, or the user is told each ticket. Foreign ones stay.
    #[tokio::test]
    async fn no_other_way_of_a_server_leaves_something_open_unsaid() {
        let t = Trading::default;
        let pending = |pending| Trading { pending, ..t() };
        let all: [(&str, Trading); 12] = [
            ("wide positions", Trading { wide_positions: true, ..t() }),
            ("no stops at login", Trading { stops_at_login: false, ..t() }),
            ("replaced", pending(PendingNews::Replaced)),
            ("bare", pending(PendingNews::Bare)),
            ("odd", pending(PendingNews::Odd)),
            ("untold", pending(PendingNews::Untold)),
            ("untold activation", Trading { untold_activation: true, ..t() }),
            ("new ticket for a part", Trading { part_gets_new_ticket: true, ..t() }),
            ("new ticket for a fill", Trading { fill_gets_new_ticket: true, ..t() }),
            ("confirmed first", Trading { confirm_first: true, ..t() }),
            ("no changes", Trading { changes: Changes::Missing, ..t() }),
            ("unreadable list", Trading { list_garbled: true, ..t() }),
        ];
        for (name, trading) in all {
            let sim = Arc::new(Server::start(Config { trading, ..Config::demo(1000, "simulation") }).await.unwrap());
            sim.set_price("EURUSD", 1.128, 1.1281);
            let foreign = sim.foreign_position("EURUSD", true, 0.02);
            let same = sim.clone();
            let hear = move |line: &str| {
                if line.contains(WAITS) {
                    same.set_price("EURUSD", 1.1278, 1.1279);
                }
                false
            };
            let (done, text) = run_with(&sim, LONG, hear).await;
            let (positions, orders) = sim.open();
            assert!(positions.iter().any(|p| p.ticket == foreign), "{name}\n{text}");
            let told = |p: &mt5_sim::Open| {
                let by_ticket = text.contains(&format!("ticket {}", p.ticket));
                // A server that changes tickets leaves only the comment.
                by_ticket || text.contains(&format!("comment {}", p.comment))
            };
            let left: Vec<_> = positions.iter().chain(&orders).filter(|p| p.ticket != foreign).collect();
            if name == "unreadable list" {
                assert!(sim.trades().is_empty() && format!("{done:?}").contains("Nothing was sent"), "{done:?}");
                continue;
            }
            println!("{name}: {} left, {done:?}", left.len());
            for l in
                text.lines().filter(|l| ["[DEV", "Close position", "Delete order"].iter().any(|w| l.starts_with(w)))
            {
                println!("    {l}");
            }
            if name == "new ticket for a fill" {
                assert!(text.contains("the position has another ticket"), "{text}");
            }
            assert!(left.iter().all(|p| told(p)), "{name}: {left:?}\n{text}");
            let tidy = text.contains("nothing of this run is left");
            assert_eq!(tidy, left.is_empty(), "{name}\n{text}");
            assert!(tidy || (done.is_err() && text.contains("IN METATRADER NOW")), "{name}\n{text}");
        }
    }

    #[tokio::test]
    async fn nothing_is_sent_without_a_demo_account_or_after_a_stop() {
        let sim = Server::start(Config { account_kind: 2, ..Config::demo(1000, "simulation") }).await.unwrap();
        assert!(run_with(&sim, LONG, |_| false).await.0.is_err() && sim.trades().is_empty());
        let sim = demo().await;
        assert!(run_with(&sim, LONG, |l| l.contains("Logged in again")).await.0.is_err() && sim.trades().is_empty());
    }
}
