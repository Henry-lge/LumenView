//! The log of everything an AI tried, and the state that follows from it.
//!
//! An intent is on disk before the order is sent. If the program dies in
//! between, the order counts as unknown after the restart, never as unsent.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use lumenview_api::{ApiError, Change, Modify, OrderKind, OrderRequest, OrderResult, OrderStatus};
use serde::{Deserialize, Serialize};

use crate::Policy;

const RECENT: usize = 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Place(OrderRequest),
    Modify { ticket: String, change: Modify },
    Cancel { ticket: String },
    Close { ticket: String, volume: Option<f64> },
}

impl Action {
    /// Whether every number is one. JSON has no others, so the log could not
    /// be read again.
    pub(crate) fn is_finite(&self) -> bool {
        let numbers = match self {
            Action::Place(r) => vec![Some(r.volume), r.price, r.stop_limit_price, r.sl, r.tp],
            Action::Modify { change, .. } => {
                let set = |c| if let Change::Set(v) = c { Some(v) } else { None };
                vec![change.price, set(change.sl), set(change.tp)]
            }
            Action::Cancel { .. } => vec![],
            Action::Close { volume, .. } => vec![*volume],
        };
        numbers.into_iter().flatten().all(f64::is_finite)
    }

    pub(crate) fn ticket(&self) -> Option<&str> {
        match self {
            Action::Place(_) => None,
            Action::Modify { ticket, .. } | Action::Cancel { ticket } | Action::Close { ticket, .. } => Some(ticket),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LogEvent {
    /// A limit or a missing permission stopped it. Nothing was sent.
    Refused {
        client: String,
        action: Action,
        error: ApiError,
    },
    /// About to be sent.
    Intent {
        id: u64,
        client: String,
        action: Action,
    },
    Outcome {
        id: u64,
        result: OrderResult,
    },
    /// The core did not send it.
    NotSent {
        id: u64,
        error: ApiError,
    },
    /// The user compared the unknown results, or after [`LogEvent::Lost`] all
    /// open positions, with the account.
    Acknowledged,
    /// A position of the AI was closed against one of somebody else, by the
    /// closing order `order`. The share of the AI in the result is unknown.
    MixedClose {
        order: String,
    },
    /// A pending order is gone, and a deal without an order or position could be
    /// its own. Counts as an order with unknown outcome.
    #[serde(rename_all = "camelCase")]
    Untraced {
        ticket: String,
        client_order_id: String,
    },
    /// All pending orders of the AI are to be cancelled, or none is left. The
    /// begin is only noted if the emergency stop was not the reason.
    Clearing {
        done: bool,
        /// Pending orders with unknown outcome: without a ticket nobody could
        /// cancel them, and they may still be at the broker.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        unclear: Vec<String>,
    },
    /// The AI has traded here before, but the log does not know about it.
    Lost,
    Policy {
        #[serde(deserialize_with = "crate::policy::logged")]
        policy: Policy,
    },
    /// The emergency stop, for all accounts.
    Stopped {
        stopped: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// Unix milliseconds by this computer's clock.
    pub time: i64,
    /// `None` for [`LogEvent::Stopped`].
    pub account_id: Option<String>,
    pub event: LogEvent,
}

/// An order of the AI. `result` is `None` while the outcome is open.
#[derive(Clone)]
pub(crate) struct Placed {
    pub request: OrderRequest,
    pub result: Option<OrderResult>,
}

/// A position or pending order that the AI opened.
#[derive(Clone)]
pub(crate) struct Owned {
    /// With stop loss and take profit as they were last set by the AI.
    pub request: OrderRequest,
    /// When it was sent, 0 once the AI has closed or cancelled it.
    pub since: i64,
    /// What a market order was filled at.
    pub price: Option<f64>,
    /// The server has listed it, or its lists are newer than the order. Only
    /// then does its absence from them mean that it is gone.
    pub listed: bool,
    /// When a listed pending order was first missing from the lists.
    pub gone: Option<i64>,
    /// It is gone, and what became of it is known or was left to the user.
    pub followed: bool,
}

impl Owned {
    /// Whether it may be a pending order, or one of which the position still has
    /// to be found.
    pub fn is_pending(&self) -> bool {
        self.request.kind != OrderKind::Market && self.since != 0 && !self.followed
    }
}

#[derive(Default)]
pub(crate) struct Account {
    pub policy: Policy,
    /// This log has seen the AI being allowed to trade here.
    pub allowed: bool,
    /// When the loss of an earlier log was noticed, until the user has checked.
    pub lost: Option<i64>,
    pub orders: HashMap<String, Placed>,
    pub owned: HashMap<String, Owned>,
    /// Placed orders that nobody knows the outcome of.
    pub unknown_orders: HashSet<String>,
    /// Tickets with a change of unknown outcome.
    pub unknown_tickets: HashSet<String>,
    /// Orders of [`LogEvent::MixedClose`], and whether the user has checked.
    pub mixed_closes: HashMap<String, bool>,
    /// All pending orders are to be cancelled, see [`crate::Guard::stop`].
    pub clearing: bool,
}

pub(crate) struct Ledger {
    file: File,
    /// Length up to the last complete entry.
    len: u64,
    next_id: u64,
    open: HashMap<u64, (String, Action)>,
    pub accounts: HashMap<String, Account>,
    pub stopped: bool,
    pub recent: VecDeque<LogEntry>,
}

impl Ledger {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(path)?;
        file.try_lock().map_err(|e| io::Error::other(format!("the AI log is in use by another process: {e}")))?;
        let mut text = Vec::new();
        file.read_to_end(&mut text)?;

        let mut ledger = Self {
            file,
            len: 0,
            next_id: 1,
            open: HashMap::new(),
            accounts: HashMap::new(),
            stopped: false,
            recent: VecDeque::new(),
        };
        // A last line without its end was cut off while writing, and nothing
        // is sent before its line is complete. Any other damage is an error:
        // forgetting an entry could mean forgetting a limit.
        for line in text.split_inclusive(|b| *b == b'\n').filter(|l| l.ends_with(b"\n")) {
            let entry = serde_json::from_slice(line)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("the AI log is damaged: {e}")))?;
            ledger.len += line.len() as u64;
            ledger.apply(entry);
        }
        // Whatever is still open was interrupted.
        for (account, action) in std::mem::take(&mut ledger.open).into_values() {
            ledger.accounts.entry(account).or_default().mark_unknown(&action);
        }
        // The permission ends with the program, everything else stays.
        ledger.end_permissions();
        for account in ledger.accounts.values_mut() {
            // The first login of this start is still to come.
            account.lists_are_new();
        }
        Ok(ledger)
    }

    /// No AI may trade on any account. Symbols and limits stay.
    pub fn end_permissions(&mut self) {
        self.accounts.values_mut().for_each(|a| a.policy.enabled = false);
    }

    /// Nothing can be written from now on, as on a full disk.
    #[cfg(feature = "sim")]
    pub fn fail(&mut self, path: &Path) -> io::Result<()> {
        self.file = File::open(path)?;
        Ok(())
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.accounts.get(id)
    }

    /// Writes to disk first. After an error nothing has changed.
    pub fn record(&mut self, time: i64, account_id: Option<&str>, event: LogEvent) -> io::Result<()> {
        let entry = LogEntry { time, account_id: account_id.map(Into::into), event };
        let mut line = serde_json::to_vec(&entry)?;
        line.push(b'\n');
        // Overwrites what a failed attempt may have left behind.
        self.file.set_len(self.len)?;
        self.file.seek(SeekFrom::Start(self.len))?;
        self.file.write_all(&line)?;
        self.file.sync_data()?;
        self.len += line.len() as u64;
        self.apply(entry);
        Ok(())
    }

    pub fn intent(&mut self, time: i64, account: &str, client: &str, action: &Action) -> io::Result<u64> {
        let id = self.next_id;
        self.record(time, Some(account), LogEvent::Intent { id, client: client.into(), action: action.clone() })?;
        Ok(id)
    }

    /// Like [`Ledger::record`], but what happened counts even if the disk
    /// fails. After a restart the order is then unknown.
    pub fn settle(&mut self, time: i64, account: &str, event: LogEvent) {
        if self.record(time, Some(account), event.clone()).is_err() {
            self.apply(LogEntry { time, account_id: Some(account.into()), event });
        }
    }

    fn apply(&mut self, entry: LogEntry) {
        let id = entry.account_id.clone().unwrap_or_default();
        match &entry.event {
            LogEvent::Refused { .. } => {}
            LogEvent::Intent { id: n, action, .. } => {
                self.next_id = self.next_id.max(n + 1);
                self.open.insert(*n, (id.clone(), action.clone()));
                if let Action::Place(r) = action {
                    let placed = Placed { request: r.clone(), result: None };
                    self.accounts.entry(id).or_default().orders.insert(r.client_order_id.clone(), placed);
                }
            }
            LogEvent::Outcome { id: n, result } => {
                if let Some((_, action)) = self.open.remove(n) {
                    self.accounts.entry(id).or_default().settle(entry.time, &action, result);
                }
            }
            LogEvent::NotSent { id: n, .. } => {
                if let Some((_, Action::Place(r))) = self.open.remove(n) {
                    self.accounts.entry(id).or_default().orders.remove(&r.client_order_id);
                }
            }
            LogEvent::Acknowledged => {
                let account = self.accounts.entry(id).or_default();
                account.unknown_orders.clear();
                account.unknown_tickets.clear();
                account.mixed_closes.values_mut().for_each(|checked| *checked = true);
                account.allowed |= account.lost.take().is_some();
            }
            LogEvent::MixedClose { order } => {
                self.accounts.entry(id).or_default().mixed_closes.entry(order.clone()).or_insert(false);
            }
            LogEvent::Untraced { ticket, client_order_id } => {
                let account = self.accounts.entry(id).or_default();
                account.unknown_orders.insert(client_order_id.clone());
                if let Some(owned) = account.owned.get_mut(ticket) {
                    owned.followed = true;
                }
            }
            LogEvent::Clearing { done, .. } => {
                let account = self.accounts.entry(id).or_default();
                if *done { account.clearing = false } else { account.start_clearing() }
            }
            LogEvent::Lost => self.accounts.entry(id).or_default().lost = Some(entry.time),
            LogEvent::Policy { policy } => {
                let account = self.accounts.entry(id).or_default();
                account.policy = policy.clone();
                account.allowed |= policy.enabled;
            }
            LogEvent::Stopped { stopped } => {
                self.stopped = *stopped;
                self.end_permissions();
                if *stopped {
                    self.accounts.values_mut().for_each(Account::start_clearing);
                }
            }
        }
        self.recent.push_back(entry);
        if self.recent.len() > RECENT {
            self.recent.pop_front();
        }
    }
}

impl Account {
    /// See [`crate::Guard::logged_in`].
    pub fn lists_are_new(&mut self) {
        self.owned.values_mut().for_each(|o| o.listed = true);
    }

