//! One login: a task that owns the connection and everything it brings.
//!
//! The task is the only one that sends and receives. Others hand it work and
//! wait for the answer; if they stop waiting, the work still runs to its end,
//! so that an answer can never be taken for that of another question.

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use tokio::sync::{OwnedMutexGuard, mpsc, oneshot, watch};
use tokio::time::{Instant, sleep_until};

use crate::book::{Book, Depth, DepthState};
use crate::calendar::unix_ms;
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::model::{Account, Holdings, Instrument, Outcome, Quote, Side, Stop, Verdict};
use crate::transport::Link;
use crate::wire::{
    AccountRecord, Change, ChangeBody, ClientFrame, CodeClass, DepthRecord, Key, ServerFrame,
    TradeRequest, TradeResult, classify, command, quote_subscription, read_changes, read_quotes,
    read_result, read_short_answer, units_to_lots,
};

const HEARTBEAT: Duration = Duration::from_secs(3);
const SILENCE: Duration = Duration::from_secs(30);
/// The response time says nothing any more if the last echo is older.
const ECHO_AGE: Duration = Duration::from_secs(10);
/// Pause after a missing answer, so that a late one is not taken for the next.
const LATE_ANSWER: Duration = Duration::from_secs(3);
const RESULT_LIMIT: Duration = Duration::from_secs(15);
/// After this time the short answer to a trade request is enough.
const SHORT_RESULT: Duration = Duration::from_secs(3);
/// Prices older than this are not used for orders.
const PRICE_AGE: Duration = Duration::from_secs(60);
/// A break this soon after the first depth subscription of a symbol is blamed on
/// it. A server that only falls silent is noticed after [`SILENCE`].
pub(crate) const DEPTH_BLAME: Duration = Duration::from_secs(35);

/// What the client reports on its own.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A new quote of a followed symbol.
    Quote(Quote),
    /// The market depth of a followed symbol changed.
    Depth {
        /// Name of the symbol.
        symbol: String,
    },
    /// The connection is lost; the client connects again by itself.
    Lost {
        /// What happened.
        reason: String,
    },
    /// The connection is back and everything was loaded again.
    Back,
    /// The client gave up. Nothing follows after this.
    GaveUp {
        /// Why.
        reason: Error,
    },
    /// The client replaced the connection on purpose, to be sure about the
    /// positions. Quotes and candles of the gap may be missing, so load them
    /// again.
    Replaced,
    /// Something changed on the account: balance, positions or orders.
    AccountChanged,
}

/// Gets the events. It is called from the connection task and must not block.
pub type Listener = Arc<dyn Fn(Event) + Send + Sync>;

/// Watches the raw traffic, for diagnosis. Its methods must not block.
///
/// Bodies can hold balances, prices and tickets, but no password.
pub trait Observer: Send + Sync {
    /// A message that nobody asked for.
    fn unrequested(&self, _command: u16, _code: u8, _body: &[u8]) {}
    /// The answer to a login. Any other command than 28 is a refusal.
    fn login_answer(&self, _command: u16, _code: u8) {}
    /// An answer whose code is not 0. What that means is not known.
    fn unusual_code(&self, _command: u16, _code: u8) {}
    /// The first list of positions and orders after a login.
    fn first_list(&self, _body: &[u8]) {}
    /// Why the positions are not certain.
    fn not_certain(&self, _reason: &str) {}
}

/// What the caller wants to follow.
#[derive(Default)]
pub(crate) struct Wants {
    pub(crate) followed: Vec<String>,
    /// Symbols that something inside the client needs for a moment.
    pub(crate) needed: HashMap<String, usize>,
    pub(crate) depth: Vec<String>,
    /// Symbols whose depth is not subscribed any more.
    pub(crate) depth_refused: HashSet<String>,
    /// When the depth of a symbol was subscribed for the first time.
    depth_since: HashMap<String, Instant>,
}

impl Wants {
    /// The connection broke. That is taken as the answer to young subscriptions.
    pub(crate) fn blame_depth(&mut self, limit: Duration) {
        let young = self.depth_since.iter();
        let young = young.filter(|(_, since)| since.elapsed() <= limit);
        self.depth_refused
            .extend(young.map(|(symbol, _)| symbol.clone()));
    }
}

/// What all logins of one client share.
pub(crate) struct Hub {
    listener: Listener,
    observer: Option<Arc<dyn Observer>>,
    pub(crate) wants: Mutex<Wants>,
    /// Whether books outlive a change of the list of symbols.
    keep_books: bool,
    /// Ticks with every quote.
    pub(crate) quoted: watch::Sender<u64>,
    /// Ticks with every change of the account.
    pub(crate) changed: watch::Sender<u64>,
}

