//! Keeps the rules that the user has set for an account, for example those of
//! a prop firm: follows the account, remembers what no server tells, and holds
//! every new order against them.
//!
//! It runs in the program and not in the window, so that it also holds for an
//! AI and without a window. Only the user changes rules or ends a lock. It
//! never closes anything.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak, mpsc as threads};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use lumenview_analysis::{AccountRules, RiskSettings};
use lumenview_api::{Actor, ApiError, Core, Deal, ErrorCode, OrderRequest, PendingOrder, Position, Result, SymbolInfo};
use lumenview_core::{App, Batch, Gate, Standing};
use lumenview_prop::{
    Clock, DAY, Event, Limit, Market, Now, Open, Problem, Profile, Record, Status, Verdict, What, evaluate,
    judge_order, mismatch,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until, timeout};

use crate::calendar::Calendar;

const FILE: &str = "rules.json";
/// Less than the core waits for an answer, so that a refusal can be noted.
const CHECK_LIMIT: Duration = Duration::from_millis(900);
const CHECK_AGAIN: Duration = Duration::from_millis(25);
/// So long a balance that does not fit the deals may only be a trade that is
/// not completely here. After that it is a deposit or a wrong starting balance.
const SETTLED: Duration = Duration::from_secs(10);
const BETWEEN_READING: Duration = Duration::from_secs(2);
/// Right after a trade its deal is only a moment away, and an order may wait.
const SOON: Duration = Duration::from_millis(150);
const FRESH_DOUBT: Duration = Duration::from_secs(3);
const READING: Duration = Duration::from_secs(5);
/// The highest equity is written down this often, everything else at once.
const BETWEEN_SAVING: Duration = Duration::from_secs(30);
const BETWEEN_TELLING: Duration = Duration::from_secs(1);
/// Prices come more often than anyone could read, and a look goes through all deals.
const BETWEEN_LOOKS: Duration = Duration::from_millis(250);
/// While an order shows up the last numbers stay.
const PASSING: Duration = Duration::from_secs(3);
/// Another begin would only be a typing error.
const OLDEST: i64 = 3 * 366 * DAY;
const CENT: f64 = 0.01;
/// Digits of the id of an account.
const ID: usize = 32;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Kept {
    profile: Option<Profile>,
    record: Record,
    /// How far the server's clock was ahead of UTC, and when.
    clock: Option<(i64, i64)>,
    /// How it stood when it was last logged in, without the days.
    last: Option<Status>,
    /// Its rules were in a file that was damaged. No order goes out until the
    /// user has set them again or removed them.
    lost: bool,
}

type Accounts = BTreeMap<String, Kept>;

/// What the window always shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// `None`: not logged in.
    pub account_id: Option<String>,
    /// `None`: this account has no rules.
    pub profile: Option<Profile>,
    /// Without its days. `None`: the account is still being read.
    pub status: Option<Status>,
    /// When something was last noted in the log.
    pub noted: Option<i64>,
    /// The rules of this account are damaged. No order goes out until the user
    /// has set them again or removed them.
    pub unreadable: bool,
    /// The file cannot be written, so the next start would know less.
    pub unsaved: bool,
}

/// Everything about one account.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub profile: Option<Profile>,
    pub status: Option<Status>,
    /// The oldest first.
    pub log: Vec<Event>,
    pub unreadable: bool,
}

/// One line of the list of accounts.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub account_id: String,
    pub profile: Profile,
    pub locked: Option<Limit>,
    pub locked_until: Option<i64>,
    /// As of the last time it was logged in, see [`Status::at`].
    pub status: Option<Status>,
}

/// Volumes by ticket and the balance, all of them bit by bit.
type Trades = (Vec<(String, u64)>, u64);

/// The account that is logged in, as long as it is.
struct Live {
    account: String,
    deals: Option<Vec<Deal>>,
    /// What the account looked like when the deals were read.
    read: Option<Trades>,
    tried: Option<(Trades, Instant)>,
    /// A difference between balance and deals that has lasted.
    accepted: f64,
    doubt: Option<(f64, Instant)>,
    balance: f64,
    /// Something was open.
    busy: bool,
    certain_at: Option<Instant>,
    status: Option<Status>,
}

