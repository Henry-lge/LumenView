//! Looks after open positions for the user: trailing stops, break-even and
//! partial profits.
//!
//! It runs in the program and not in the window, so that two windows never
//! send the same thing twice. It only works while the program runs and is
//! logged in. Only the user makes plans: nothing here may be offered to an AI,
//! because all of it is sent as [`Actor::User`].

mod file;
mod plan;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lumenview_api::*;
use lumenview_core::{App, Batch, Contract, Held, Phase, Portfolio, Quote};
use serde::Serialize;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior, interval};

pub use plan::{BreakEven, Goal, MAX_TARGETS, Paused, Plan, Progress, Rules, Step, Trail, part};

use file::{File, Plans};

/// While a change waits for its answer, the core holds back other orders.
const BETWEEN_CHANGES: Duration = Duration::from_secs(10);
/// How long the list of the server may lag behind its answer.
const LAG: Duration = Duration::from_secs(10);
/// After this many refusals in a row the user has to look.
const MOST_REFUSALS: u32 = 4;
/// How long the core may take at most to find out what became of a change.
const LOOKING: Duration = Duration::from_secs(180);
/// Before the details of a symbol are asked for again.
const BETWEEN_ASKING: Duration = Duration::from_secs(10);
/// A price older than this tells nothing about the market.
const FRESH: i64 = 15_000;

const MARKET_CLOSED: u32 = 10_018;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub account_id: String,
    pub plans: Vec<Plan>,
    pub problem: Option<Problem>,
}

/// Why plans of earlier are not there. Nobody else would tell the user that a
/// trailing stop stands still.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    /// The file was damaged and is set aside. New plans work.
    Damaged,
    /// The file cannot be read. There are no plans at all.
    Unreadable,
}

/// What this program knows of a plan only while it runs.
#[derive(Default)]
struct Run {
    /// Something of it is on its way.
    busy: bool,
    not_before: Option<Instant>,
    refusals: u32,
    /// A stop loss that was sent and may be listed from now on.
    sent: Option<f64>,
    /// When its ticket was missing for the first time.
    missing: Option<Instant>,
    /// When a part was last closed.
    parted: Option<Instant>,
    /// How many results the core has told since something was sent.
    heard: u32,
    /// Since when the core looks for a part whose outcome is not known.
    looking: Option<Instant>,
}

struct Shared {
    plans: Plans,
    file: File,
    runs: HashMap<(String, String), Run>,
    contracts: HashMap<String, Contract>,
    /// Asked for. `Some`: there was no answer, not again before that.
    asked: HashMap<String, Option<Instant>>,
    problem: Option<Problem>,
    portfolio: Option<Portfolio>,
    quotes: HashMap<Arc<str>, Quote>,
    state: Option<lumenview_core::State>,
}

struct Inner {
    app: App,
    shared: Mutex<Shared>,
    view: watch::Sender<View>,
    wake: mpsc::UnboundedSender<()>,
}

#[derive(Clone)]
pub struct Manager(Arc<Inner>);

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}

fn not_found() -> ApiError {
    ApiError::new(ErrorCode::NotFound, "there is no such plan")
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn same(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() < 1e-9,
        (None, None) => true,
        _ => false,
    }
}

/// Never sends a stop loss that is farther away than the present one, or if the
/// present one is not known. The core checks that until it is on its way.
async fn tighten(app: &App, a: &str, ticket: &str, sl: f64) -> Result<OrderResult> {
    let change = Modify { sl: Change::Set(sl), only_tighter: true, ..Modify::default() };
    app.modify(a, &Actor::User, ticket, change).await
}

impl Shared {
    fn account(&self) -> Option<&str> {
        self.portfolio.as_ref().map(|p| p.account_id.as_str())
    }

    fn save(&self) -> io::Result<()> {
        self.file.write(&self.plans)
    }

    fn plan(&mut self, a: &str, ticket: &str) -> Option<&mut Plan> {
        self.plans.get_mut(a)?.iter_mut().find(|p| p.ticket == ticket)
    }