impl Hub {
    pub(crate) fn new(
        listener: Listener,
        observer: Option<Arc<dyn Observer>>,
        keep_books: bool,
    ) -> Self {
        Self {
            listener,
            observer,
            wants: Mutex::default(),
            keep_books,
            quoted: watch::Sender::new(0),
            changed: watch::Sender::new(0),
        }
    }

    /// A caller's code that panics must not end the connection.
    pub(crate) fn report(&self, event: Event) {
        let _ = catch_unwind(AssertUnwindSafe(|| (self.listener)(event)));
    }

    pub(crate) fn observe(&self, call: impl FnOnce(&dyn Observer)) {
        if let Some(observer) = &self.observer {
            let _ = catch_unwind(AssertUnwindSafe(|| call(&**observer)));
        }
    }
}

/// The symbols of one login.
#[derive(Default)]
pub(crate) struct Catalog {
    pub(crate) all: Vec<Instrument>,
    by_name: HashMap<String, usize>,
    by_number: HashMap<u32, usize>,
}

impl Catalog {
    pub(crate) fn new(all: Vec<Instrument>) -> Self {
        let mut catalog = Self::default();
        for (at, instrument) in all.iter().enumerate() {
            catalog.by_name.entry(instrument.name.clone()).or_insert(at);
            catalog.by_number.entry(instrument.number).or_insert(at);
        }
        catalog.all = all;
        catalog
    }

    pub(crate) fn named(&self, name: &str) -> Option<&Instrument> {
        self.by_name.get(name).map(|at| &self.all[*at])
    }

    fn numbered(&self, number: u32) -> Option<&Instrument> {
        self.by_number.get(&number).map(|at| &self.all[*at])
    }
}

struct LiveQuote {
    bid: Option<f64>,
    ask: Option<f64>,
    time: i64,
    received_at: i64,
    arrived: Instant,
}

/// Everything known during one login.
#[derive(Default)]
pub(crate) struct View {
    pub(crate) ledger: Ledger,
    pub(crate) account: Option<Account>,
    quotes: HashMap<u32, LiveQuote>,
    subscribed: Vec<u32>,
    /// Followed symbols as they were at the last look.
    followed: Vec<String>,
    books: HashMap<u32, Book>,
    depth_subscribed: Vec<u32>,
    response: Option<(Duration, Instant)>,
}

/// Runs right before a request is sent. An error stops it.
///
/// It sees the positions and orders of this moment and must not block.
pub type LastCheck = Box<dyn FnOnce(&Holdings) -> std::result::Result<(), String> + Send>;

/// Builds the request at the last moment, with the prices of that moment.
pub(crate) type Build = Box<dyn FnOnce(&View, &Catalog) -> Result<TradeRequest> + Send>;

pub(crate) struct TradeJob {
    pub(crate) build: Build,
    pub(crate) check: Option<LastCheck>,
    /// Held until no answer to this request can come any more.
    pub(crate) turn: OwnedMutexGuard<()>,
    pub(crate) reply: oneshot::Sender<Result<Outcome>>,
}

struct Question {
    command: u16,
    body: Vec<u8>,
    limit: Duration,
    reply: oneshot::Sender<std::result::Result<ServerFrame, Unanswered>>,
}

/// Why a question has no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unanswered {
    /// The connection ended. It may be asked again on the next one.
    Lost,
    TimedOut,
}

enum Task {
    /// End the connection.
    HangUp,
    Ask(Question),
    Trade(Box<TradeJob>),
    /// The wishes of the caller changed.
    Sync,
}

pub(crate) struct Session {
    pub(crate) id: u64,
    /// Time of the login, Unix seconds.
    pub(crate) started: i64,
    /// Code in the answer to the login.
    pub(crate) login_code: u8,
    inbox: mpsc::UnboundedSender<Task>,
    shared: Arc<Shared>,
    ended: watch::Receiver<Option<String>>,
}

struct Shared {
    hub: Arc<Hub>,
    catalog: OnceLock<Catalog>,
    view: Mutex<View>,
}

impl Shared {
    fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap()
    }
}

impl Session {
    /// Takes over a link that is logged in already.
    pub(crate) fn start(id: u64, login_code: u8, link: Link, key: Key, hub: Arc<Hub>) -> Self {
        let (inbox, tasks) = mpsc::unbounded_channel();
        let (end, ended) = watch::channel(None);
        let shared = Arc::new(Shared {
            hub,
            catalog: OnceLock::new(),
            view: Mutex::default(),
        });
        let now = Instant::now();
        let runner = Runner {
            link,
            key,
            shared: shared.clone(),
            slots: HashMap::new(),
            trade: None,
            heard: now,
            next_heartbeat: now,
            open_heartbeats: 0,
            measuring: None,
        };
        tokio::spawn(async move {
            let reason = runner.run(tasks).await;
            end.send_replace(Some(reason));
        });
        Self {
            id,
            started: unix_ms() / 1000,
            login_code,
            inbox,
            shared,
            ended,
        }
    }