struct Shared {
    accounts: Accounts,
    path: Option<PathBuf>,
    /// The whole file. It stays as it is until the user decides something.
    unreadable: bool,
    writer: Writer,
    live: Option<Live>,
    saved: Instant,
    told: Instant,
}

struct Inner {
    app: App,
    shared: Mutex<Shared>,
    view: watch::Sender<View>,
    wake: mpsc::UnboundedSender<()>,
    calendar: Mutex<Option<Calendar>>,
}

#[derive(Clone)]
pub struct RuleBook(Arc<Inner>);

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn failed(code: ErrorCode, message: impl Into<String>) -> ApiError {
    ApiError::new(code, message)
}

fn write(path: &Path, content: &[u8]) -> io::Result<()> {
    let new = path.with_extension("json.tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&new)?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(new, path)
}

type Written = threads::Sender<io::Result<()>>;

/// Writes on a thread of its own, as a slow disk must not hold up the prices.
struct Writer {
    queue: Option<threads::Sender<(Vec<u8>, Option<Written>)>>,
    thread: Option<JoinHandle<()>>,
    failed: Arc<AtomicBool>,
}

impl Writer {
    fn start(path: Option<PathBuf>) -> Self {
        let failed = Arc::new(AtomicBool::new(false));
        let (queue, waiting) = threads::channel::<(Vec<u8>, Option<Written>)>();
        let seen = failed.clone();
        let thread = path.map(|path| {
            thread::spawn(move || {
                for (content, answer) in waiting {
                    let done = write(&path, &content);
                    seen.store(done.is_err(), Ordering::Relaxed);
                    if let Some(answer) = answer {
                        let _ = answer.send(done);
                    }
                }
            })
        });
        Self { queue: thread.is_some().then_some(queue), thread, failed }
    }

    fn send(&self, accounts: &Accounts, answer: Option<Written>) -> io::Result<()> {
        let Some(queue) = &self.queue else {
            // Nothing is kept without a folder.
            if let Some(answer) = answer {
                let _ = answer.send(Ok(()));
            }
            return Ok(());
        };
        let content = serde_json::to_vec(accounts)?;
        queue.send((content, answer)).map_err(|_| io::Error::other("nothing is written any more"))
    }
}

/// What was noted is written before the next book reads the file.
impl Drop for Writer {
    fn drop(&mut self) {
        self.queue = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// All accounts that this damaged file names. Their ids are long hex numbers.
fn named_in(damaged: &[u8]) -> impl Iterator<Item = String> {
    let words = damaged.split(|b| !b.is_ascii_hexdigit()).filter(|w| w.len() == ID);
    words.map(|w| String::from_utf8_lossy(w).into_owned())
}

impl Shared {
    fn open(dir: Option<PathBuf>) -> Self {
        let path = dir.map(|d| d.join(FILE));
        let (mut accounts, mut unreadable) = (Accounts::new(), false);
        let raw = path.as_ref().map(fs::read);
        let read = match raw {
            None => Ok(None),
            Some(Err(e)) if e.kind() == ErrorKind::NotFound => Ok(None),
            Some(Err(e)) => Err(e.to_string()),
            Some(Ok(raw)) => serde_json::from_slice(&raw).map(Some).map_err(|e| e.to_string()),
        };
        match read {
            Ok(all) => accounts = all.unwrap_or_default(),
            Err(e) => {
                println!("Die Kontoregeln sind unlesbar, neue Orders sind gesperrt: {e}");
                unreadable = true;
            }
        }
        let now = Instant::now();
        let writer = Writer::start(path.clone());
        Self { accounts, path, unreadable, writer, live: None, saved: now, told: now }
    }

    /// In a moment. What is there of a damaged file may still be repaired.
    fn save(&mut self) {
        self.saved = Instant::now();
        if !self.unreadable && self.writer.send(&self.accounts, None).is_err() {
            self.writer.failed.store(true, Ordering::Relaxed);
        }
    }

    /// Only comes back when it is written.
    fn save_now(&mut self) -> io::Result<()> {
        self.saved = Instant::now();
        let (answer, written) = threads::channel();
        self.writer.send(&self.accounts, Some(answer))?;
        written.recv().map_err(io::Error::other)?
    }

    fn is_lost(&self, a: &str) -> bool {
        self.unreadable || self.accounts.get(a).is_some_and(|k| k.lost)
    }

    fn profile(&self, a: &str) -> Option<&Profile> {
        self.accounts.get(a)?.profile.as_ref()
    }

    /// The live account, if it is this one.
    fn live(&mut self, a: &str) -> &mut Live {
        if self.live.as_ref().is_none_or(|l| l.account != a) {
            self.live = Some(Live {
                account: a.into(),
                deals: None,
                read: None,
                tried: None,
                accepted: 0.0,
                doubt: None,
                balance: 0.0,
                busy: false,
                certain_at: None,
                status: None,
            });
        }
        self.live.as_mut().expect("just made")
    }

    fn clock(&mut self, a: &str, offset: Option<i64>) -> Option<Clock> {
        let (kept, now) = (self.accounts.get_mut(a)?, now_ms());
        if let Some(offset) = offset {
            kept.clock = Some((offset * 1000, now));
        }
        kept.clock.map(|(offset, seen)| Clock::remembered(offset, seen, now))
    }

    fn note(&mut self, a: &str, what: What) {
        if let Some(kept) = self.accounts.get_mut(a) {
            kept.record.note(now_ms(), what);
            self.save();
        }
    }
}

/// What is compared to find out whether something was traded.
fn trades(s: &Standing) -> Trades {
    let positions = s.portfolio.positions.iter().map(|h| (h.position.ticket.clone(), h.position.volume.to_bits()));
    (positions.collect(), s.portfolio.balance.to_bits())
}

/// The account at one moment.
struct Look {
    clock: Clock,
    status: Status,
    positions: Vec<Position>,
    orders: Vec<PendingOrder>,
    balance: f64,
    equity: Option<f64>,
    /// Every price of the open positions is newer than the connection.
    fresh: bool,
}

impl Inner {
    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Holds the account against its rules and remembers what has to be.
    /// `None`: there are no rules, or it is not known for certain how it stands.
    fn look(&self, a: &str) -> Option<Look> {
        let (offset, standing) = (self.app.state().clock_offset, self.app.standing(a));
        let mut shared = self.shared();
        let clock = shared.clock(a, offset)?;
        let profile = shared.profile(a)?.clone();
        let live = shared.live(a);
        let deals = live.deals.take()?;
        let Some(s) = standing else {
            // Everything but the equity is still true.
            let passing = live.certain_at.is_some_and(|at| at.elapsed() < PASSING);
            let now = Now { clock, balance: live.balance, equity: None, certain: false, deals: &deals, open: None };
            let known = live.certain_at.is_some() && !passing;
            if known {
                let mut record = shared.accounts.get(a)?.record.clone();
                let status = evaluate(&profile, &mut record, &now);
                shared.live(a).status = Some(status);
            }
            shared.live(a).deals = Some(deals);
            return None;
        };
        let p = s.portfolio;
        let off = mismatch(&profile, clock, p.balance, &deals);
        let same = |x: f64| (x - off).abs() < CENT;
        match live.doubt {
            Some((x, since)) if same(x) && since.elapsed() >= SETTLED => live.accepted = off,
            Some((x, _)) if same(x) => {}
            _ => live.doubt = Some((off, Instant::now())),
        }
        let settled = same(live.accepted);
        if settled {
            live.doubt = None;
        }
        (live.balance, live.certain_at) = (p.balance, Some(Instant::now()));
        let closed = std::mem::replace(&mut live.busy, !p.positions.is_empty()) && p.positions.is_empty();
        let positions: Vec<_> = p.positions.into_iter().map(|h| h.position).collect();
        let orders: Vec<_> = p.orders.into_iter().map(|o| o.order).collect();
        let equity = s.equity.map(|e| e - p.credit);
        let now = Now {
            clock,
            balance: p.balance,
            equity,
            certain: s.fresh && settled,
            deals: &deals,
            open: Some(Open { positions: &positions, orders: &orders }),
        };
        let kept = shared.accounts.get_mut(a)?;
        let mut record = kept.record.clone();
        let status = evaluate(&profile, &mut record, &now);
        if settled {
            // These two change all the time.
            let quiet = Record { peak: kept.record.peak, looked: kept.record.looked, ..record.clone() };
            let (urgent, changed) = (quiet != kept.record, record != kept.record);
            kept.record = record;
            // After new rules the first one is needed soon, for the list of accounts.
            let first = kept.last.replace(Status { days: vec![], ..status.clone() }).is_none();
            // With nothing open nothing can be missed, so the last look before
            // that has to be written down.
            let due = !positions.is_empty() && shared.saved.elapsed() >= BETWEEN_SAVING;
            if urgent || closed || first || changed && due {
                shared.save();
            }
        }
        let live = shared.live(a);
        (live.deals, live.status) = (Some(deals), Some(status.clone()));
        settled.then_some(Look { clock, status, positions, orders, balance: p.balance, equity, fresh: s.fresh })
    }

    /// Reads the deals again if something was traded, or if they do not fit.
    async fn read_deals(&self, a: &str) {
        let Some(standing) = self.app.standing(a) else { return };
        let (offset, trades) = (self.app.state().clock_offset, trades(&standing));
        let (since, from, to) = {
            let mut shared = self.shared();
            let Some(clock) = shared.clock(a, offset) else { return };
            let Some(since) = shared.profile(a).map(|p| p.since) else { return };
            let live = shared.live(a);
            let fits = live.read.as_ref() == Some(&trades) && live.doubt.is_none();
            let fresh = live.doubt.is_some_and(|(_, since)| since.elapsed() < FRESH_DOUBT);
            let pause = if fresh { SOON } else { BETWEEN_READING };
            let just_tried = |(t, at): &(Trades, Instant)| *t == trades && at.elapsed() < pause;
            if fits || live.tried.as_ref().is_some_and(just_tried) {
                return;
            }
            live.tried = Some((trades.clone(), Instant::now()));
            (since, clock.server(since), clock.server(clock.now) + DAY)
        };
        let Ok(Ok(deals)) = timeout(READING, self.app.deals(a, from, to)).await else { return };
        let mut shared = self.shared();
        // The user may have set another begin meanwhile.
        if shared.profile(a).is_some_and(|p| p.since == since)
            && let Some(live) = shared.live.as_mut().filter(|l| l.account == a)
        {
            (live.deals, live.read) = (Some(deals), Some(trades));
        }
    }

    fn publish(&self) {
        let mut shared = self.shared();
        let account_id = shared.live.as_ref().map(|l| l.account.clone());
        let kept = account_id.as_ref().and_then(|a| shared.accounts.get(a));
        let status = shared.live.as_ref().and_then(|l| l.status.clone()).map(|s| Status { days: vec![], ..s });
        let new = View {
            profile: kept.and_then(|k| k.profile.clone()),
            noted: kept.and_then(|k| k.record.log.last()).map(|e| e.at),
            status: status.filter(|_| kept.is_some()),
            unreadable: account_id.as_ref().map_or(shared.unreadable, |a| shared.is_lost(a)),
            account_id,
            unsaved: shared.writer.failed.load(Ordering::Relaxed),
        };
        let due = shared.told.elapsed() >= BETWEEN_TELLING;
        let told = self.view.send_if_modified(|old| {
            let urgent = |v: &View| {
                let s = v.status.as_ref();
                let level = |l: &Option<lumenview_prop::LimitStatus>| l.as_ref().map(|l| l.level);
                let limits = s.map(|s| (level(&s.daily), level(&s.max), s.locked, s.locked_until, s.next_reset));
                (v.account_id.clone(), v.profile.clone(), v.noted, v.unreadable, v.unsaved, limits)
            };
            let at = new.status.as_ref().map_or(0, |s| s.at);
            let aged = View { status: old.status.clone().map(|s| Status { at, ..s }), ..old.clone() };
            let changed = aged != new && (due || urgent(old) != urgent(&new));
            if changed {
                *old = new;
            }
            changed
        });
        if told {
            shared.told = Instant::now();
        }
    }

    async fn step(&self) {
        let account = self.app.accounts().await.ok().and_then(|mut all| all.pop()).map(|a| a.account_id);
        let Some(a) = account else {
            let mut shared = self.shared();
            if shared.live.take().is_some_and(|l| shared.profile(&l.account).is_some()) {
                shared.save();
            }
            drop(shared);
            return self.publish();
        };
        let has_rules = {
            let mut shared = self.shared();
            shared.live(&a);
            shared.profile(&a).is_some()
        };
        if has_rules {
            self.read_deals(&a).await;
            self.look(&a);
        }
        self.publish();
    }

    /// Whether anything of this batch matters for the rules.
    fn concerns(&self, b: &Batch) -> bool {
        if b.state.is_some() || b.portfolio.is_some() || !b.results.is_empty() {
            return true;
        }
        let Some(a) = self.shared().live.as_ref().map(|l| l.account.clone()) else { return false };
        if self.shared().profile(&a).is_none() {
            return false;
        }
        let Some(s) = self.app.standing(&a) else { return true };
        b.quotes.iter().any(|q| s.portfolio.positions.iter().any(|h| *h.position.symbol == *q.symbol))
    }

    fn near_news(&self, symbol: &str, profile: &Profile) -> Option<bool> {
        let calendar = self.calendar.lock().unwrap_or_else(PoisonError::into_inner);
        calendar.as_ref()?.is_near(symbol, profile.news?)
    }

    /// What tells how much each of these loses.
    async fn details(&self, symbols: BTreeSet<String>) -> HashMap<String, SymbolInfo> {
        let mut asked = JoinSet::new();
        for name in symbols {
            let app = self.app.clone();
            asked.spawn(async move {
                let c = app.contract(&name).await.ok()?;
                Some(SymbolInfo {
                    description: None,
                    path: None,
                    digits: 0,
                    contract_size: c.contract_size,
                    tick_size: c.tick_size,
                    tick_value: c.tick_size.zip(c.unit_value).map(|(tick, value)| tick * value),
                    volume_min: c.volume_min,
                    volume_max: c.volume_max,
                    volume_step: c.volume_step,
                    tradable: Some(c.can_buy && c.can_sell),
                    name,
                })
            });
        }
        asked.join_all().await.into_iter().flatten().map(|s| (s.name.clone(), s)).collect()
    }

    /// `None`: it is not known how the account stands.
    async fn verdict(&self, a: &str, profile: &Profile, order: &OrderRequest) -> Option<Verdict> {
        let look = self.look(a)?;
        if !look.fresh && (profile.daily.is_some() || profile.max.is_some()) {
            return None;
        }
        let open = look.positions.iter().map(|p| &p.symbol).chain(look.orders.iter().map(|o| &o.symbol));
        let names: BTreeSet<String> = open.chain([&order.symbol]).cloned().collect();
        let mut quotes = HashMap::new();
        for name in &names {
            if let Ok(q) = self.app.quote(a, name).await {
                quotes.insert(name.clone(), q);
            }
        }
        let symbols = self.details(names).await;
        let market = Market { symbols: &symbols, quotes: &quotes, news: self.near_news(&order.symbol, profile) };
        let deals = [];
        let now = Now {
            clock: look.clock,
            balance: look.balance,
            equity: look.equity,
            certain: true,
            deals: &deals,
            open: Some(Open { positions: &look.positions, orders: &look.orders }),
        };
        Some(judge_order(profile, &look.status, &now, &market, order))
    }

    /// Waits until it is certain whether the order may go out.
    async fn final_problems(&self, a: &str, profile: &Profile, order: &OrderRequest) -> Vec<Problem> {
        loop {
            if self.shared().accounts.get(a).is_some_and(|k| k.record.lock(now_ms()).is_some()) {
                return vec![Problem::Locked];
            }
            self.read_deals(a).await;
            if let Some(v) = self.verdict(a, profile, order).await {
                if !v.refused {
                    return vec![];
                }
                if v.problems.iter().any(|p| *p != Problem::Unknown) {
                    return v.problems;
                }
            }
            sleep(CHECK_AGAIN).await;
        }
    }

    async fn check(&self, a: &str, order: &OrderRequest) -> Result<()> {
        let profile = {
            let shared = self.shared();
            if shared.is_lost(a) {
                let why = "the rules of this account cannot be read, so the user has to set them again";
                return Err(failed(ErrorCode::RulesUnknown, why));
            }
            let Some(kept) = shared.accounts.get(a) else { return Ok(()) };
            let Some(profile) = &kept.profile else { return Ok(()) };
            if !profile.lock && kept.record.lock(now_ms()).is_none() {
                return Ok(());
            }
            profile.clone()
        };
        let found = timeout(CHECK_LIMIT, self.final_problems(a, &profile, order)).await;
        let problems = found.unwrap_or_else(|_| vec![Problem::Unknown]);
        if problems.is_empty() {
            return Ok(());
        }
        let (symbol, volume, side) = (order.symbol.clone(), order.volume, order.side);
        self.shared().note(a, What::Refused { symbol, volume, side, problems: problems.clone() });
        let _ = self.wake.send(());
        if problems == [Problem::Unknown] {
            let why = if profile.news.is_some() && self.near_news(&order.symbol, &profile).is_none() {
                "a rule about news cannot be checked, as the calendar is off or old. The user can turn it on"
            } else {
                "it is not known right now whether the order keeps the rules"
            };
            return Err(failed(ErrorCode::RulesUnknown, why));
        }
        let names = serde_json::to_string(&problems).unwrap_or_default();
        Err(failed(ErrorCode::RuleBroken, format!("the rules of this account do not allow the order: {names}")))
    }
}

/// Without a cycle: the core belongs to the program, and so does the book.
struct Door(Weak<Inner>);

#[async_trait]
impl Gate for Door {
    async fn check(&self, a: &str, _: &Actor, order: &OrderRequest) -> Result<()> {
        match self.0.upgrade() {
            Some(inner) => inner.check(a, order).await,
            None => Err(failed(ErrorCode::RulesUnknown, "the program is about to end")),
        }
    }
}

impl RuleBook {
    /// Works until the last clone is dropped. To be called once, before the
    /// first login.
    pub fn start(app: &App) -> Self {
        let (wake, woken) = mpsc::unbounded_channel();
        let shared = Shared::open(app.config_dir());
        let view = watch::Sender::new(View { unreadable: shared.unreadable, ..View::default() });
        let inner =
            Arc::new(Inner { app: app.clone(), shared: Mutex::new(shared), view, wake, calendar: Mutex::default() });
        app.set_gate(Arc::new(Door(Arc::downgrade(&inner))));
        tokio::spawn(follow(Arc::downgrade(&inner), app.clone(), woken));
        Self(inner)
    }

    /// Where the times of important figures come from.
    pub fn set_calendar(&self, calendar: Calendar) {
        *self.0.calendar.lock().unwrap_or_else(PoisonError::into_inner) = Some(calendar);
    }

    pub fn view(&self) -> watch::Receiver<View> {
        self.0.view.subscribe()
    }

    pub fn read(&self, a: &str) -> Details {
        let shared = self.0.shared();
        let kept = shared.accounts.get(a);
        let live = shared.live.as_ref().filter(|l| l.account == a);
        Details {
            profile: kept.and_then(|k| k.profile.clone()),
            status: live.and_then(|l| l.status.clone()).filter(|_| kept.is_some()),
            log: kept.map(|k| k.record.log.clone()).unwrap_or_default(),
            unreadable: shared.is_lost(a),
        }
    }

    /// What the analysis has to know, with the rules of this account.
    pub(crate) fn risk(&self, a: &str) -> RiskSettings {
        let Details { profile, status, .. } = self.read(a);
        let rules = profile.map(|profile| AccountRules { profile, status });
        RiskSettings { rules, ..RiskSettings::from_saved(self.0.app.settings().analysis.as_ref()) }
    }

    pub fn all(&self) -> Vec<Overview> {
        let (shared, now) = (self.0.shared(), now_ms());
        let accounts = shared.accounts.iter().filter_map(|(id, kept)| {
            let lock = kept.record.lock(now);
            Some(Overview {
                account_id: id.clone(),
                profile: kept.profile.clone()?,
                locked: lock.map(|l| l.limit),
                locked_until: lock.and_then(|l| l.until),
                status: kept.last.clone(),
            })
        });
        accounts.collect()
    }

    /// How an order would do, without sending it. `None`: there are no rules.
    pub async fn preview(&self, a: &str, order: &OrderRequest) -> Result<Option<Verdict>> {
        let (profile, unreadable) = {
            let shared = self.0.shared();
            (shared.profile(a).cloned(), shared.is_lost(a))
        };
        let unknown = || failed(ErrorCode::RulesUnknown, "it is not known right now how the account stands");
        let Some(profile) = profile else { return if unreadable { Err(unknown()) } else { Ok(None) } };
        // Right after a trade it takes a moment, as for the order itself.
        let known = async {
            loop {
                self.0.read_deals(a).await;
                if let Some(v) = self.0.verdict(a, &profile, order).await {
                    return v;
                }
                sleep(CHECK_AGAIN).await;
            }
        };
        timeout(CHECK_LIMIT, known).await.map(Some).map_err(|_| unknown())
    }

    /// All or nothing: what cannot be written down is not changed.
    fn change<T>(&self, a: &str, change: impl FnOnce(&mut Accounts) -> Result<T>) -> Result<T> {
        let mut shared = self.0.shared();
        let before = shared.accounts.clone();
        let done = change(&mut shared.accounts)?;
        let cannot = |e: io::Error| failed(ErrorCode::Internal, format!("the rules cannot be written: {e}"));
        if let Err(e) = shared.save_now() {
            shared.accounts = before;
            return Err(cannot(e));
        }
        if let Some(l) = shared.live.as_mut().filter(|l| l.account == a) {
            (l.status, l.read, l.tried, l.accepted) = (None, None, None, 0.0);
        }
        drop(shared);
        let _ = self.0.wake.send(());
        Ok(done)
    }

    fn of<T>(&self, a: &str, change: impl FnOnce(&mut Profile, &mut Record) -> Result<T>) -> Result<T> {
        self.change(a, |all| {
            let kept = all.get_mut(a).and_then(|k| Some((k.profile.as_mut()?, &mut k.record)));
            let (profile, record) = kept.ok_or_else(|| failed(ErrorCode::NotFound, "this account has no rules"))?;
            change(profile, record)
        })
    }

    /// The user begins anew after the file was damaged. A copy stays beside,
    /// and every other account stays locked until the user decides there too.
    fn set_aside(&self) -> Result<()> {
        let mut shared = self.0.shared();
        let (true, Some(path)) = (shared.unreadable, shared.path.clone()) else { return Ok(()) };
        let stays = |e: io::Error| failed(ErrorCode::Internal, format!("the old rules stay: {e}"));
        let damaged = fs::read(&path).map_err(stays)?;
        fs::copy(&path, path.with_extension("damaged.json")).map_err(stays)?;
        let known = self.0.app.known_accounts().into_iter().map(|k| k.id);
        for id in known.chain(named_in(&damaged)) {
            shared.accounts.entry(id).or_insert(Kept { lost: true, ..Kept::default() });
        }
        if let Err(e) = shared.save_now() {
            shared.accounts.clear();
            return Err(stays(e));
        }
        shared.unreadable = false;
        Ok(())
    }

    /// Looser rules do not end a lock.
    pub fn set(&self, a: &str, new: Profile) -> Result<()> {
        let invalid = |why: &str| failed(ErrorCode::InvalidArgument, why);
        new.validate().map_err(invalid)?;
        let now = now_ms();
        if !(now - OLDEST..=now + 60_000).contains(&new.since) {
            return Err(invalid("the begin must be in the last three years"));
        }
        let shown = self.0.shared().live.as_ref().is_some_and(|l| l.account == a);
        if !shown && !self.0.app.known_accounts().iter().any(|k| k.id == a) {
            return Err(failed(ErrorCode::NotFound, "there is no such account"));
        }
        self.set_aside()?;
        self.change(a, |all| {
            let kept = all.entry(a.into()).or_default();
            kept.record.changed(kept.profile.as_ref(), &new, now);
            (kept.profile, kept.last, kept.lost) = (Some(new), None, false);
            Ok(())
        })
    }

    /// Not while they lock the account.
    pub fn remove(&self, a: &str) -> Result<()> {
        self.set_aside()?;
        self.change(a, |all| {
            if all.get(a).is_some_and(|k| k.record.lock(now_ms()).is_some()) {
                return Err(failed(ErrorCode::RuleBroken, "the account is locked"));
            }
            all.remove(a);
            Ok(())
        })
    }

    /// Ends the lock of the day, if the rules let the user do that.
    pub fn lift(&self, a: &str) -> Result<()> {
        self.of(a, |_, record| {
            let lifted = record.lift(now_ms());
            lifted.then_some(()).ok_or_else(|| failed(ErrorCode::RuleBroken, "this lock cannot be ended"))
        })
    }

    /// A new phase or a new account at the same firm begins now.
    pub fn restart(&self, a: &str, start_balance: f64) -> Result<()> {
        self.of(a, |profile, record| {
            let new = Profile { start_balance, since: now_ms(), ..profile.clone() };
            new.validate().map_err(|why| failed(ErrorCode::InvalidArgument, why))?;
            *profile = new;
            record.restart(now_ms());
            Ok(())
        })
    }

    /// What the user reads at the firm: what today's loss is counted from, and
    /// the highest value of the drawdown.
    pub fn correct(&self, a: &str, base: Option<f64>, peak: Option<f64>) -> Result<()> {
        let good = |v: Option<f64>| v.is_none_or(|v| v.is_finite() && v > 0.0);
        if !good(base) || !good(peak) || base.or(peak).is_none() {
            return Err(failed(ErrorCode::InvalidArgument, "needs a positive amount"));
        }
        let offset = self.0.app.state().clock_offset.filter(|_| self.0.is_live(a));
        let clock = self.0.shared().clock(a, offset);
        let clock = clock.ok_or_else(|| failed(ErrorCode::RulesUnknown, "the server's clock is not known yet"))?;
        self.of(a, |profile, record| {
            record.correct(profile, clock, base, peak);
            Ok(())
        })
    }
}

impl Inner {
    fn is_live(&self, a: &str) -> bool {
        self.shared().live.as_ref().is_some_and(|l| l.account == a)
    }
}

/// What an AI may read. It has no way to change any of it.
#[async_trait]
impl lumenview_mcp::AccountRules for RuleBook {
    async fn rules(&self, a: &str) -> Result<Value> {
        let details = self.read(a);
        Ok(
            json!({"rules": details.profile, "status": details.status, "log": details.log, "unreadable": details.unreadable}),
        )
    }
}

async fn follow(book: Weak<Inner>, app: App, mut woken: mpsc::UnboundedReceiver<()>) {
    let stream = app.open_stream();
    let mut tick = interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut news = interval(Duration::from_secs(60));
    news.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let (mut looked, mut owed) = (Instant::now() - BETWEEN_LOOKS, false);
    loop {
        let (mut batch, mut read_news) = (None, false);
        tokio::select! {
            b = stream.next() => batch = Some(b),
            () = sleep_until(looked + BETWEEN_LOOKS), if owed => {}
            _ = tick.tick() => {}
            _ = news.tick() => read_news = true,
            _ = woken.recv() => {}
        }
        let Some(inner) = book.upgrade() else { return };
        if let Some(b) = batch {
            if !inner.concerns(&b) {
                continue;
            }
            let only_prices = b.state.is_none() && b.portfolio.is_none() && b.results.is_empty();
            if only_prices && looked.elapsed() < BETWEEN_LOOKS {
                owed = true;
                continue;
            }
        }
        if read_news {
            inner.refresh_news();
        }
        inner.step().await;
        (looked, owed) = (Instant::now(), false);
    }
}

impl Inner {
    /// The calendar itself limits how often it asks.
    fn refresh_news(&self) {
        let wanted = {
            let shared = self.shared();
            let a = shared.live.as_ref().map(|l| l.account.as_str());
            a.and_then(|a| shared.profile(a)).is_some_and(|p| p.news.is_some())
        };
        let calendar = self.calendar.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(calendar) = calendar.filter(|_| wanted) {
            tokio::spawn(async move { calendar.view().await });
        }
    }
}