    /// Whether a quote shows the market of this moment.
    fn fresh(&self, q: &Quote) -> bool {
        let Some(s) = self.state.as_ref().filter(|s| s.phase == Phase::Online) else { return false };
        // The first one after a login can be from last Friday.
        let Some(offset) = s.clock_offset else { return false };
        let now = now_ms();
        let tick = (q.server_time - offset) * 1000;
        q.bid > 0.0 && q.ask > 0.0 && q.received >= s.since && now - q.received < FRESH && now - tick < FRESH
    }
}

/// What came of something that was sent.
struct Outcome {
    account: String,
    ticket: String,
    step: Step,
    result: Result<OrderResult>,
}

/// The details of a symbol, `None` without an answer.
struct Learned {
    account: String,
    symbol: String,
    contract: Option<Contract>,
}

impl Manager {
    /// Works until the last clone is dropped.
    pub fn start(app: &App, dir: Option<&Path>) -> io::Result<Self> {
        let (file, plans, damaged) = File::open(dir)?;
        let (wake, woken) = mpsc::unbounded_channel();
        let shared = Shared {
            plans,
            file,
            runs: HashMap::new(),
            contracts: HashMap::new(),
            asked: HashMap::new(),
            problem: damaged.then_some(Problem::Damaged),
            portfolio: None,
            quotes: HashMap::new(),
            state: None,
        };
        let inner = Inner { app: app.clone(), shared: Mutex::new(shared), view: watch::Sender::default(), wake };
        let manager = Self(Arc::new(inner));
        tokio::spawn(follow(Arc::downgrade(&manager.0), app.clone(), woken));
        Ok(manager)
    }

    /// The plans of the account that is logged in.
    pub fn view(&self) -> watch::Receiver<View> {
        self.0.view.subscribe()
    }

    /// Replaces the plan of a position or of a pending order.
    pub async fn set(&self, a: &str, ticket: &str, rules: Rules) -> Result<()> {
        let symbol = {
            let shared = self.0.shared();
            let p = shared.certain(a)?;
            let held = p.positions.iter().find(|h| h.position.ticket == ticket).map(|h| &h.position.symbol);
            let waiting = p.orders.iter().find(|o| o.order.ticket == ticket).map(|o| &o.order.symbol);
            held.or(waiting).cloned().ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such position or order"))?
        };
        let contract = self.0.app.contract(&symbol).await?;
        let mut shared = self.0.shared();
        // Again, it may have changed while the contract was loaded.
        let p = shared.certain(a)?;
        let held = p.positions.iter().find(|h| h.position.ticket == ticket);
        let waiting = p.orders.iter().find(|o| o.order.ticket == ticket);
        let (side, open, volume, stop, unknown) = match (held, waiting) {
            (Some(h), _) => {
                let p = &h.position;
                (p.side, p.open_price, p.volume, p.sl, h.unknown)
            }
            (None, Some(w)) => {
                let o = &w.order;
                (o.side, o.stop_limit_price.unwrap_or(o.price), o.volume, o.sl, w.unknown)
            }
            _ => return Err(ApiError::new(ErrorCode::NotFound, "no such position or order")),
        };
        let is_open = held.is_some();
        if is_open && (unknown.sl || unknown.tp) {
            return Err(ApiError::new(ErrorCode::Unconfirmed, "the server does not tell the stops of this position"));
        }
        let quote = shared.quotes.get(symbol.as_str()).filter(|_| is_open);
        let now = quote.map(|q| if side == Side::Buy { q.bid } else { q.ask }).filter(|p| *p > 0.0);
        rules.check(side, open, now, volume, &contract).map_err(invalid)?;
        let run = shared.runs.entry((a.into(), ticket.into())).or_default();
        let old = |p: &Plan| p.progress.iter().any(|x| matches!(x, Progress::Sending { .. }));
        if run.busy || shared.plan(a, ticket).is_some_and(|p| old(p)) {
            return Err(ApiError::new(ErrorCode::NotSent, "something of the present plan is not settled yet"));
        }
        let plan = Plan {
            ticket: ticket.into(),
            symbol: symbol.clone(),
            progress: vec![Progress::Waiting; rules.targets.len()],
            rules,
            volume: is_open.then_some(volume),
            stop,
            paused: None,
        };
        let before = shared.plans.clone();
        let plans = shared.plans.entry(a.into()).or_default();
        plans.retain(|p| p.ticket != ticket);
        plans.push(plan);
        shared.keep(before)?;
        shared.contracts.insert(symbol, contract);
        // The pause between two changes stays, whatever the plan is.
        if let Some(run) = shared.runs.get_mut(&(a.to_owned(), ticket.to_owned())) {
            run.refusals = 0;
        }
        self.0.publish(&shared);
        drop(shared);
        let _ = self.0.wake.send(());
        Ok(())
    }