    pub(crate) async fn ask(
        &self,
        command: u16,
        body: Vec<u8>,
        limit: Duration,
    ) -> std::result::Result<ServerFrame, Unanswered> {
        let (reply, answer) = oneshot::channel();
        let question = Question {
            command,
            body,
            limit,
            reply,
        };
        self.inbox
            .send(Task::Ask(question))
            .map_err(|_| Unanswered::Lost)?;
        answer.await.unwrap_or(Err(Unanswered::Lost))
    }

    /// Hands over a request. If it cannot be taken, nothing was sent.
    pub(crate) async fn trade(
        &self,
        build: Build,
        check: Option<LastCheck>,
        turn: OwnedMutexGuard<()>,
    ) -> Result<Outcome> {
        let (reply, answer) = oneshot::channel();
        let job = Box::new(TradeJob {
            build,
            check,
            turn,
            reply,
        });
        self.inbox
            .send(Task::Trade(job))
            .map_err(|_| no_connection())?;
        // The task answers every job it takes, so this is only a safeguard.
        answer.await.unwrap_or_else(|_| {
            Ok(Outcome::Unknown {
                reason: "the connection ended".into(),
            })
        })
    }

    pub(crate) fn sync(&self) {
        let _ = self.inbox.send(Task::Sync);
    }

    pub(crate) fn set_catalog(&self, catalog: Catalog) {
        let _ = self.shared.catalog.set(catalog);
    }

    pub(crate) fn catalog(&self) -> &Catalog {
        static EMPTY: OnceLock<Catalog> = OnceLock::new();
        self.shared
            .catalog
            .get()
            .unwrap_or_else(|| EMPTY.get_or_init(Catalog::default))
    }

    pub(crate) fn view(&self) -> MutexGuard<'_, View> {
        self.shared.view()
    }

    /// Waits until the connection is gone and tells why.
    pub(crate) async fn ended(&self) -> String {
        let mut ended = self.ended.clone();
        let reason = ended.wait_for(Option::is_some).await;
        reason
            .ok()
            .and_then(|reason| reason.clone())
            .unwrap_or_else(|| "the task ended".into())
    }

    pub(crate) fn hang_up(&self) {
        let _ = self.inbox.send(Task::HangUp);
    }

    /// Ends the connection and waits until it is gone.
    pub(crate) async fn disconnect(&self) {
        self.hang_up();
        self.ended().await;
    }

    pub(crate) fn has_ended(&self) -> bool {
        self.ended.borrow().is_some() || self.inbox.is_closed()
    }
}

pub(crate) fn no_connection() -> Error {
    Error::ConnectionFailed("there is no connection right now".into())
}

impl View {
    /// The latest price for an order, if it is recent enough.
    pub(crate) fn order_price(&self, number: u32, side: Side) -> Option<f64> {
        let quote = self.quotes.get(&number)?;
        let price = match side {
            Side::Buy => quote.ask,
            Side::Sell => quote.bid,
        };
        price.filter(|_| quote.arrived.elapsed() <= PRICE_AGE)
    }

    pub(crate) fn quote(&self, instrument: &Instrument) -> Option<Quote> {
        self.quotes.get(&instrument.number).map(|live| Quote {
            symbol: instrument.name.clone(),
            digits: instrument.digits,
            bid: live.bid,
            ask: live.ask,
            time: live.time,
            received_at: live.received_at,
        })
    }

    /// Positions and orders, with current prices where quotes are known.
    pub(crate) fn holdings(&self, catalog: &Catalog) -> Holdings {
        let mut holdings = self.ledger.holdings();
        for position in &mut holdings.positions {
            let quote = catalog
                .named(&position.symbol)
                .and_then(|i| self.quotes.get(&i.number));
            let price = quote.and_then(|quote| match position.side {
                Side::Buy => quote.bid,
                Side::Sell => quote.ask,
            });
            position.current_price = price.or(position.current_price);
        }
        holdings
    }

    pub(crate) fn depth(&self, instrument: &Instrument) -> Option<Depth> {
        self.depth_subscribed.contains(&instrument.number).then(|| {
            match self.books.get(&instrument.number) {
                Some(book) => book.view(&instrument.name, instrument.digits),
                None => Book::default().view(&instrument.name, instrument.digits),
            }
        })
    }

