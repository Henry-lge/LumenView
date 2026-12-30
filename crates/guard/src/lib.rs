//! Wraps a [`Core`] and checks every trade that an AI asks for.
//!
//! [`Actor::User`] passes through unchanged. [`Actor::Ai`] is locked until the
//! user enables an account with [`Guard::set_policy`], and is then held to the
//! limits of that [`Policy`], which has none unless the user sets them. Nothing an AI can reach changes a policy.

mod ledger;
mod policy;
mod risk;
#[cfg(feature = "sim")]
pub mod sim;

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use lumenview_api::*;
use serde::Serialize;
use tokio::sync::broadcast;

pub use ledger::{Action, LogEntry, LogEvent};
pub use policy::Policy;

use ledger::{Ledger, Owned};
use risk::{Exposure, invalid, limit};

const DAY: i64 = 86_400_000;

/// The lists of a server can lag behind a trade. For this long an order of
/// the AI counts even if the server does not list it yet. One that was never
/// listed counts until a deal proves that it is closed: the lists may be old.
const LAG: i64 = 60_000;

/// How long to wait for the first quote of a symbol nobody watched so far.
const QUOTE_WAIT: Duration = Duration::from_secs(5);

/// The first and the longest pause between two attempts to cancel all orders.
const CLEAR_PAUSE: (Duration, Duration) = (Duration::from_millis(500), Duration::from_secs(60));

/// What the log names as the client when the user has all orders cancelled.
const USER: &str = "LumenView";

/// How long to wait for the details of such a symbol after that.
const DETAILS_WAIT: Duration = Duration::from_secs(2);

/// Symbols that stay watched after an AI asked for them.
const WATCHED: usize = 20;

/// MT5 stores 31 bytes, of which the core needs 13 for its own mark.
const MAX_COMMENT: usize = 18;

/// With the prefix `ai:` the core takes 64.
const MAX_ID: usize = 60;

/// Where the AI stands on an account.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub policy: Policy,
    /// The emergency stop is on.
    pub stopped: bool,
    /// An order with unknown outcome blocks new ones until the user has
    /// checked it, see [`Guard::acknowledge`].
    pub unknown_orders: Vec<String>,
    /// Those of them that are pending orders. The emergency stop cannot cancel
    /// them, so they may still be at the broker and be filled.
    pub unknown_pending: Vec<String>,
    /// The log of earlier trades is gone, so neither today's loss nor the
    /// tickets of the AI are known. With a limit of the daily loss it cannot be
    /// allowed to trade before the next day of the broker's clock and a check by
    /// the user, see [`Guard::acknowledge`].
    pub history_lost: bool,
    /// Tickets blocked by a change with unknown outcome.
    pub unknown_tickets: Vec<String>,
    /// Closing orders that closed a position of the AI against one of somebody
    /// else. They block whatever could raise the risk until the user has
    /// checked, see [`Guard::acknowledge`].
    pub mixed_closes: Vec<String>,
    /// Tickets the AI may change. Closed ones stay listed.
    pub owned_tickets: Vec<String>,
    /// The pending orders of the AI are being cancelled, after an emergency stop
    /// or [`Guard::cancel_orders`]. Until this is over one can still be filled,
    /// and the AI cannot be allowed to trade.
    pub cancelling: bool,
}

/// Remembers on which accounts an AI was ever allowed to trade. Kept apart from
/// the log, to notice when the log is gone.
pub trait Marks: Send + Sync {
    fn is_marked(&self, a: &str) -> io::Result<bool>;
    /// Must be on disk when this returns.
    fn mark(&self, a: &str) -> io::Result<()>;
}

#[derive(Clone)]
pub struct Guard(Arc<Inner>);

struct Inner {
    core: Arc<dyn Core>,
    marks: Arc<dyn Marks>,
    ledger: Mutex<Ledger>,
    /// One trade of an AI at a time, so that two cannot share one limit.
    turn: Queue,
    /// Account, symbol and subscription, the latest last.
    watched: Mutex<VecDeque<(String, String, Watch)>>,
}