    pub fn remove(&self, a: &str, ticket: &str) -> Result<()> {
        let mut shared = self.0.shared();
        shared.plan(a, ticket).ok_or_else(not_found)?;
        let before = shared.plans.clone();
        shared.plans.entry(a.into()).or_default().retain(|p| p.ticket != ticket);
        // What cannot be written down may come back with the next start, but
        // for now it has to end.
        let kept = shared.save();
        self.0.publish(&shared);
        drop((shared, before));
        kept.map_err(|e| ApiError::new(ErrorCode::Internal, format!("the plans cannot be written: {e}")))
    }

    /// The user has looked, and it may go on from what is there now.
    pub fn resume(&self, a: &str, ticket: &str) -> Result<()> {
        let mut shared = self.0.shared();
        let held = shared.certain(a)?.positions.iter().find(|h| h.position.ticket == ticket).cloned();
        let held = held.ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such position"))?;
        let looking = |r: &Run| r.busy || r.looking.is_some_and(|since| since.elapsed() < LOOKING);
        if shared.runs.get(&(a.to_owned(), ticket.to_owned())).is_some_and(looking) {
            return Err(ApiError::new(ErrorCode::NotSent, "its outcome is still being looked up"));
        }
        let before = shared.plans.clone();
        let plan = shared.plan(a, ticket).ok_or_else(not_found)?;
        plan.paused = None;
        plan.stop = held.position.sl;
        for p in &mut plan.progress {
            if let Progress::Sending { before, .. } = *p {
                *p = settled(before, held.position.volume).unwrap_or(Progress::Waiting);
            }
        }
        shared.keep(before)?;
        if let Some(run) = shared.runs.get_mut(&(a.to_owned(), ticket.to_owned())) {
            (run.refusals, run.sent) = (0, None);
        }
        self.0.publish(&shared);
        drop(shared);
        let _ = self.0.wake.send(());
        Ok(())
    }
}

/// What became of a part, if the volume tells it.
fn settled(before: f64, now: f64) -> Option<Progress> {
    let lots = ((before - now) * 1e8).round() / 1e8;
    (lots > 1e-9).then_some(Progress::Done { lots })
}

impl Shared {
    /// The account as the server lists it for certain.
    fn certain(&self, a: &str) -> Result<&Portfolio> {
        let missing = || ApiError::new(ErrorCode::NotConnected, "not logged in to this account");
        let p = self.portfolio.as_ref().filter(|p| p.account_id == a).ok_or_else(missing)?;
        if p.blocked.is_some() {
            return Err(ApiError::new(ErrorCode::TradingDisabled, "no orders are possible on this account"));
        }
        if p.problem.is_some() {
            return Err(ApiError::new(ErrorCode::Unconfirmed, "it is not certain what is open"));
        }
        Ok(p)
    }

    /// Writes the plans down, or goes back to those before.
    fn keep(&mut self, before: Plans) -> Result<()> {
        self.save().map_err(|e| {
            self.plans = before;
            ApiError::new(ErrorCode::Internal, format!("the plans cannot be written: {e}"))
        })
    }

    /// What belongs to one broker.
    fn forget(&mut self) {
        self.quotes.clear();
        self.contracts.clear();
        self.asked.clear();
    }