    pub(crate) fn response_time(&self) -> Option<Duration> {
        let (time, echo) = self.response?;
        (echo.elapsed() <= ECHO_AGE).then_some(time)
    }
}

impl Depth {
    /// A book without levels in the given state.
    pub(crate) fn empty(symbol: &str, state: DepthState) -> Self {
        Self {
            state,
            ..Book::default().view(symbol, 0)
        }
    }
}

/// Questions of one command: one is open, the others wait.
#[derive(Default)]
struct Slot {
    open: Option<(
        oneshot::Sender<std::result::Result<ServerFrame, Unanswered>>,
        Instant,
    )>,
    rest_until: Option<Instant>,
    waiting: VecDeque<Question>,
}

struct ActiveTrade {
    request: TradeRequest,
    /// Place in the ledger, to find the effect of the request.
    mark: u64,
    sent: Instant,
    /// Success code of the short answer.
    short: Option<u32>,
    /// Code of the short answer that says neither yes nor no.
    unclear: Option<u32>,
    /// `None` as soon as the caller has the outcome.
    reply: Option<oneshot::Sender<Result<Outcome>>>,
    /// Whether the short answer arrived.
    answered: bool,
    /// When the turn ends although the short answer never came.
    release: Option<Instant>,
    _turn: OwnedMutexGuard<()>,
}

struct Runner {
    link: Link,
    key: Key,
    shared: Arc<Shared>,
    slots: HashMap<u16, Slot>,
    trade: Option<ActiveTrade>,
    heard: Instant,
    next_heartbeat: Instant,
    open_heartbeats: u32,
    measuring: Option<Instant>,
}

/// Ends the loop of the task, with the reason.
struct Ended(String);

impl Runner {
    async fn run(mut self, mut tasks: mpsc::UnboundedReceiver<Task>) -> String {
        let reason = loop {
            let deadline = self.next_deadline();
            let step = tokio::select! {
                packet = self.link.incoming.recv() => match packet {
                    Some(packet) => {
                        self.receive(&packet);
                        Ok(())
                    }
                    None => Err(Ended("the server closed the connection".into())),
                },
                task = tasks.recv() => match task {
                    Some(task) => self.perform(task),
                    None => Err(Ended("the client ended the connection".into())),
                },
                () = sleep_until(deadline) => self.on_time(),
            };
            if let Err(Ended(reason)) = step {
                break reason;
            }
        };
        self.end(&reason);
        // Whatever still waits in the queue was never sent.
        tasks.close();
        while let Ok(task) = tasks.try_recv() {
            refuse(task);
        }
        reason
    }

    fn end(&mut self, reason: &str) {
        if let Some(trade) = &mut self.trade
            && let Some(reply) = trade.reply.take()
        {
            self.shared
                .view()
                .ledger
                .expect_unclear(&trade.request, trade.mark);
            let _ = reply.send(Ok(Outcome::Unknown {
                reason: reason.to_string(),
            }));
        }
        self.trade = None;
        // Dropping the open questions tells their askers.
        self.slots.clear();
        self.shared.view().books.values_mut().for_each(Book::lose);
    }

    fn send(&self, command: u16, body: Vec<u8>) -> std::result::Result<(), Ended> {
        let packet = ClientFrame::new(command, body).seal(&self.key);
        self.link
            .outgoing
            .send(packet)
            .map_err(|_| Ended("the connection is broken".into()))
    }

    fn next_deadline(&self) -> Instant {
        let slots = self.slots.values().flat_map(|slot| {
            let open = slot.open.as_ref().map(|(_, deadline)| *deadline);
            let rest = slot.rest_until.filter(|_| !slot.waiting.is_empty());
            [open, rest]
        });
        let trade = self
            .trade
            .as_ref()
            .map(|trade| match (trade.release, trade.short) {
                (Some(release), _) => release,
                (None, Some(_)) => trade.sent + SHORT_RESULT,
                (None, None) => trade.sent + RESULT_LIMIT,
            });
        slots
            .flatten()
            .chain(trade)
            .chain([self.next_heartbeat, self.heard + SILENCE])
            .min()
            .unwrap_or(self.next_heartbeat)
    }