impl Guard {
    /// Reads and continues the log at `path`. Fails if another process uses it.
    ///
    /// Losses, tickets and unknown outcomes are remembered by account id. The
    /// permission to trade is not: every start begins locked.
    ///
    /// A damaged log is set aside. It then counts as lost, like a deleted one,
    /// see [`Status::history_lost`].
    pub fn open(core: Arc<dyn Core>, path: &Path, marks: Arc<dyn Marks>) -> io::Result<Self> {
        let ledger = match Ledger::open(path) {
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                std::fs::rename(path, path.with_extension(format!("damaged-{}", now())))?;
                Ledger::open(path)
            }
            other => other,
        }?;
        let clearing = ledger.accounts.values().any(|k| k.clearing);
        let guard = Self(Arc::new(Inner {
            core,
            marks,
            ledger: Mutex::new(ledger),
            turn: Default::default(),
            watched: Default::default(),
        }));
        if clearing {
            guard.clear_orders();
        }
        Ok(guard)
    }

    /// For tests of what holds on a full disk.
    #[cfg(feature = "sim")]
    pub fn fail_log(&self, path: &Path) -> io::Result<()> {
        self.0.ledger().fail(path)
    }

    pub fn status(&self, a: &str) -> Status {
        let ledger = self.0.ledger();
        let mut status = Status {
            policy: Policy::default(),
            stopped: ledger.stopped,
            history_lost: self.0.is_lost(&ledger, a).unwrap_or(true),
            unknown_orders: Vec::new(),
            unknown_pending: Vec::new(),
            unknown_tickets: Vec::new(),
            mixed_closes: Vec::new(),
            owned_tickets: Vec::new(),
            cancelling: false,
        };
        if let Some(account) = ledger.account(a) {
            status.policy = account.policy.clone();
            status.unknown_orders = account.unknown_orders.iter().cloned().collect();
            status.unknown_pending = account.unknown_pending();
            status.unknown_tickets = account.unknown_tickets.iter().cloned().collect();
            status.mixed_closes =
                account.mixed_closes.iter().filter(|(_, checked)| !**checked).map(|(order, _)| order.clone()).collect();
            status.owned_tickets = account.owned.keys().cloned().collect();
            status.cancelling = account.clearing;
        }
        status
    }

    /// Only for the user.
    pub fn set_policy(&self, a: &str, policy: Policy) -> Result<()> {
        policy.validate()?;
        let mut ledger = self.0.ledger();
        if policy.enabled {
            if ledger.account(a).is_some_and(|k| k.clearing) {
                return Err(limit("the pending orders of the AI are still being cancelled"));
            }
            if self.0.is_lost(&ledger, a)? {
                if ledger.account(a).is_none_or(|k| k.lost.is_none()) {
                    ledger.record(now(), Some(a), LogEvent::Lost).map_err(log_error)?;
                }
                if policy.max_daily_loss.is_some() {
                    let message =
                        "the log of earlier trades by AI is missing, so today's loss is unknown until tomorrow";
                    return Err(ApiError::new(ErrorCode::TradingDisabled, message));
                }
            }
            // Before the permission, so that there is none without the mark.
            self.0.marks.mark(a).map_err(mark_error)?;
        }
        ledger.record(now(), Some(a), LogEvent::Policy { policy }).map_err(log_error)
    }

    /// Ends the permission of one account and keeps its limits. To be called
    /// when the user logs out, not when the connection drops. Pending orders
    /// stay at the broker and can still be filled.
    ///
    /// Works even if the log cannot be written, which the error then reports.
    pub fn revoke(&self, a: &str) -> Result<()> {
        let policy = {
            let mut ledger = self.0.ledger();
            let Some(account) = ledger.accounts.get_mut(a) else { return Ok(()) };
            account.policy.enabled = false;
            account.policy.clone()
        };
        self.0.record(Some(a), LogEvent::Policy { policy })
    }

    /// A login has just succeeded. It brings the current lists, so an earlier
    /// order that they lack is gone. Measured at a broker. During a session the
    /// list of positions can be older than an order, but deals are always
    /// current.
    pub fn logged_in(&self, a: &str) {
        if let Some(account) = self.0.ledger().accounts.get_mut(a) {
            account.lists_are_new();
        }
    }

    /// The emergency stop: from now on no AI trades on any account, also after
    /// a restart. It ends every permission and keeps the limits. Only for the
    /// user.
    ///
    /// Open positions stay as they are. Pending orders of the AI are cancelled
    /// afterwards in the background until none is left, also after a restart and
    /// after the end of the stop, see [`Status::cancelling`]. One that is filled
    /// before stays open as a position. Needs a tokio runtime.
    ///
    /// Works even if the log cannot be written, which the error then reports.
    pub fn stop(&self) -> Result<()> {
        {
            let mut ledger = self.0.ledger();
            ledger.stopped = true;
            ledger.accounts.values_mut().for_each(ledger::Account::start_clearing);
        }
        self.clear_orders();
        self.0.record(None, LogEvent::Stopped { stopped: true })
    }

    /// Ends the emergency stop. Only for the user, who then has to allow each
    /// account anew, even if that was done during the stop.
    ///
    /// If the log cannot be written, the stop stays on. No permission is left
    /// in any case.
    pub fn resume(&self) -> Result<()> {
        self.0.ledger().end_permissions();
        self.0.record(None, LogEvent::Stopped { stopped: false })
    }

    /// The user has compared the unknown results with the account. A position
    /// that did come of one belongs to the user, not to the AI.
    ///
    /// After [`Status::history_lost`] it means that the user has checked all
    /// open positions, and is refused until the broker's next day.
    pub async fn acknowledge(&self, a: &str) -> Result<()> {
        let offset = self.0.core.account(a).await?.server_utc_offset_minutes;
        let mut ledger = self.0.ledger();
        if let Some(since) = ledger.account(a).and_then(|k| k.lost)
            && !next_day(since, now(), offset)
        {
            return Err(limit("today's loss is unknown, this is possible from the broker's next day"));
        }
        ledger.record(now(), Some(a), LogEvent::Acknowledged).map_err(log_error)
    }

    /// The last entries of the log, newest first.
    pub fn log(&self, count: usize) -> Vec<LogEntry> {
        self.0.ledger().recent.iter().rev().take(count).cloned().collect()
    }

    /// The current quote. Unlike [`Core::quote`] this subscribes to the symbol
    /// if need be and waits a moment for its first quote.
    pub async fn live_quote(&self, a: &str, symbol: &str) -> Result<Quote> {
        self.0.quote(a, symbol).await
    }

    /// Ends the permission of the account and cancels all pending orders of the
    /// AI, like [`Guard::stop`] does. Only for the user.
    pub fn cancel_orders(&self, a: &str) -> Result<()> {
        {
            let mut ledger = self.0.ledger();
            let Some(account) = ledger.accounts.get_mut(a) else { return Ok(()) };
            account.start_clearing();
        }
        self.clear_orders();
        self.0.record(Some(a), LogEvent::Clearing { done: false, unclear: Vec::new() })
    }

    fn clear_orders(&self) {
        tokio::spawn(clear_orders(Arc::downgrade(&self.0)));
    }

    async fn ai(&self, a: &str, client: &str, action: Action) -> Result<OrderResult> {
        let (inner, a, client) = (self.0.clone(), a.to_owned(), client.to_owned());
        let order_id = match &action {
            Action::Place(r) => Some(r.client_order_id.clone()),
            _ => None,
        };
        // In a task of its own: a caller that gives up must not interrupt an
        // order between sending and noting the result.
        let placed = order_id.is_some();
        tokio::spawn(async move {
            let result = inner.trade(&a, &client, action).await;
            if let (true, Ok(OrderResult { ticket: Some(ticket), .. })) = (placed, &result) {
                tokio::spawn(wait_until_listed(Arc::downgrade(&inner), a, ticket.clone()));
            }
            result
        })
        .await
        .unwrap_or_else(|_| Ok(unknown(order_id, "the order was interrupted")))
    }
}