    /// The symbols with a plan whose details have to be asked for now.
    fn unknown_contracts(&mut self) -> Vec<(String, String)> {
        let Some(a) = self.account().map(str::to_owned) else { return vec![] };
        let symbols: BTreeSet<&String> = self.plans.get(&a).into_iter().flatten().map(|p| &p.symbol).collect();
        let now = Instant::now();
        let mut out = Vec::new();
        for s in symbols {
            let waits = self.asked.get(s).is_some_and(|again| again.is_none_or(|at| now < at));
            if !waits && !self.contracts.contains_key(s) {
                self.asked.insert(s.clone(), None);
                out.push((a.clone(), s.clone()));
            }
        }
        out
    }

    fn learn(&mut self, l: Learned) {
        // Of an account that is gone: another broker may count otherwise.
        if self.account() != Some(l.account.as_str()) {
            return;
        }
        if let Some(c) = l.contract {
            self.contracts.insert(l.symbol.clone(), c);
        }
        self.asked.insert(l.symbol, Some(Instant::now() + BETWEEN_ASKING));
    }

    fn receive(&mut self, batch: Batch) {
        if let Some(state) = batch.state {
            if matches!(state.phase, Phase::LoggedOut | Phase::Connecting) {
                self.portfolio = None;
                self.forget();
                self.runs.retain(|_, r| r.busy);
            }
            self.state = Some(state);
        }
        for q in batch.quotes {
            self.quotes.insert(q.symbol.clone(), q);
        }
        if let Some(p) = batch.portfolio {
            // States in between can be missing, but prices and price steps of
            // another broker must never count here.
            if self.account().is_some_and(|a| a != p.account_id) {
                self.forget();
            }
            self.portfolio = Some(p);
        }
        // An unclear part is settled by the volume, see `compare`. If the core
        // gives up looking, the user has to.
        for r in batch.results {
            let (Some(a), Some(ticket)) = (self.account().map(str::to_owned), r.ticket) else { continue };
            // The first one is the answer itself, the second one ends the search.
            if let Some(run) = self.runs.get_mut(&(a.clone(), ticket.clone())) {
                run.heard += 1;
                if run.heard > 1 {
                    run.looking = None;
                }
            }
            if let Some(plan) = self.plan(&a, &ticket)
                && r.status == OrderStatus::Unknown
                && plan.progress.iter().any(|p| matches!(p, Progress::Sending { .. }))
            {
                plan.paused = Some(Paused::Unclear);
            }
        }
    }

    /// Brings the plans in line with what the server lists now. Returns
    /// whether something changed.
    fn compare(&mut self) -> bool {
        let Some(p) = self.portfolio.as_ref().filter(|p| p.problem.is_none()) else { return false };
        let a = p.account_id.clone();
        let positions: BTreeMap<&str, &Held> = p.positions.iter().map(|h| (h.position.ticket.as_str(), h)).collect();
        let Some(plans) = self.plans.get_mut(&a) else { return false };
        let before = plans.clone();
        plans.retain_mut(|plan| {
            let run = self.runs.entry((a.clone(), plan.ticket.clone())).or_default();
            if run.busy {
                return true;
            }
            let Some(held) = positions.get(plan.ticket.as_str()) else {
                if let Some(o) = p.orders.iter().find(|o| o.order.ticket == plan.ticket) {
                    (plan.stop, run.missing) = (o.order.sl, None);
                    return true;
                }
                if p.checking.iter().any(|c| c.ticket == plan.ticket) {
                    run.missing = None;
                    return true;
                }
                // Between an order and its position there can be a gap.
                if run.missing.get_or_insert_with(Instant::now).elapsed() < LAG {
                    return true;
                }
                let open = plan.progress.iter().any(|p| matches!(p, Progress::Sending { .. }));
                let more = plan.progress.contains(&Progress::Waiting) || plan.rules.trail.is_some();
                if open || (more && run.parted.is_some_and(|at| at.elapsed() < LAG * 3)) {
                    plan.paused = Some(Paused::Lost);
                }
                return plan.paused == Some(Paused::Lost);
            };
            run.missing = None;
            let (volume, sl) = (held.position.volume, held.position.sl);
            if plan.volume.is_none() {
                (plan.volume, plan.stop) = (Some(volume), sl);
            }
            for p in &mut plan.progress {
                if let Progress::Sending { before, .. } = *p
                    && let Some(done) = settled(before, volume)
                {
                    *p = done;
                    run.looking = None;
                    if plan.paused == Some(Paused::Unclear) {
                        plan.paused = None;
                    }
                }
            }
            if held.unknown.sl || held.unknown.tp {
                plan.paused.get_or_insert(Paused::UnknownStops);
                return true;
            }
            if plan.paused == Some(Paused::UnknownStops) {
                plan.paused = None;
            }
            if !same(sl, plan.stop) {
                if run.sent.is_some() && same(sl, run.sent) {
                    plan.stop = sl;
                } else if run.sent.is_none() || run.not_before.is_none_or(|at| Instant::now() >= at) {
                    // While the answer is newer than the list this is only old.
                    plan.paused.get_or_insert(Paused::Changed);
                }
            }
            true
        });
        *plans != before
    }