    fn on_time(&mut self) -> std::result::Result<(), Ended> {
        let now = Instant::now();
        if now >= self.heard + SILENCE {
            return Err(Ended("the server has been silent for too long".into()));
        }
        if now >= self.next_heartbeat {
            self.send(command::HEARTBEAT, Vec::new())?;
            self.next_heartbeat = now + HEARTBEAT;
            if self.open_heartbeats == 0 {
                self.measuring = Some(now);
            }
            self.open_heartbeats += 1;
        }
        let mut ready = Vec::new();
        for (command, slot) in &mut self.slots {
            if slot
                .open
                .as_ref()
                .is_some_and(|(_, deadline)| now >= *deadline)
                && let Some((reply, _)) = slot.open.take()
            {
                let _ = reply.send(Err(Unanswered::TimedOut));
                slot.rest_until = Some(now + LATE_ANSWER);
            }
            ready.push(*command);
        }
        for command in ready {
            self.ask_next(command)?;
        }
        self.trade_on_time(now);
        Ok(())
    }

    fn perform(&mut self, task: Task) -> std::result::Result<(), Ended> {
        match task {
            Task::Ask(question) => {
                let command = question.command;
                self.slots
                    .entry(command)
                    .or_default()
                    .waiting
                    .push_back(question);
                self.ask_next(command)
            }
            Task::Sync => self.sync(),
            Task::HangUp => Err(Ended("the client ended the connection".into())),
            Task::Trade(job) => self.begin_trade(*job),
        }
    }

    fn ask_next(&mut self, command: u16) -> std::result::Result<(), Ended> {
        let now = Instant::now();
        let Some(slot) = self.slots.get_mut(&command) else {
            return Ok(());
        };
        if slot.open.is_some() || slot.rest_until.is_some_and(|until| now < until) {
            return Ok(());
        }
        slot.rest_until = None;
        let mut next = None;
        while let Some(question) = slot.waiting.pop_front() {
            if question.reply.is_closed() {
                continue;
            }
            slot.open = Some((question.reply, now + question.limit));
            next = Some(question.body);
            break;
        }
        next.map_or(Ok(()), |body| self.send(command, body))
    }

    /// Asks for the account without anybody waiting for it.
    fn refresh_account(&mut self) -> std::result::Result<(), Ended> {
        let (reply, answer) = oneshot::channel();
        // Keeps the question alive; the answer is stored when it arrives.
        tokio::spawn(answer);
        self.perform(Task::Ask(Question {
            command: command::ACCOUNT,
            body: Vec::new(),
            limit: Duration::from_secs(20),
            reply,
        }))
    }

    /// Brings the subscriptions in line with what is wanted.
    fn sync(&mut self) -> std::result::Result<(), Ended> {
        let Some(catalog) = self.shared.catalog.get() else {
            return Ok(());
        };
        let (quotes, depth, known) = {
            let mut wants = self.shared.hub.wants.lock().unwrap();
            let wants = &mut *wants;
            let mut view = self.shared.view();
            // Subscribed for a position before, so the next quote may take a while.
            let known: Vec<Quote> = wants
                .followed
                .iter()
                .filter(|name| !view.followed.contains(name))
                .filter_map(|name| {
                    let instrument = catalog.named(name)?;
                    let live = view.quotes.get(&instrument.number)?;
                    let recent = live.arrived.elapsed() <= PRICE_AGE;
                    recent.then(|| view.quote(instrument)).flatten()
                })
                .collect();
            view.followed.clone_from(&wants.followed);
            // Open positions need prices, too.
            let mut extra: Vec<&str> = wants.needed.keys().map(String::as_str).collect();
            extra.extend(view.ledger.symbols());
            extra.sort_unstable();
            let names = wants.followed.iter().map(String::as_str).chain(extra);
            let numbers = distinct(names, catalog);
            let quotes = (numbers != view.subscribed).then(|| {
                view.quotes.retain(|number, _| numbers.contains(number));
                view.subscribed.clone_from(&numbers);
                numbers
            });
            let refused = &wants.depth_refused;
            let wanted = wants.depth.iter().filter(|name| !refused.contains(*name));
            let numbers = distinct(wanted.map(String::as_str), catalog);
            let depth = (numbers != view.depth_subscribed).then(|| {
                // Whether the stream of a symbol goes on without a gap is up to
                // the server. If in doubt, every book starts with a full state again.
                let keep = self.shared.hub.keep_books;
                view.books
                    .retain(|number, _| keep && numbers.contains(number));
                view.depth_subscribed.clone_from(&numbers);
                for instrument in numbers.iter().filter_map(|n| catalog.numbered(*n)) {
                    wants
                        .depth_since
                        .entry(instrument.name.clone())
                        .or_insert_with(Instant::now);
                }
                numbers
            });
            (quotes, depth, known)
        };
        for quote in known {
            self.shared.hub.report(Event::Quote(quote));
        }
        if let Some(numbers) = quotes {
            self.send(command::SUBSCRIBE_QUOTES, quote_subscription(&numbers))?;
        }
        if let Some(numbers) = depth {
            self.send(command::SUBSCRIBE_DEPTH, quote_subscription(&numbers))?;
        }
        Ok(())
    }

