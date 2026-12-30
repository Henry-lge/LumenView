//! Figures from outside the broker, and the symbols of the broker that stand for US10Y, VIX and DXY.
//!
//! The names of such symbols differ from broker to broker, so the user chooses them. Nothing is guessed.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use lumenview_api::Core;
use lumenview_core::App;
use lumenview_sources::{Addresses, Id, Sources, markets_of};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const FILE: &str = "gauges.json";

/// Symbols of one broker, `None` if the user chose none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gauges {
    pub us10y: Option<String>,
    pub vix: Option<String>,
    pub dxy: Option<String>,
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Figures {
    app: App,
    sources: Sources,
    path: Option<PathBuf>,
    /// By server.
    gauges: Arc<Mutex<BTreeMap<String, Gauges>>>,
}

impl Figures {
    pub fn open(app: &App, addresses: Addresses) -> Self {
        let dir = app.config_dir();
        let path = dir.as_ref().map(|d| d.join(FILE));
        let gauges =
            path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|raw| serde_json::from_slice(&raw).ok());
        let gauges = Arc::new(Mutex::new(gauges.unwrap_or_default()));
        Self { app: app.clone(), sources: Sources::open(dir, addresses), path, gauges }
    }

    /// Whether it could be stored.
    pub fn turn(&self, id: Id, on: bool) -> bool {
        self.sources.turn(id, on)
    }

    pub fn chosen(&self) -> Gauges {
        let all = self.gauges.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(&self.app.state().server).cloned().unwrap_or_default()
    }

    /// Whether it could be stored. Then only it counts.
    pub fn choose(&self, gauges: Gauges) -> bool {
        let mut all = self.gauges.lock().unwrap_or_else(PoisonError::into_inner);
        let mut new = all.clone();
        new.insert(self.app.state().server, gauges);
        if let Some(path) = &self.path {
            let part = path.with_extension("json.tmp");
            let write = || std::fs::write(&part, serde_json::to_vec(&new)?).and_then(|()| std::fs::rename(&part, path));
            if write().is_err() {
                return false;
            }
        }
        *all = new;
        true
    }

    async fn gauge(&self, account: Option<&str>, symbol: Option<String>) -> Value {
        let Some(symbol) = symbol else { return Value::Null };
        let quote = match account {
            Some(a) => self.app.quote(a, &symbol).await.map_err(|e| e.code),
            None => Err(lumenview_api::ErrorCode::NotConnected),
        };
        match quote {
            Ok(q) => json!({"symbol": symbol, "quote": q, "problem": null}),
            Err(code) => json!({"symbol": symbol, "quote": null, "problem": code}),
        }
    }
}

#[async_trait]
impl lumenview_mcp::Figures for Figures {
    async fn sources(&self) -> Value {
        json!(self.sources.status())
    }

    async fn cot(&self, symbol: &str, from: i64, to: i64) -> Value {
        let mut markets = Vec::new();
        for m in markets_of(symbol) {
            let reports = self.sources.cot(m.id, from, to).await.values;
            markets.push(json!({"id": m.id, "name": m.name, "reports": reports}));
        }
        let source = self.sources.status().into_iter().find(|s| s.id == Id::Cot);
        json!({"source": source, "markets": markets})
    }

    async fn yields(&self, from: i64, to: i64) -> Value {
        json!(self.sources.yields(from, to).await)
    }

    async fn pulse(&self, symbol: &str) -> Value {
        json!(self.app.pulse(symbol))
    }

    async fn gauges(&self) -> Value {
        let account = self.app.accounts().await.unwrap_or_default().into_iter().next().map(|a| a.account_id);
        let (a, g) = (account.as_deref(), self.chosen());
        json!({
            "us10y": self.gauge(a, g.us10y).await,
            "vix": self.gauge(a, g.vix).await,
            "dxy": self.gauge(a, g.dxy).await,
        })
    }
}