    /// The next thing to send of each plan, noted as under way.
    fn due(&mut self) -> Vec<(String, String, Step)> {
        let Some(p) = self.portfolio.as_ref().filter(|p| p.problem.is_none() && p.blocked.is_none()) else {
            return vec![];
        };
        let a = p.account_id.clone();
        let now = Instant::now();
        let mut due = Vec::new();
        for plan in self.plans.get(&a).into_iter().flatten() {
            let Some(held) = p.positions.iter().find(|h| h.position.ticket == plan.ticket) else { continue };
            let waits = |r: &Run| r.busy || r.not_before.is_some_and(|at| now < at);
            if self.runs.get(&(a.clone(), plan.ticket.clone())).is_some_and(waits) {
                continue;
            }
            let Some(q) = self.quotes.get(plan.symbol.as_str()).filter(|q| self.fresh(q)) else { continue };
            let Some(contract) = self.contracts.get(&plan.symbol) else { continue };
            if let Some(step) = plan.next(held, q.bid, q.ask, contract) {
                due.push((plan.ticket.clone(), held.position.volume, step));
            }
        }
        let mut out = Vec::new();
        for (ticket, volume, step) in due {
            let plans = self.plans.clone();
            let Some(plan) = self.plan(&a, &ticket) else { continue };
            match step {
                Step::Skip { target } => {
                    plan.progress[target] = Progress::Skipped;
                    let _ = self.save();
                    continue;
                }
                Step::Close { target, lots } => {
                    plan.progress[target] = Progress::Sending { before: volume, lots: lots.unwrap_or(volume) };
                    // Without the note a crash could close the part twice.
                    if self.keep(plans).is_err() {
                        continue;
                    }
                }
                Step::Stop(_) => {}
            }
            let run = self.runs.entry((a.clone(), ticket.clone())).or_default();
            (run.busy, run.heard, run.looking) = (true, 0, None);
            if let Step::Stop(sl) = step {
                run.sent = Some(sl);
            }
            out.push((a.clone(), ticket, step));
        }
        out
    }