    fn receive(&mut self, packet: &[u8]) {
        self.heard = Instant::now();
        let hub = self.shared.hub.clone();
        let Ok(frame) = ServerFrame::open(&self.key, packet) else {
            self.suspect("a message could not be read", true);
            // The balance may have changed. A broken link shows up by itself.
            let _ = self.refresh_account();
            return;
        };
        if frame.code != 0 {
            hub.observe(|o| o.unusual_code(frame.command, frame.code));
        }
        let requested = self
            .slots
            .get(&frame.command)
            .is_some_and(|slot| slot.open.is_some())
            || frame.command == command::HEARTBEAT
            || frame.command == command::TRADE && self.trade.is_some();
        if !requested {
            hub.observe(|o| o.unrequested(frame.command, frame.code, &frame.body));
        }
        // A failure to send shows up as a broken link at once, so it is not
        // handled here again.
        let _ = match frame.command {
            command::HEARTBEAT => {
                self.echo();
                Ok(())
            }
            command::QUOTES => {
                self.quotes(&frame.body);
                Ok(())
            }
            command::CHANGES => self.changes(&frame.body),
            command::TRADE => {
                self.short_answer(&frame.body);
                Ok(())
            }
            command::TRADE_RESULT => {
                self.trade_result(&frame.body);
                Ok(())
            }
            command::DEPTH => {
                self.depth(&frame.body);
                Ok(())
            }
            _ => self.answer(frame),
        };
    }

    fn answer(&mut self, frame: ServerFrame) -> std::result::Result<(), Ended> {
        let command = frame.command;
        let Some(slot) = self.slots.get_mut(&command) else {
            return Ok(());
        };
        // Also when nobody asked: then this was the late answer.
        slot.rest_until = None;
        if let Some((reply, _)) = slot.open.take() {
            if command == command::ACCOUNT
                && let Ok(record) = AccountRecord::from_answer(&frame.body)
            {
                self.shared.view().account = Some(record.into());
            }
            let _ = reply.send(Ok(frame));
        }
        self.ask_next(command)
    }

    fn echo(&mut self) {
        let now = Instant::now();
        self.open_heartbeats = self.open_heartbeats.saturating_sub(1);
        let mut view = self.shared.view();
        if let Some(sent) = self.measuring.take() {
            view.response = Some((now - sent, now));
        } else if let Some((_, echo)) = &mut view.response {
            *echo = now;
        }
    }

    /// The positions have to be compared before they count again.
    fn suspect(&mut self, why: &str, stops: bool) {
        self.shared.view().ledger.suspect(why, stops);
        self.shared.hub.changed.send_modify(|tick| *tick += 1);
        self.shared.hub.observe(|o| o.not_certain(why));
        self.shared.hub.report(Event::AccountChanged);
    }

    fn quotes(&mut self, body: &[u8]) {
        let (Some(catalog), Ok(records)) = (self.shared.catalog.get(), read_quotes(body)) else {
            return;
        };
        let received_at = unix_ms();
        let mut events = Vec::new();
        {
            let mut view = self.shared.view();
            for record in records {
                let Some(instrument) = catalog.numbered(record.symbol) else {
                    continue;
                };
                // The last ones of an earlier subscription.
                if !view.subscribed.contains(&record.symbol) {
                    continue;
                }
                let side = |bit: u32, points: f64| {
                    (record.fields & bit != 0 && points.is_finite() && points > 0.0)
                        .then(|| instrument.price(points))
                };
                let (bid, ask) = (side(1, record.bid), side(2, record.ask));
                let now = Instant::now();
                let live = view.quotes.entry(record.symbol).or_insert(LiveQuote {
                    bid: None,
                    ask: None,
                    time: 0,
                    received_at: 0,
                    arrived: now,
                });
                live.bid = bid.or(live.bid);
                live.ask = ask.or(live.ask);
                live.time = record.time.into();
                live.received_at = received_at;
                live.arrived = now;
                events.extend(view.quote(instrument));
            }
        }
        self.shared.hub.quoted.send_modify(|tick| *tick += 1);
        let followed: HashSet<String> = {
            let wants = self.shared.hub.wants.lock().unwrap();
            events
                .iter()
                .map(|q| &q.symbol)
                .filter(|s| wants.followed.contains(s))
                .cloned()
                .collect()
        };
        for quote in events
            .into_iter()
            .filter(|quote| followed.contains(&quote.symbol))
        {
            self.shared.hub.report(Event::Quote(quote));
        }
    }

