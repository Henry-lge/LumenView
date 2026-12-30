//! Fetches candles that were missed while the program was closed or had no connection.
//!
//! The broker still has old candles, but no old ticks. Only symbols that are recorded take part.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lumenview_api::Timeframe;
use lumenview_core::{App, Phase};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

const FILE: &str = "refill.json";
const DAY: i64 = 86_400_000;
/// How far back it looks. Older ones come with the charts that show them.
const BACK: i64 = 30 * DAY;
/// Also without a break, because not every candle is asked for while it is new.
const AGAIN: i64 = 6 * 3_600_000;
/// After a failure, for example because the clock of the broker is not known yet.
const RETRY: i64 = 30_000;
const LOOK: Duration = Duration::from_secs(2);
/// Requests in a row for one series.
const ROUNDS: usize = 10;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Saved {
    on: bool,
    /// When everything was there the last time.
    last: Option<i64>,
}

impl Default for Saved {
    fn default() -> Self {
        Self { on: true, last: None }
    }
}

/// What the interface may know.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checks {
    pub on: bool,
    pub last: Option<i64>,
    pub running: bool,
    /// The last attempt was not completed.
    pub failed: bool,
}

struct State {
    saved: Saved,
    running: bool,
    failed: bool,
}

struct Inner {
    app: App,
    /// `None`: memory only, and nothing happens by itself.
    path: Option<PathBuf>,
    state: Mutex<State>,
    now: Notify,
}

/// Ends when the last clone is gone.
#[derive(Clone)]
pub struct Refiller(Arc<Inner>);

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Refiller {
    /// Within a runtime.
    pub fn start(app: &App) -> Self {
        let path = app.config_dir().map(|d| d.join(FILE));
        let saved = path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|raw| serde_json::from_slice(&raw).ok());
        let state = State { saved: saved.unwrap_or_default(), running: false, failed: false };
        let by_itself = path.is_some();
        let inner = Arc::new(Inner { app: app.clone(), path, state: Mutex::new(state), now: Notify::new() });
        tokio::spawn(watch(Arc::downgrade(&inner), by_itself));
        Self(inner)
    }

    pub fn view(&self) -> Checks {
        let s = self.0.state();
        Checks { on: s.saved.on, last: s.saved.last, running: s.running, failed: s.failed }
    }

    /// Whether it could be stored. It counts until the program ends either way.
    pub fn turn(&self, on: bool) -> bool {
        let mut s = self.0.state();
        s.saved.on = on;
        self.0.store(s.saved)
    }

    /// Now, also if it is turned off.
    pub fn check(&self) {
        self.0.state().running = true;
        self.0.now.notify_one();
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn store(&self, saved: Saved) -> bool {
        let Some(path) = &self.path else { return true };
        let new = path.with_extension("json.tmp");
        let write = || std::fs::write(&new, serde_json::to_vec(&saved)?).and_then(|()| std::fs::rename(&new, path));
        write().is_ok()
    }

    /// Whether nothing is missing any more.
    async fn fetch(&self) -> bool {
        let Ok(all) = self.app.records().await else { return false };
        let mut complete = true;
        for r in all.symbols.into_iter().filter(|r| r.own && r.recording) {
            let mut frames = r.timeframes;
            // The smallest one stands in for ticks that were missed.
            if !frames.contains(&Timeframe::M1) {
                frames.push(Timeframe::M1);
            }
            for tf in frames {
                complete &= self.series(&r.symbol, tf).await;
            }
        }
        complete
    }

    async fn series(&self, symbol: &str, tf: Timeframe) -> bool {
        for _ in 0..ROUNDS {
            match self.app.refill(symbol, tf, now() - BACK).await {
                Ok(r) if r.left == 0 => return true,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
        false
    }
}

async fn watch(inner: Weak<Inner>, by_itself: bool) {
    // The connection that was looked after, and when that was tried.
    let (mut done, mut tried) = (None, 0);
    loop {
        let asked = {
            let Some(it) = inner.upgrade() else { return };
            tokio::select! {
                () = it.now.notified() => true,
                () = tokio::time::sleep(LOOK) => false,
            }
        };
        let Some(it) = inner.upgrade() else { return };
        let state = it.app.state();
        let online = state.phase == Phase::Online;
        let failed = {
            let s = it.state();
            if !asked && !(by_itself && s.saved.on && online) {
                continue;
            }
            s.failed
        };
        let since = now() - tried;
        let due = done != Some(state.since) || since >= AGAIN;
        if !asked && !(due && !(failed && (0..RETRY).contains(&since))) {
            continue;
        }
        it.state().running = true;
        let complete = online && it.fetch().await;
        tried = now();
        if complete {
            done = Some(state.since);
        }
        let mut s = it.state();
        (s.running, s.failed) = (false, !complete);
        if complete {
            s.saved.last = Some(tried);
            it.store(s.saved);
        }
    }
}