    fn settle(&mut self, o: Outcome) {
        let run = self.runs.entry((o.account.clone(), o.ticket.clone())).or_default();
        run.busy = false;
        run.not_before = Some(Instant::now() + BETWEEN_CHANGES);
        let mut pause = None;
        let mut progress = None;
        match &o.result {
            Ok(r) if r.status == OrderStatus::Unknown => {
                // The core looks for it. A part stays noted as under way.
                if matches!(o.step, Step::Close { .. }) {
                    pause = Some(Paused::Unclear);
                    run.looking = (run.heard < 2).then(Instant::now);
                }
            }
            Ok(r) if r.status != OrderStatus::Rejected => {
                run.refusals = 0;
                if let Step::Close { lots, .. } = o.step {
                    run.parted = Some(Instant::now());
                    progress = Some(r.volume.or(lots).map(|lots| Progress::Done { lots }));
                }
            }
            refused => {
                run.sent = None;
                progress = Some(Some(Progress::Waiting));
                let retcode = refused.as_ref().ok().and_then(|r| r.retcode);
                let passing = matches!(refused, Err(e) if matches!(e.code,
                    ErrorCode::NotSent | ErrorCode::NotTighter | ErrorCode::Unconfirmed | ErrorCode::NoQuote | ErrorCode::NotConnected | ErrorCode::NotFound));
                if retcode == Some(MARKET_CLOSED) {
                    run.not_before = Some(Instant::now() + BETWEEN_CHANGES * 6);
                } else if !passing {
                    run.refusals += 1;
                    if run.refusals >= MOST_REFUSALS {
                        pause = Some(Paused::Refused { retcode });
                    }
                }
            }
        }
        let accepted = matches!(&o.result, Ok(r) if !matches!(r.status, OrderStatus::Unknown | OrderStatus::Rejected));
        let Some(plan) = self.plan(&o.account, &o.ticket) else { return };
        if let (Step::Close { target, .. }, Some(Some(new))) = (o.step, progress)
            && let Some(p) = plan.progress.get_mut(target)
            && matches!(p, Progress::Sending { .. })
        {
            *p = new;
        }
        if let (Step::Stop(sl), true) = (o.step, accepted) {
            plan.stop = Some(sl);
        }
        if pause.is_some() {
            plan.paused = pause;
        }
        let _ = self.save();
    }
}

impl Inner {
    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, shared: &Shared) {
        let account_id = shared.account().unwrap_or_default().to_owned();
        let plans = shared.plans.get(&account_id).cloned().unwrap_or_default();
        let new = View { account_id, plans, problem: shared.problem };
        self.view.send_if_modified(|old| {
            let changed = *old != new;
            *old = new;
            changed
        });
    }
}

async fn follow(manager: std::sync::Weak<Inner>, app: App, mut woken: mpsc::UnboundedReceiver<()>) {
    let stream = app.open_stream();
    let (done, mut outcomes) = mpsc::unbounded_channel::<Outcome>();
    let (tell, mut learned) = mpsc::unbounded_channel::<Learned>();
    let mut tick = interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let (mut batch, mut outcome, mut news) = (None, None, None);
        tokio::select! {
            b = stream.next() => batch = Some(b),
            o = outcomes.recv() => outcome = o,
            l = learned.recv() => news = l,
            _ = woken.recv() => {}
            _ = tick.tick() => {}
        }
        let Some(inner) = manager.upgrade() else { return };
        let (due, unknown) = {
            let mut shared = inner.shared();
            if let Some(b) = batch {
                shared.receive(b);
            }
            if let Some(o) = outcome {
                shared.settle(o);
            }
            if let Some(l) = news {
                shared.learn(l);
            }
            if shared.compare() {
                let _ = shared.save();
            }
            let due = shared.due();
            inner.publish(&shared);
            (due, shared.unknown_contracts())
        };
        // Beside the rest: a symbol without an answer must not hold up others.
        for (account, symbol) in unknown {
            let (app, tell) = (app.clone(), tell.clone());
            tokio::spawn(async move {
                let contract = tokio::time::timeout(Duration::from_secs(5), app.contract(&symbol)).await;
                let _ = tell.send(Learned { account, symbol, contract: contract.ok().and_then(Result::ok) });
            });
        }
        for (account, ticket, step) in due {
            let (app, done) = (app.clone(), done.clone());
            tokio::spawn(async move {
                let result = match step {
                    Step::Stop(sl) => tighten(&app, &account, &ticket, sl).await,
                    Step::Close { lots, .. } => app.close(&account, &Actor::User, &ticket, lots).await,
                    Step::Skip { .. } => return,
                };
                let _ = done.send(Outcome { account, ticket, step, result });
            });
        }
    }
}