    fn changes(&mut self, body: &[u8]) -> std::result::Result<(), Ended> {
        let catalog = self.shared.catalog.get();
        let known = |name: &str| match catalog {
            Some(catalog) => catalog.named(name).is_some(),
            // Before the symbol list any name may be right.
            None => !name.is_empty(),
        };
        let changes = read_changes(body).unwrap_or_default();
        if changes.is_empty() || changes.iter().any(|c| c.check(&known).is_err()) {
            // Nothing of the message counts. Only deal entries tell about stops.
            let deal = |change: &Change| matches!(change.body, ChangeBody::Deal { .. });
            let stops = changes.is_empty() || changes.iter().any(deal);
            self.suspect("a change could not be read", stops);
            return self.refresh_account();
        }
        let mut ask_account = false;
        {
            let mut view = self.shared.view();
            for change in changes {
                if let ChangeBody::Deal { deal, amounts, .. } = &change.body
                    && change.operation == 0
                {
                    let balance = crate::wire::balance_of(amounts);
                    if !deal.is_trade() || !balance.is_finite() {
                        ask_account = true;
                    } else if let Some(account) = &mut view.account {
                        account.balance = Some(balance);
                    }
                }
                view.ledger.apply(change);
            }
        }
        self.shared.hub.changed.send_modify(|tick| *tick += 1);
        self.shared.hub.report(Event::AccountChanged);
        if ask_account {
            self.refresh_account()?;
        }
        self.sync()
    }

    fn depth(&mut self, body: &[u8]) {
        let Some(catalog) = self.shared.catalog.get() else {
            return;
        };
        let received_at = unix_ms();
        let mut touched = Vec::new();
        {
            let mut view = self.shared.view();
            let view = &mut *view;
            match DepthRecord::read_all(body) {
                Ok(records) => {
                    for record in records {
                        if view.depth_subscribed.contains(&record.symbol) {
                            let book = view.books.entry(record.symbol).or_default();
                            book.apply(&record, received_at);
                            touched.push(record.symbol);
                        }
                    }
                }
                Err(_) => {
                    for (number, book) in &mut view.books {
                        book.lose();
                        touched.push(*number);
                    }
                }
            }
        }
        touched.dedup();
        for instrument in touched
            .into_iter()
            .filter_map(|number| catalog.numbered(number))
        {
            self.shared.hub.report(Event::Depth {
                symbol: instrument.name.clone(),
            });
        }
    }

