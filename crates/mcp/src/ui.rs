//! The way from the AI into the open window and back.
//!
//! Charts, drawings, indicators and layouts live in the interface, so the
//! window carries out what concerns them. It only knows a fixed list of
//! commands (`web/src/remote`), none of which trades or signs in.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use lumenview_api::{ApiError, ErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

use crate::journal::{Journal, Kind};

/// The window answers sooner, even if it still waits for candles.
const ANSWER: Duration = Duration::from_secs(40);
const SEND: Duration = Duration::from_secs(10);
/// For pictures and scripts.
const MAX_MESSAGE: usize = 16 << 20;
const QUEUE: usize = 64;

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Failed {
    /// Certainly nothing was changed.
    Refused(ApiError),
    /// The window got the command, or may have, but did not answer, or it
    /// failed on the way.
    Unknown(String),
}

type Reply = Result<Value, Failed>;

/// The open windows of LumenView.
#[derive(Clone, Default)]
pub struct Ui(Arc<Inner>);

#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    journal: Journal,
}

#[derive(Default)]
struct State {
    next: u64,
    /// The one used last is at the end and gets the commands.
    windows: Vec<Window>,
}

struct Window {
    id: u64,
    send: mpsc::Sender<String>,
    waiting: HashMap<u64, oneshot::Sender<Reply>>,
}

/// What a window says.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
enum Said {
    Value {
        id: u64,
        value: Value,
    },
    Error {
        id: u64,
        error: ApiError,
    },
    /// Something unexpected happened, perhaps after a change.
    Failed {
        id: u64,
        message: String,
    },
    /// The user works in this one now.
    Focus {},
    /// An alert of a script or an alarm.
    Alert(Value),
}

impl Ui {
    pub(crate) fn journal(&self) -> &Journal {
        &self.0.journal
    }

    pub fn is_open(&self) -> bool {
        !self.state().windows.is_empty()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets the window run a command.
    pub async fn call(&self, name: &str, args: impl Serialize) -> Result<Value, Failed> {
        let refuse = |code, message: &str| Failed::Refused(ApiError::new(code, message));
        let args = serde_json::to_value(args).map_err(|e| refuse(ErrorCode::Internal, &e.to_string()))?;
        let (window, id, answer) = {
            let mut state = self.state();
            state.next += 1;
            let id = state.next;
            let Some(window) = state.windows.last_mut() else {
                let message = "no LumenView window with a logged-in account is open, the user must open one";
                return Err(refuse(ErrorCode::NotConnected, message));
            };
            let text = json!({"id": id, "name": name, "args": args}).to_string();
            if window.send.try_send(text).is_err() {
                return Err(refuse(ErrorCode::NotConnected, "the LumenView window does not respond"));
            }
            let (reply, answer) = oneshot::channel();
            window.waiting.insert(id, reply);
            (window.id, id, answer)
        };
        match timeout(ANSWER, answer).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => Err(Failed::Unknown("the window was closed or loaded again before it answered".into())),
            Err(_) => {
                if let Some(w) = self.state().windows.iter_mut().find(|w| w.id == window) {
                    w.waiting.remove(&id);
                }
                Err(Failed::Unknown("the window did not answer in time".into()))
            }
        }
    }

    /// Connects a window. The caller must have checked that the request comes
    /// from the interface and not from the AI.
    pub fn accept(&self, upgrade: WebSocketUpgrade) -> Response {
        let ui = self.clone();
        let upgrade = upgrade.max_message_size(MAX_MESSAGE).max_frame_size(MAX_MESSAGE);
        upgrade.on_upgrade(async move |socket| ui.serve(socket).await)
    }

    async fn serve(self, mut socket: WebSocket) {
        let (send, mut commands) = mpsc::channel(QUEUE);
        let id = {
            let mut state = self.state();
            state.next += 1;
            let id = state.next;
            state.windows.push(Window { id, send, waiting: HashMap::new() });
            id
        };
        // Also runs if this task is cancelled.
        let _open = Open { ui: self.clone(), id };
        loop {
            tokio::select! {
                message = socket.recv() => match message {
                    Some(Ok(Message::Text(text))) => {
                        let Ok(said) = serde_json::from_str(&text) else { return };
                        self.hear(id, said);
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    _ => return,
                },
                Some(text) = commands.recv() => {
                    if !matches!(timeout(SEND, socket.send(Message::Text(text.into()))).await, Ok(Ok(()))) {
                        return;
                    }
                }
            }
        }
    }

    fn hear(&self, window: u64, said: Said) {
        let (id, reply) = match said {
            Said::Value { id, value } => (id, Ok(value)),
            Said::Error { id, error } => (id, Err(Failed::Refused(error))),
            Said::Failed { id, message } => (id, Err(Failed::Unknown(message))),
            Said::Focus {} => {
                let mut state = self.state();
                if let Some(at) = state.windows.iter().position(|w| w.id == window) {
                    let window = state.windows.remove(at);
                    state.windows.push(window);
                }
                return;
            }
            Said::Alert(alert) => return self.0.journal.push(None, Kind::Alert, alert),
        };
        let mut state = self.state();
        let waiting = state.windows.iter_mut().find(|w| w.id == window).and_then(|w| w.waiting.remove(&id));
        if let Some(waiting) = waiting {
            let _ = waiting.send(reply);
        }
    }
}

struct Open {
    ui: Ui,
    id: u64,
}

impl Drop for Open {
    fn drop(&mut self) {
        // Whoever still waits for this window learns that it is gone.
        self.ui.state().windows.retain(|w| w.id != self.id);
    }
}
