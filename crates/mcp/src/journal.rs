//! What happened lately, so that an AI can wait for it and misses nothing
//! between two calls.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use lumenview_api::{Core, Event};
use lumenview_guard::Guard;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;
use tokio::task::JoinHandle;

const KEPT: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Kind {
    /// The connection to the broker changed.
    Connection,
    /// A position was opened, changed or closed, by anybody.
    PositionsChanged,
    /// A pending order was placed, changed or removed, by anybody.
    OrdersChanged,
    /// The result of an order, also one that became clear later.
    Order,
    /// An indicator or strategy with alerts switched on reports something.
    Alert,
    /// The setup, the bias or the notes in the analysis of a chart changed. Comes only for the charts in `analysis`.
    Analysis,
    /// Too much happened at once. Read the current state again.
    Missed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    pub id: u64,
    /// This computer's clock, in Unix milliseconds.
    pub at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub data: Value,
}

pub(crate) struct Journal {
    entries: Mutex<VecDeque<Entry>>,
    /// The id of the newest entry.
    newest: watch::Sender<u64>,
    recorders: Mutex<HashMap<String, JoinHandle<()>>>,
}

impl Default for Journal {
    fn default() -> Self {
        Self { entries: Mutex::default(), newest: watch::channel(0).0, recorders: Mutex::default() }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Journal {
    pub fn push(&self, account: Option<&str>, kind: Kind, data: Value) {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let mut entries = lock(&self.entries);
        let id = *self.newest.borrow() + 1;
        entries.push_back(Entry { id, at, account_id: account.map(Into::into), kind, data });
        if entries.len() > KEPT {
            entries.pop_front();
        }
        self.newest.send_replace(id);
    }

    pub fn newest(&self) -> u64 {
        *self.newest.borrow()
    }

    pub fn follow(&self) -> watch::Receiver<u64> {
        self.newest.subscribe()
    }

    /// Entries after `id`, and whether older ones are already gone. Those of kind [`Kind::Analysis`] if `charts` wants them, whatever `kinds` says.
    pub fn after(
        &self,
        id: u64,
        account: &str,
        kinds: Option<&[Kind]>,
        charts: impl Fn(&Value) -> bool,
    ) -> (Vec<Entry>, bool) {
        let entries = lock(&self.entries);
        let gone = entries.front().is_some_and(|e| e.id > id + 1);
        let wanted = |e: &&Entry| {
            e.id > id
                && e.account_id.as_deref().is_none_or(|a| a == account)
                && match e.kind {
                    Kind::Analysis => charts(&e.data),
                    Kind::Missed => true,
                    kind => kinds.is_none_or(|k| k.contains(&kind)),
                }
        };
        (entries.iter().filter(wanted).cloned().collect(), gone)
    }
}

/// Notes the events of an account from now on, if nobody does that yet.
pub(crate) fn record(ui: &crate::Ui, guard: &Guard, a: &str) {
    let mut recorders = lock(&ui.journal().recorders);
    if recorders.get(a).is_some_and(|r| !r.is_finished()) {
        return;
    }
    // Logged out. The next call tries again.
    let Ok(mut events) = guard.events(a) else { return };
    let (ui, account) = (ui.clone(), a.to_owned());
    let task = tokio::spawn(async move {
        loop {
            let (kind, data) = match events.recv().await {
                Ok(Event::Quote(_) | Event::Candle { .. } | Event::Account(_)) => continue,
                Ok(Event::Connection(state)) => (Kind::Connection, json!(state)),
                Ok(Event::PositionsChanged) => (Kind::PositionsChanged, Value::Null),
                Ok(Event::OrdersChanged) => (Kind::OrdersChanged, Value::Null),
                Ok(Event::Order(mut result)) => {
                    // The guard puts this in front of the ids of the AI.
                    if let Some(own) = result.client_order_id.as_deref().and_then(|id| id.strip_prefix("ai:")) {
                        result.client_order_id = Some(own.to_owned());
                    }
                    (Kind::Order, json!(result))
                }
                Err(RecvError::Lagged(_)) => (Kind::Missed, Value::Null),
                Err(RecvError::Closed) => return,
            };
            ui.journal().push(Some(&account), kind, data);
        }
    });
    recorders.insert(a.into(), task);
}

/// Notes when an analysis says something new, whoever asked for it.
pub(crate) fn record_analyses(ui: &crate::Ui, analyses: &Arc<dyn crate::Analyses>) {
    let mut recorders = lock(&ui.journal().recorders);
    // No account has this name.
    if recorders.get("").is_some_and(|r| !r.is_finished()) {
        return;
    }
    let (ui, mut changes) = (ui.clone(), analyses.changes());
    let task = tokio::spawn(async move {
        loop {
            match changes.recv().await {
                Ok(c) if c.notable => {
                    let data = json!({"symbol": c.symbol, "timeframe": c.timeframe, "revision": c.revision});
                    ui.journal().push(Some(&c.account), Kind::Analysis, data);
                }
                Ok(_) => {}
                Err(RecvError::Lagged(_)) => ui.journal().push(None, Kind::Missed, Value::Null),
                Err(RecvError::Closed) => return,
            }
        }
    });
    recorders.insert(String::new(), task);
}