    fn begin_trade(&mut self, job: TradeJob) -> std::result::Result<(), Ended> {
        // Look at everything that has arrived already before deciding.
        while let Ok(packet) = self.link.incoming.try_recv() {
            self.receive(&packet);
        }
        if job.reply.is_closed() {
            // The caller gave up before anything was sent.
            return Ok(());
        }
        if self.link.outgoing.is_closed() || self.link.incoming.is_closed() {
            let _ = job.reply.send(Err(no_connection()));
            return Ok(());
        }
        let prepared = self.prepare(job.build, job.check);
        let (request, mark) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                let _ = job.reply.send(Err(error));
                return Ok(());
            }
        };
        if let Err(ended) = self.send(command::TRADE, request.write()) {
            let _ = job.reply.send(Err(no_connection()));
            return Err(ended);
        }
        self.trade = Some(ActiveTrade {
            request,
            mark,
            sent: Instant::now(),
            short: None,
            unclear: None,
            reply: Some(job.reply),
            answered: false,
            release: None,
            _turn: job.turn,
        });
        Ok(())
    }

    fn prepare(&self, build: Build, check: Option<LastCheck>) -> Result<(TradeRequest, u64)> {
        let catalog = self.shared.catalog.get().ok_or_else(no_connection)?;
        if let Some(check) = check {
            let holdings = {
                let view = self.shared.view();
                if let Some(why) = view.ledger.uncertainty() {
                    return Err(Error::NotCertain(why));
                }
                view.holdings(catalog)
            };
            catch_unwind(AssertUnwindSafe(|| check(&holdings)))
                .unwrap_or_else(|_| Err("the check failed".into()))
                .map_err(Error::Stopped)?;
        }
        let view = self.shared.view();
        let mut request = build(&view, catalog)?;
        request.number = rand::random_range(1..=u32::MAX);
        Ok((request, view.ledger.mark()))
    }

    fn short_answer(&mut self, body: &[u8]) {
        let Some(trade) = &mut self.trade else { return };
        if trade.answered {
            return;
        }
        trade.answered = true;
        if trade.reply.is_none() {
            // The result came first. Now nothing is open any more.
            self.trade = None;
            return;
        }
        let Some(code) = read_short_answer(body) else {
            return;
        };
        match classify(code) {
            CodeClass::Refused => {
                let result = TradeResult {
                    code,
                    ..Default::default()
                };
                self.finish_trade(Ok(result));
            }
            CodeClass::Success => {
                trade.short = Some(code);
                self.trade_on_time(Instant::now());
            }
            // Wait for the real result.
            CodeClass::UnderWay => {}
            CodeClass::Unclear => trade.unclear = Some(code),
        }
    }

    fn trade_result(&mut self, body: &[u8]) {
        let Ok((request, result)) = read_result(body) else {
            self.suspect("the result of a trade could not be read", false);
            return;
        };
        let class = classify(result.code);
        if class == CodeClass::UnderWay {
            return;
        }
        let own = self.trade.as_ref().is_some_and(|trade| {
            trade.reply.is_some()
                && trade.request.number == request.number
                && trade.request.action == request.action
                && trade.request.symbol == request.symbol
        });
        if own {
            self.finish_trade(Ok(result));
            return;
        }
        // Of another program, or of an own request that nobody waits for any more.
        {
            let mut view = self.shared.view();
            match class {
                CodeClass::Success => view.ledger.expect(&request, &result, 0),
                CodeClass::Refused => view.ledger.forget(request.number),
                CodeClass::UnderWay | CodeClass::Unclear => {}
            }
        }
        self.shared.hub.changed.send_modify(|tick| *tick += 1);
    }

    fn trade_on_time(&mut self, now: Instant) {
        let Some(trade) = &self.trade else { return };
        if let Some(release) = trade.release {
            if now >= release {
                self.trade = None;
            }
        } else if let Some(code) = trade.short
            && now >= trade.sent + SHORT_RESULT
        {
            self.finish_trade(Ok(TradeResult {
                code,
                ..Default::default()
            }));
        } else if now >= trade.sent + RESULT_LIMIT {
            let reason = match trade.unclear {
                Some(code) => format!("only an answer with code {code} arrived in time"),
                None => "no result arrived in time".to_string(),
            };
            self.finish_trade(Err(reason));
        }
    }

    /// Gives the outcome to the caller and to the ledger.
    fn finish_trade(&mut self, result: std::result::Result<TradeResult, String>) {
        let Some(trade) = &mut self.trade else { return };
        let Some(reply) = trade.reply.take() else {
            return;
        };
        let result = result.and_then(|result| match classify(result.code) {
            CodeClass::Success | CodeClass::Refused => Ok(result),
            CodeClass::UnderWay | CodeClass::Unclear => Err(format!(
                "the server answered with code {}, which does not tell whether it was executed",
                result.code
            )),
        });
        {
            let ledger = &mut self.shared.view().ledger;
            match &result {
                Ok(result) if classify(result.code) == CodeClass::Success => {
                    ledger.expect(&trade.request, result, trade.mark);
                }
                Ok(_) => {}
                Err(_) => ledger.expect_unclear(&trade.request, trade.mark),
            }
        }
        self.shared.hub.changed.send_modify(|tick| *tick += 1);
        let outcome = match result {
            Ok(result) => Outcome::Verdict(verdict(result)),
            Err(reason) => Outcome::Unknown { reason },
        };
        let _ = reply.send(Ok(outcome));
        if trade.answered {
            self.trade = None;
        } else {
            // The short answer is still open. The next request has to wait for
            // it, or it would take it for its own.
            trade.release = Some(Instant::now() + LATE_ANSWER);
        }
    }
}

fn verdict(result: TradeResult) -> Verdict {
    let ticket = |ticket: u64| (ticket != 0).then_some(ticket);
    Verdict {
        code: result.code,
        ticket: ticket(result.order),
        deal: ticket(result.deal),
        lots: (result.volume > 0).then(|| units_to_lots(result.volume)),
        price: match Stop::read(result.price) {
            Stop::At(price) => Some(price),
            _ => None,
        },
        comment: result.comment.to_string(),
    }
}

/// Answers a task that came too late.
fn refuse(task: Task) {
    match task {
        Task::Ask(question) => {
            let _ = question.reply.send(Err(Unanswered::Lost));
        }
        Task::Trade(job) => {
            let _ = job.reply.send(Err(no_connection()));
        }
        Task::Sync | Task::HangUp => {}
    }
}

/// Numbers of the known symbols among `names`, each one once.
fn distinct<'a>(names: impl Iterator<Item = &'a str>, catalog: &Catalog) -> Vec<u32> {
    let mut seen = HashSet::new();
    names
        .filter_map(|name| catalog.named(name))
        .map(|instrument| instrument.number)
        .filter(|number| seen.insert(*number))
        .collect()
}