    /// Pending orders of which nobody knows whether they are at the broker.
    pub fn unknown_pending(&self) -> Vec<String> {
        let pending = |id: &&String| self.orders.get(*id).is_some_and(|p| p.request.kind != OrderKind::Market);
        self.unknown_orders.iter().filter(pending).cloned().collect()
    }

    /// Ends the permission, and has all pending orders cancelled if there may be
    /// any. That includes one that is just being sent.
    pub fn start_clearing(&mut self) {
        self.policy.enabled = false;
        let sending = |p: &Placed| p.result.is_none() && p.request.kind != OrderKind::Market;
        self.clearing |= self.owned.values().any(Owned::is_pending) || self.orders.values().any(sending);
    }

    fn mark_unknown(&mut self, action: &Action) {
        match action {
            Action::Place(r) => self.unknown_orders.insert(r.client_order_id.clone()),
            other => self.unknown_tickets.insert(other.ticket().unwrap_or_default().into()),
        };
    }

    fn settle(&mut self, time: i64, action: &Action, result: &OrderResult) {
        // Without a ticket nobody could tell later that it is the AI's.
        let untraceable = matches!(action, Action::Place(_)) && result.ticket.is_none();
        if result.status == OrderStatus::Unknown || (untraceable && result.status != OrderStatus::Rejected) {
            self.mark_unknown(action);
        }
        match action {
            Action::Place(r) => {
                if let Some(placed) = self.orders.get_mut(&r.client_order_id) {
                    placed.result = Some(result.clone());
                }
                if let (Some(ticket), true) = (&result.ticket, result.status != OrderStatus::Rejected) {
                    let owned = Owned {
                        request: r.clone(),
                        since: time,
                        price: result.price,
                        listed: false,
                        gone: None,
                        followed: false,
                    };
                    self.owned.insert(ticket.clone(), owned);
                }
            }
            Action::Modify { ticket, change } if result.status != OrderStatus::Rejected => {
                if let Some(owned) = self.owned.get_mut(ticket) {
                    let new = |change, old| match change {
                        Change::Keep => old,
                        Change::Clear => None,
                        Change::Set(v) => Some(v),
                    };
                    owned.request.sl = new(change.sl, owned.request.sl);
                    owned.request.tp = new(change.tp, owned.request.tp);
                }
            }
            // A cancelled order that was filled is a position now.
            Action::Cancel { ticket } if result.status == OrderStatus::Placed => {
                if let Some(owned) = self.owned.get_mut(ticket) {
                    owned.since = 0;
                }
            }
            Action::Close { ticket, volume: None }
                if !matches!(result.status, OrderStatus::Rejected | OrderStatus::Unknown | OrderStatus::Partial) =>
            {
                if let Some(owned) = self.owned.get_mut(ticket) {
                    owned.since = 0;
                }
            }
            _ => {}
        }
    }
}