/// Notes when the server lists a new order, so that it may be missed later.
async fn wait_until_listed(guard: Weak<Inner>, a: String, ticket: String) {
    for _ in 0..LAG / 1000 {
        let Some(inner) = guard.upgrade() else { return };
        let _ = inner.lists(&a).await;
        if inner.ledger().account(&a).and_then(|k| k.owned.get(&ticket)).is_none_or(|o| o.listed) {
            return;
        }
        drop(inner);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Cancels the pending orders of the AI on every account that asks for it. Two
/// of these at a time do no harm, as each looks at the list first.
async fn clear_orders(guard: Weak<Inner>) {
    // Tickets whose failed attempt is in the log already.
    let mut failed = HashSet::new();
    let mut pause = CLEAR_PAUSE.0;
    loop {
        {
            let Some(inner) = guard.upgrade() else { return };
            let left: Vec<String> =
                inner.ledger().accounts.iter().filter(|(_, k)| k.clearing).map(|(a, _)| a.clone()).collect();
            if left.is_empty() {
                return;
            }
            let mut tried = false;
            for a in left {
                // Without a connection it only waits, to be there at once later.
                if matches!(inner.core.connection(&a).await, Ok(ConnectionState::Connected)) {
                    tried = true;
                    // An error means that nothing is certain: look again later.
                    let _ = inner.clear(&a, &mut failed).await;
                }
            }
            // A closed market refuses for days.
            pause = if tried { (pause * 2).min(CLEAR_PAUSE.1) } else { CLEAR_PAUSE.0 };
        }
        tokio::time::sleep(pause).await;
    }
}

/// Whether an order of the AI that the server does not list may be open.
fn may_be_open(ticket: &str, o: &Owned, now: i64, deals: &[Deal]) -> bool {
    o.since != 0 && (now - o.since < LAG || !o.listed && !risk::is_closed(deals, ticket, o.request.volume))
}

fn unknown(client_order_id: Option<String>, message: &str) -> OrderResult {
    OrderResult {
        client_order_id,
        status: OrderStatus::Unknown,
        ticket: None,
        price: None,
        volume: None,
        retcode: None,
        message: message.into(),
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn log_error(e: io::Error) -> ApiError {
    ApiError::new(ErrorCode::Internal, format!("the AI log cannot be written: {e}"))
}

fn mark_error(e: io::Error) -> ApiError {
    ApiError::new(ErrorCode::Internal, format!("the note that an AI may trade cannot be kept: {e}"))
}

/// Whether the server's midnight lies between two times of this computer's
/// clock. Without the offset of the server only a whole day is certain.
fn next_day(since: i64, now: i64, offset_minutes: Option<i32>) -> bool {
    match offset_minutes {
        Some(m) => {
            let day = |t: i64| (t + i64::from(m) * 60_000).div_euclid(DAY);
            day(now) > day(since)
        }
        None => now - since >= DAY,
    }
}

impl Inner {
    /// Whether the AI has traded on the account without this log knowing.
    fn is_lost(&self, ledger: &Ledger, a: &str) -> Result<bool> {
        match ledger.account(a) {
            Some(account) if account.lost.is_some() => Ok(true),
            Some(account) if account.allowed => Ok(false),
            _ => self.marks.is_marked(a).map_err(mark_error),
        }
    }

    fn ledger(&self) -> MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Cancels every pending order of the AI once, or notes that none is left.
    async fn clear(&self, a: &str, failed: &mut HashSet<String>) -> Result<()> {
        // After an order that is still on its way.
        let _turn = self.turn.turn().await;
        let (orders, _) = self.lists(a).await?;
        let own: Vec<String> = {
            let ledger = self.ledger();
            let Some(account) = ledger.account(a).filter(|k| k.clearing) else { return Ok(()) };
            let own: Vec<_> = orders.into_iter().map(|o| o.ticket).filter(|t| account.owned.contains_key(t)).collect();
            // Just sent, and the server does not list it yet.
            let hidden = account.owned.values().any(|o| o.is_pending() && !o.listed && now() - o.since < LAG);
            if own.is_empty() && hidden {
                return Ok(());
            }
            own
        };
        if own.is_empty() {
            // The user should see what was filled before it could be cancelled.
            self.follow_fills(a).await?;
            let mut ledger = self.ledger();
            let unclear = ledger.account(a).map(|k| k.unknown_pending()).unwrap_or_default();
            ledger.settle(now(), a, LogEvent::Clearing { done: true, unclear });
        }
        for ticket in own {
            let by = Actor::Ai { client: USER.into() };
            let sent = self.core.cancel(a, &by, &ticket).await;
            // Unlike a trade it may be sent again while the server lists the
            // order. So it needs no entry before, and goes out even if the disk
            // is full. The log has only one failure of each order.
            let done = matches!(&sent, Ok(r) if !matches!(r.status, OrderStatus::Rejected | OrderStatus::Unknown));
            if !done && !failed.insert(ticket.clone()) {
                continue;
            }
            let mut ledger = self.ledger();
            if let Ok(id) = ledger.intent(now(), a, USER, &Action::Cancel { ticket }) {
                let event = match sent {
                    Ok(result) => LogEvent::Outcome { id, result },
                    Err(error) => LogEvent::NotSent { id, error },
                };
                ledger.settle(now(), a, event);
            }
        }
        Ok(())
    }

    fn record(&self, a: Option<&str>, event: LogEvent) -> Result<()> {
        self.ledger().record(now(), a, event).map_err(log_error)
    }

    async fn trade(&self, a: &str, client: &str, action: Action) -> Result<OrderResult> {
        if !action.is_finite() {
            return Err(invalid("every number must be finite"));
        }
        let refused = |action, error: ApiError| {
            let event = LogEvent::Refused { client: client.into(), action, error: error.clone() };
            // A refusal holds whether or not it could be logged.
            let _ = self.record(Some(a), event);
            Err(error)
        };
        // Held until the end, so that the same order again finds the result.
        let asked = match &action {
            Action::Place(r) => Some(self.turn.ask(format!("{a} {}", r.client_order_id)).await),
            _ => None,
        };
        if let Action::Place(r) = &action
            && let Some(known) = self.known_result(a, r)?
        {
            return Ok(known);
        }
        let turn = match &asked {
            Some(asked) => asked.turn().await,
            None => Ok(self.turn.turn().await),
        };
        let _turn = match turn {
            Ok(turn) => turn,
            Err(error) => return refused(action, error),
        };
        let (checked, policy) = match self.check(a, &action).await {
            Ok(ok) => ok,
            Err(error) => return refused(action, error),
        };

        let id = {
            // Under one lock with the permission: once `stop` has returned, at
            // most the one order that is already noted here still goes out.
            let mut ledger = self.ledger();
            if permitted(&ledger, a)? != policy {
                return Err(ApiError::new(ErrorCode::NotSent, "the user has just changed the limits, try again"));
            }
            ledger
                .intent(now(), a, client, &action)
                .map_err(|e| ApiError::new(ErrorCode::NotSent, format!("the AI log cannot be written: {e}")))?
        };
        let by = Actor::Ai { client: client.into() };
        let sent = match checked {
            Action::Place(mut r) => {
                let own_id = r.client_order_id;
                // Never the id of an order of the user, whose result and
                // ticket the core would hand out.
                r.client_order_id = format!("ai:{own_id}");
                self.core
                    .place_order(a, &by, r)
                    .await
                    .map(|result| OrderResult { client_order_id: Some(own_id), ..result })
            }
            Action::Modify { ticket, change } => self.core.modify(a, &by, &ticket, change).await,
            Action::Cancel { ticket } => self.core.cancel(a, &by, &ticket).await,
            Action::Close { ticket, volume } => self.core.close(a, &by, &ticket, volume).await,
        };
        let event = match &sent {
            Ok(result) => LogEvent::Outcome { id, result: result.clone() },
            Err(error) => LogEvent::NotSent { id, error: error.clone() },
        };
        self.ledger().settle(now(), a, event);
        sent
    }

    /// The result of an order that was already sent with this id.
    fn known_result(&self, a: &str, r: &OrderRequest) -> Result<Option<OrderResult>> {
        let ledger = self.ledger();
        let Some(placed) = ledger.account(a).and_then(|account| account.orders.get(&r.client_order_id)) else {
            return Ok(None);
        };
        if placed.request != *r {
            return Err(invalid("this clientOrderId was already used for a different order"));
        }
        let interrupted = || unknown(Some(r.client_order_id.clone()), "the order was interrupted");
        Ok(Some(placed.result.clone().unwrap_or_else(interrupted)))
    }

    /// Returns the action as it may be sent, and the limits it was held to.
    async fn check(&self, a: &str, action: &Action) -> Result<(Action, Policy)> {
        let policy = permitted(&self.ledger(), a)?;
        if self.core.connection(a).await? != ConnectionState::Connected {
            return Err(ApiError::new(ErrorCode::NotConnected, "the account is not connected"));
        }
        let account = self.core.account(a).await?;
        if let Some(why) = unsuitable(account.margin_mode) {
            return Err(ApiError::new(ErrorCode::TradingDisabled, why));
        }
        let followed = self.follow_fills(a).await;
        if matches!(action, Action::Place(_)) {
            followed?;
        }
        if let Some(ticket) = action.ticket() {
            let ledger = self.ledger();
            let known = ledger.account(a);
            if !known.is_some_and(|k| k.owned.contains_key(ticket)) {
                return Err(ApiError::new(ErrorCode::NotOwned, "the AI may only change what it opened itself"));
            }
            if known.is_some_and(|k| k.unknown_tickets.contains(ticket)) {
                return Err(limit("the last change of this ticket has an unknown outcome, the user must check it"));
            }
        }
        let checked = match action {
            Action::Place(r) => Action::Place(self.check_order(a, &policy, &account, r).await?),
            Action::Modify { ticket, change } => {
                let change = self.check_modify(a, &policy, &account, ticket, change).await?;
                Action::Modify { ticket: ticket.clone(), change }
            }
            Action::Cancel { ticket } => {
                if !self.core.pending_orders(a).await?.iter().any(|o| o.ticket == *ticket) {
                    return Err(not_found());
                }
                action.clone()
            }
            Action::Close { ticket, volume } => {
                let positions = self.core.positions(a).await?;
                let position = positions.iter().find(|p| p.ticket == *ticket).ok_or_else(not_found)?;
                if let Some(volume) = volume {
                    let symbols = self.symbols(a).await?;
                    // Closing is not limited, only checked against the steps.
                    let policy = Policy { max_volume: None, ..policy.clone() };
                    risk::volume(symbol(&symbols, &position.symbol)?, &policy, *volume)?;
                    if *volume > position.volume + 1e-9 {
                        return Err(invalid(format!("the position has only {} lots", position.volume)));
                    }
                }
                action.clone()
            }
        };
        Ok((checked, policy))
    }

    async fn check_order(
        &self,
        a: &str,
        policy: &Policy,
        account: &AccountInfo,
        r: &OrderRequest,
    ) -> Result<OrderRequest> {
        let mut r = r.clone();
        let id = &r.client_order_id;
        if id.is_empty() || id.len() > MAX_ID || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
            return Err(invalid("clientOrderId must have 1 to 60 letters, digits, '-', '_' or '.'"));
        }
        if r.comment.as_ref().is_some_and(|c| c.len() > MAX_COMMENT || c.chars().any(char::is_control)) {
            return Err(invalid(format!("the comment may have at most {MAX_COMMENT} bytes on one line")));
        }
        if self.ledger().account(a).is_some_and(|k| !k.unknown_orders.is_empty()) {
            return Err(limit("an earlier order has an unknown outcome, the user must check it first"));
        }
        if policy.symbols.as_ref().is_some_and(|names| !names.contains(&r.symbol)) {
            return Err(limit(format!("the AI may not trade {}", r.symbol)));
        }
        let quote = self.quote(a, &r.symbol).await?;
        let symbols = self.detailed_symbols(a, &r.symbol).await?;
        let s = symbol(&symbols, &r.symbol)?;
        if s.tradable == Some(false) {
            return Err(invalid(format!("{} cannot be traded", r.symbol)));
        }
        risk::volume(s, policy, r.volume)?;
        if let Some(price) = r.price {
            risk::trigger(r.kind, r.side, price, &quote)?;
        }
        let new = risk::exposure(&mut r, s, &quote, policy)?;
        self.check_exposure(a, policy, account, &symbols, s, new, &quote, None).await?;
        Ok(r)
    }

    async fn check_modify(
        &self,
        a: &str,
        policy: &Policy,
        account: &AccountInfo,
        ticket: &str,
        change: &Modify,
    ) -> Result<Modify> {
        let mut change = change.clone();
        let sl = match change.sl {
            Change::Clear if policy.needs_stop_loss() => {
                return Err(limit("the limits of the user do not allow removing a stop loss"));
            }
            Change::Set(sl) => Some(risk::price(sl, "sl")?),
            Change::Clear | Change::Keep => None,
        };
        let clears = change.sl == Change::Clear;
        let after = |old: Option<f64>| if clears { None } else { sl.or(old) };
        if let Change::Set(tp) = change.tp {
            risk::price(tp, "tp")?;
        }
        if let Some(p) = change.price {
            risk::price(p, "price")?;
        }

        let new_entry;
        let mut trigger = None;
        let (name, old) = if let Some(p) = self.core.positions(a).await?.into_iter().find(|p| p.ticket == ticket) {
            if change.price.is_some() {
                return Err(invalid("only pending orders have a price that can be changed"));
            }
            let old = Exposure { side: p.side, entry: p.open_price, sl: p.sl, volume: p.volume };
            new_entry = old.entry;
            (p.symbol, old)
        } else {
            let orders = self.core.pending_orders(a).await?;
            let o = orders.into_iter().find(|o| o.ticket == ticket).ok_or_else(not_found)?;
            let old = self.pending_exposure(a, &o);
            // The server may hide both, and would then take a kept value for
            // none. So they are always sent.
            let noted_tp = self.ledger().account(a).and_then(|k| k.owned.get(ticket)).and_then(|k| k.request.tp);
            if let (Change::Keep, Some(sl)) = (change.sl, old.sl) {
                change.sl = Change::Set(sl);
            }
            if let (Change::Keep, Some(tp)) = (change.tp, o.tp.or(noted_tp)) {
                change.tp = Change::Set(tp);
            }
            let entry = change.price.filter(|_| o.kind != OrderKind::StopLimit).unwrap_or(old.entry);
            if let Some(sl) = after(old.sl)
                && if o.side == Side::Buy { sl >= entry } else { sl <= entry }
            {
                return Err(invalid("the stop loss must be below the price of a buy and above the price of a sell"));
            }
            trigger = change.price.map(|p| (o.kind, o.side, p));
            new_entry = entry;
            (o.symbol, old)
        };
        let new = Exposure { entry: new_entry, sl: after(old.sl), ..old };

        let symbols = self.symbols(a).await?;
        let s = symbol(&symbols, &name)?;
        // Less risk is always allowed, also when a limit is already reached.
        let limits_loss = policy.max_risk_per_order.is_some() || policy.max_daily_loss.is_some();
        if change.price.is_none()
            && (!limits_loss || new.sl == old.sl || old.sl.is_some() && new.loss(s)? <= old.loss(s)?)
        {
            return Ok(change);
        }
        let quote = self.quote(a, &name).await?;
        if let Some((kind, side, price)) = trigger {
            risk::trigger(kind, side, price, &quote)?;
        }
        self.check_exposure(a, policy, account, &symbols, s, new, &quote, Some(ticket)).await?;
        Ok(change)
    }

    /// Holds a new or changed exposure to the limits, together with everything
    /// else the AI has open. `replaces` is the ticket that `new` stands for.
    #[allow(clippy::too_many_arguments)]
    async fn check_exposure(
        &self,
        a: &str,
        policy: &Policy,
        account: &AccountInfo,
        symbols: &HashMap<String, SymbolInfo>,
        s: &SymbolInfo,
        new: Exposure,
        quote: &Quote,
        replaces: Option<&str>,
    ) -> Result<()> {
        let currency = &account.currency;
        if let Some(max) = policy.max_risk_per_order {
            let loss = new.loss(s)?;
            if loss > max {
                return Err(limit(format!(
                    "the stop loss risks {loss:.2} {currency}, the limit is {max:.2} {currency} per order"
                )));
            }
        }
        if let Some(max) = policy.max_margin_per_order {
            let margin = new.margin(s, account.leverage)?;
            if margin > max {
                return Err(limit(format!(
                    "the order binds about {margin:.2} {currency} of margin, the limit is {max:.2} {currency}"
                )));
            }
        }

        // Also without any limit: it fails while it is not certain what is open.
        let open = self.open_exposures(a, replaces).await?;
        if let Some(max) = policy.max_open
            && replaces.is_none()
            && open.len() >= max as usize
        {
            return Err(limit(format!("the AI may have at most {max} open at a time")));
        }
        if let Some(max) = policy.max_daily_loss {
            let mut at_risk = new.loss(s)?;
            for (name, exposure) in &open {
                at_risk += exposure.loss(symbol(symbols, name)?)?;
            }
            let lost = self.lost_today(a, quote.time).await?;
            if lost + at_risk > max {
                return Err(limit(format!(
                    "today's loss of {lost:.2} plus {at_risk:.2} at risk exceeds the daily limit of {max:.2} {currency}"
                )));
            }
        }
        Ok(())
    }

    /// All pending orders and positions of the account.
    async fn lists(&self, a: &str) -> Result<(Vec<PendingOrder>, Vec<Position>)> {
        // Orders first: one that is filled in between is then seen twice
        // rather than not at all.
        let orders = self.core.pending_orders(a).await?;
        let positions = self.core.positions(a).await?;
        if let Some(account) = self.ledger().accounts.get_mut(a) {
            for ticket in orders.iter().map(|o| &o.ticket).chain(positions.iter().map(|p| &p.ticket)) {
                if let Some(o) = account.owned.get_mut(ticket) {
                    o.listed = true;
                }
            }
        }
        Ok((orders, positions))
    }

    /// Finds the positions that pending orders of the AI became. At a broker one
    /// limit order was measured, and its position had the same ticket. Nothing is
    /// known of stop and stop-limit orders, so what counts is the deal, which
    /// names the order and the position. If one lacks that and could belong to an
    /// order that is gone, the user has to look.
    async fn follow_fills(&self, a: &str) -> Result<()> {
        let waiting: HashMap<String, Owned> = match self.ledger().account(a) {
            Some(k) => k.owned.iter().filter(|(_, o)| o.is_pending()).map(|(t, o)| (t.clone(), o.clone())).collect(),
            None => return Ok(()),
        };
        let Some(since) = waiting.values().map(|o| o.since).min() else { return Ok(()) };
        let (orders, positions) = self.lists(a).await?;
        let listed: HashSet<_> =
            orders.into_iter().map(|o| o.ticket).chain(positions.into_iter().map(|p| p.ticket)).collect();
        // On the server's clock, which is less than a day away.
        let deals = self.core.deals(a, since - DAY, now() + 2 * DAY).await?;
        let opening = || deals.iter().filter(|d| d.entry == DealEntry::In);
        let missing = |id: &str| matches!(id, "" | "0");

        let mut ledger = self.ledger();
        for (ticket, order) in waiting {
            let Some(account) = ledger.accounts.get_mut(a) else { return Ok(()) };
            let (mut found, mut moved) = (false, false);
            for d in opening().filter(|d| d.order == ticket || d.position == ticket) {
                if missing(&d.position) {
                    continue;
                }
                found = true;
                moved |= d.position != ticket;
                let position =
                    || Owned { price: Some(d.price), listed: true, gone: None, followed: true, ..order.clone() };
                account.owned.entry(d.position.clone()).or_insert_with(position);
            }
            let Some(o) = account.owned.get_mut(&ticket) else { continue };
            if listed.contains(&ticket) || !o.listed && !moved {
                continue;
            }
            // Its deal may come a moment later than its end.
            let gone = *o.gone.get_or_insert(now());
            o.followed = found || now() - gone > LAG;
            if moved {
                // The position counts instead.
                o.since = 0;
            }
            let r = &order.request;
            let owned = &account.owned;
            let unclear = |d: &Deal| {
                (missing(&d.order) && !owned.contains_key(&d.position) || d.order == ticket && missing(&d.position))
                    && (&d.symbol, d.side) == (&r.symbol, r.side)
                    && d.volume <= r.volume + 1e-9
            };
            if !found && opening().any(unclear) {
                let event = LogEvent::Untraced { ticket, client_order_id: r.client_order_id.clone() };
                ledger.settle(now(), a, event);
            }
        }
        Ok(())
    }

    /// Positions and pending orders of the AI, except the ticket `without`.
    async fn open_exposures(&self, a: &str, without: Option<&str>) -> Result<Vec<(String, Exposure)>> {
        let (orders, positions) = self.lists(a).await?;
        let mut owned = self.ledger().account(a).map(|k| k.owned.clone()).unwrap_or_default();
        if let Some(ticket) = without {
            owned.remove(ticket);
        }
        let mut open = Vec::new();
        // An order that is filled in part is on both lists.
        let mut seen = Vec::new();
        for p in positions {
            if owned.contains_key(&p.ticket) {
                seen.push(p.ticket);
                open.push((p.symbol, Exposure { side: p.side, entry: p.open_price, sl: p.sl, volume: p.volume }));
            }
        }
        for o in orders {
            if owned.contains_key(&o.ticket) {
                let exposure = self.pending_exposure(a, &o);
                open.push((o.symbol, exposure));
                seen.push(o.ticket);
            }
        }
        owned.retain(|ticket, _| !seen.contains(ticket));
        // Just sent and not listed yet, or already closed again.
        let missing = |o: &Owned| may_be_open("", o, now(), &[]);
        let deals = match owned.values().filter(|o| missing(o)).map(|o| o.since).min() {
            // On the server's clock, which is less than a day away.
            Some(since) => self.core.deals(a, since - DAY, now() + 2 * DAY).await?,
            None => return Ok(open),
        };
        for (_, o) in owned.into_iter().filter(|(ticket, o)| may_be_open(ticket, o, now(), &deals)) {
            let r = o.request;
            let entry = match r.stop_limit_price.or(r.price).or(o.price) {
                Some(entry) => entry,
                None => {
                    let q = self.quote(a, &r.symbol).await?;
                    if r.side == Side::Buy { q.ask } else { q.bid }
                }
            };
            open.push((r.symbol, Exposure { side: r.side, entry, sl: r.sl, volume: r.volume }));
        }
        Ok(open)
    }

    fn pending_exposure(&self, a: &str, o: &PendingOrder) -> Exposure {
        // The server may not tell the stop loss of a pending order.
        let noted = || self.ledger().account(a).and_then(|k| k.owned.get(&o.ticket)).and_then(|k| k.request.sl);
        let sl = o.sl.or_else(noted);
        Exposure { side: o.side, entry: o.stop_limit_price.unwrap_or(o.price), sl, volume: o.volume }
    }

    /// What the AI has lost since midnight of the server's clock. A profit
    /// does not raise the limit.
    async fn lost_today(&self, a: &str, server_time: i64) -> Result<f64> {
        let midnight = server_time - server_time.rem_euclid(DAY);
        let deals = self.core.deals(a, midnight, midnight + 2 * DAY).await?;
        let mut ledger = self.ledger();
        let Some(account) = ledger.account(a) else { return Ok(0.0) };
        let (result, mixed) = risk::result_of(&deals, |ticket| account.owned.contains_key(ticket));
        if !result.is_finite() {
            return Err(limit("today's result is unknown"));
        }
        let new: Vec<_> = mixed.into_iter().filter(|order| !account.mixed_closes.contains_key(order)).collect();
        for order in new {
            ledger.record(now(), Some(a), LogEvent::MixedClose { order }).map_err(log_error)?;
        }
        if ledger.account(a).is_some_and(|k| k.mixed_closes.values().any(|checked| !checked)) {
            let message = "a position of the AI was closed against one of somebody else, the user must check it first";
            return Err(limit(message));
        }
        Ok((-result).max(0.0))
    }

    async fn symbols(&self, a: &str) -> Result<HashMap<String, SymbolInfo>> {
        Ok(self.core.symbols(a).await?.into_iter().map(|s| (s.name.clone(), s)).collect())
    }

    /// The broker tells the volumes of a symbol only once it is watched, and
    /// maybe after its first quote. What is still missing later stays unknown.
    async fn detailed_symbols(&self, a: &str, name: &str) -> Result<HashMap<String, SymbolInfo>> {
        let deadline = tokio::time::Instant::now() + DETAILS_WAIT;
        loop {
            let symbols = self.symbols(a).await?;
            if symbol(&symbols, name)?.volume_min.is_some() || tokio::time::Instant::now() >= deadline {
                return Ok(symbols);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn quote(&self, a: &str, symbol: &str) -> Result<Quote> {
        let fresh = |q: Result<Quote>| match q {
            Ok(q) if q.stale => Ok(None),
            Ok(q) => Ok(Some(q)),
            Err(e) if e.code == ErrorCode::NoQuote => Ok(None),
            Err(e) => Err(e),
        };
        self.keep_watching(a, symbol).await?;
        let deadline = tokio::time::Instant::now() + QUOTE_WAIT;
        loop {
            if let Some(quote) = fresh(self.core.quote(a, symbol).await)? {
                return Ok(quote);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(ApiError::new(ErrorCode::NoQuote, format!("there is no current quote of {symbol}")));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn keep_watching(&self, a: &str, symbol: &str) -> Result<()> {
        let watched = || self.watched.lock().unwrap_or_else(PoisonError::into_inner);
        if watched().iter().any(|(account, name, _)| account == a && name == symbol) {
            return Ok(());
        }
        let watch = self.core.watch(a, &[symbol.to_owned()]).await?;
        let mut watched = watched();
        watched.push_back((a.into(), symbol.into(), watch));
        if watched.len() > WATCHED {
            watched.pop_front();
        }
        Ok(())
    }
}

/// Why an AI cannot trade on such an account, whatever the user allows.
pub fn unsuitable(mode: Option<MarginMode>) -> Option<&'static str> {
    match mode {
        Some(MarginMode::Hedging) => None,
        Some(_) => Some(
            "this is a netting account: it has only one position per symbol, so an order of the AI would merge with \
             positions of the user or of other programs. LumenView does not support that for an AI yet",
        ),
        None => Some("the broker has not told yet whether this is a hedging account, which an AI needs to trade"),
    }
}

fn permitted(ledger: &Ledger, a: &str) -> Result<Policy> {
    let refuse = |message| Err(ApiError::new(ErrorCode::TradingDisabled, message));
    if ledger.stopped {
        return refuse("the user has stopped all trading by AI");
    }
    match ledger.account(a) {
        Some(account) if account.policy.enabled => Ok(account.policy.clone()),
        _ => refuse("the user has not allowed the AI to trade on this account"),
    }
}

fn symbol<'a>(symbols: &'a HashMap<String, SymbolInfo>, name: &str) -> Result<&'a SymbolInfo> {
    symbols.get(name).ok_or_else(|| ApiError::new(ErrorCode::UnknownSymbol, format!("{name} does not exist")))
}

fn not_found() -> ApiError {
    ApiError::new(ErrorCode::NotFound, "there is no open position or pending order with this ticket")
}

#[async_trait]
impl Core for Guard {
    async fn accounts(&self) -> Result<Vec<AccountInfo>> {
        self.0.core.accounts().await
    }
    async fn connection(&self, a: &str) -> Result<ConnectionState> {
        self.0.core.connection(a).await
    }
    async fn account(&self, a: &str) -> Result<AccountInfo> {
        self.0.core.account(a).await
    }
    async fn symbols(&self, a: &str) -> Result<Vec<SymbolInfo>> {
        self.0.core.symbols(a).await
    }
    async fn quote(&self, a: &str, symbol: &str) -> Result<Quote> {
        self.0.core.quote(a, symbol).await
    }
    async fn candles(&self, a: &str, symbol: &str, tf: Timeframe, to: Option<i64>, count: u32) -> Result<Vec<Candle>> {
        self.0.core.candles(a, symbol, tf, to, count).await
    }
    async fn ticks(&self, a: &str, symbol: &str, from: i64, to: i64, most: usize) -> Result<Recording> {
        self.0.core.ticks(a, symbol, from, to, most).await
    }
    async fn positions(&self, a: &str) -> Result<Vec<Position>> {
        self.0.core.positions(a).await
    }
    async fn pending_orders(&self, a: &str) -> Result<Vec<PendingOrder>> {
        self.0.core.pending_orders(a).await
    }
    async fn deals(&self, a: &str, from: i64, to: i64) -> Result<Vec<Deal>> {
        self.0.core.deals(a, from, to).await
    }
    fn events(&self, a: &str) -> Result<broadcast::Receiver<Event>> {
        self.0.core.events(a)
    }
    async fn watch(&self, a: &str, symbols: &[String]) -> Result<Watch> {
        self.0.core.watch(a, symbols).await
    }
    async fn watch_candles(&self, a: &str, symbol: &str, tf: Timeframe) -> Result<Watch> {
        self.0.core.watch_candles(a, symbol, tf).await
    }
    async fn watch_depth(&self, a: &str, symbols: &[String]) -> Result<Watch> {
        self.0.core.watch_depth(a, symbols).await
    }
    async fn depth(&self, a: &str, symbol: &str) -> Result<Depth> {
        self.0.core.depth(a, symbol).await
    }
    async fn depth_history(&self, a: &str, symbol: &str, from: i64) -> Result<DepthHistory> {
        self.0.core.depth_history(a, symbol, from).await
    }

    async fn place_order(&self, a: &str, by: &Actor, order: OrderRequest) -> Result<OrderResult> {
        match by {
            Actor::User => self.0.core.place_order(a, by, order).await,
            Actor::Ai { client } => self.ai(a, client, Action::Place(order)).await,
        }
    }
    async fn modify(&self, a: &str, by: &Actor, ticket: &str, change: Modify) -> Result<OrderResult> {
        match by {
            Actor::User => self.0.core.modify(a, by, ticket, change).await,
            Actor::Ai { client } => self.ai(a, client, Action::Modify { ticket: ticket.into(), change }).await,
        }
    }
    async fn cancel(&self, a: &str, by: &Actor, ticket: &str) -> Result<OrderResult> {
        match by {
            Actor::User => self.0.core.cancel(a, by, ticket).await,
            Actor::Ai { client } => self.ai(a, client, Action::Cancel { ticket: ticket.into() }).await,
        }
    }
    async fn close(&self, a: &str, by: &Actor, ticket: &str, volume: Option<f64>) -> Result<OrderResult> {
        match by {
            Actor::User => self.0.core.close(a, by, ticket, volume).await,
            Actor::Ai { client } => self.ai(a, client, Action::Close { ticket: ticket.into(), volume }).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_day_begins_at_midnight_of_the_server() {
        const HOUR: i64 = 3_600_000;
        // 21:00 UTC is 23:00 on a server two hours ahead.
        let since = 21 * HOUR;
        assert!(!next_day(since, since + HOUR - 1, Some(120)));
        assert!(next_day(since, since + HOUR, Some(120)));
        assert!(!next_day(since, since + DAY - 1, None));
        assert!(next_day(since, since + DAY, None));
        assert!(!next_day(since, since - DAY, Some(120)));
    }

    fn deal(entry: DealEntry, volume: f64) -> Deal {
        Deal {
            ticket: "1".into(),
            order: "2".into(),
            position: "7".into(),
            symbol: "EURUSD".into(),
            side: Side::Buy,
            entry,
            volume,
            price: 1.1,
            profit: 0.0,
            commission: 0.0,
            swap: 0.0,
            time: 0,
            magic: None,
            comment: None,
        }
    }

    #[test]
    fn an_order_that_was_never_listed_is_open_until_a_deal_proves_otherwise() {
        let request = OrderRequest {
            client_order_id: "1".into(),
            symbol: "EURUSD".into(),
            side: Side::Buy,
            kind: OrderKind::Market,
            volume: 0.02,
            price: None,
            stop_limit_price: None,
            sl: Some(1.0),
            tp: None,
            max_deviation_points: None,
            comment: None,
        };
        let mut o = Owned { request, since: 1, price: Some(1.1), listed: false, gone: None, followed: false };
        let late = 1 + 10 * LAG;
        assert!(may_be_open("7", &o, late, &[]));
        assert!(may_be_open("7", &o, late, &[deal(DealEntry::In, 0.02), deal(DealEntry::Out, 0.01)]));
        assert!(may_be_open("8", &o, late, &[deal(DealEntry::Out, 0.02)]));
        assert!(!may_be_open("7", &o, late, &[deal(DealEntry::In, 0.02), deal(DealEntry::Out, 0.02)]));
        o.listed = true;
        assert!(!may_be_open("7", &o, late, &[]));
        assert!(may_be_open("7", &o, LAG / 2, &[]));
        // Closed or cancelled by the AI itself.
        (o.listed, o.since) = (false, 0);
        assert!(!may_be_open("7", &o, late, &[]));
    }

    #[cfg(feature = "sim")]
    #[tokio::test]
    async fn old_lists_free_no_place_for_new_orders() {
        use crate::sim::{ACCOUNT, MemoryMarks, SimCore};
        let dir = tempfile::tempdir().unwrap();
        let sim = Arc::new(SimCore::default());
        let guard = Guard::open(sim.clone(), &dir.path().join("log"), Arc::new(MemoryMarks::default())).unwrap();
        let policy =
            Policy { enabled: true, symbols: Some(vec!["EURUSD".into()]), max_open: Some(1), ..Policy::default() };
        guard.set_policy(ACCOUNT, policy.clone()).unwrap();
        let buy = |id: &str| OrderRequest {
            client_order_id: id.into(),
            symbol: "EURUSD".into(),
            side: Side::Buy,
            kind: OrderKind::Market,
            volume: 0.01,
            price: None,
            stop_limit_price: None,
            sl: Some(1.095),
            tp: None,
            max_deviation_points: None,
            comment: None,
        };
        let ai = Actor::Ai { client: "test".into() };
        let ticket = guard.place_order(ACCOUNT, &ai, buy("1")).await.unwrap().ticket.unwrap();
        // As if it had been sent long ago and the lists had never shown it.
        sim.state().positions.clear();
        {
            let mut ledger = guard.0.ledger();
            let owned = ledger.accounts.get_mut(ACCOUNT).unwrap().owned.get_mut(&ticket).unwrap();
            (owned.since, owned.listed) = (now() - 10 * LAG, false);
        }
        let refused = async |id| guard.place_order(ACCOUNT, &ai, buy(id)).await.unwrap_err().code;
        assert_eq!(refused("2").await, ErrorCode::LimitExceeded);
        // Neither a check by the user nor a logout makes the lists newer.
        guard.acknowledge(ACCOUNT).await.unwrap();
        guard.revoke(ACCOUNT).unwrap();
        guard.set_policy(ACCOUNT, policy).unwrap();
        assert_eq!(refused("3").await, ErrorCode::LimitExceeded);
        guard.logged_in(ACCOUNT);
        guard.place_order(ACCOUNT, &ai, buy("4")).await.unwrap();
    }
}
