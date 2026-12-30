//! The access of an AI over MCP, and what only the user may do about it.
//!
//! The AI gets a port and a token of its own. They open nothing of the
//! interface: neither the calls below nor the way into the window.

use std::collections::HashSet;
use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use lumenview_analysis::study::{Studied, Study};
use lumenview_analysis::{Analysis, Analyst, Change, Events, Overlays};
use lumenview_api::{ApiError, Core, ErrorCode, MarginMode, Result, Timeframe};
use lumenview_archive::HISTDATA;
use lumenview_core::{App, Record};
use lumenview_guard::{Guard, LogEntry, Marks, Policy, Status};
use lumenview_mcp::{Analyses, Records, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::broadcast::Receiver;

use crate::figures::Figures;
use crate::rules::RuleBook;
use crate::server::{analyze, sources_of};

/// Always the same, so that an AI program has to be set up only once.
pub const PORT: u16 = 47615;
const LOG: usize = 30;

/// How to open the access.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// 0 picks a free one.
    pub port: u16,
    /// Keeps the token and the log. Without one both are gone in the end.
    pub dir: Option<PathBuf>,
}

pub struct Ai {
    pub(crate) guard: Guard,
    pub(crate) ui: Ui,
    /// Shared with the interface, so that both tell the same.
    pub(crate) analyst: Analyst,
    pub(crate) figures: Figures,
    pub(crate) rules: RuleBook,
    app: App,
    addr: SocketAddr,
    token: String,
    /// The accounts with a permission since the last [`Ai::revoke`].
    allowed: Mutex<HashSet<String>>,
    /// Removed with this.
    temporary: Option<PathBuf>,
}

impl Ai {
    /// Serves MCP from now on.
    pub async fn start(app: &App, options: Options) -> io::Result<Self> {
        let temporary = options.dir.is_none().then(|| std::env::temp_dir().join(format!("lumenview-{}", name())));
        let dir = options.dir.or_else(|| temporary.clone()).expect("one of the two");
        create(&dir)?;
        // The port first: a second program must not touch the log.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, options.port)).await?;
        let addr = listener.local_addr()?;
        let marks = Arc::new(Accounts { path: dir.join("ai-accounts.json"), one: Mutex::default() });
        let guard = Guard::open(Arc::new(app.clone()), &dir.join("ai.jsonl"), marks)?;
        let token = lumenview_mcp::token(&dir.join("mcp-token"))?;
        let ui = Ui::default();
        let analyst = Analyst::new(Arc::new(app.clone()));
        let figures = Figures::open(app, sources_of(app));
        // Nothing can fail any more, so there is only one book.
        let rules = RuleBook::start(app);
        let analyses = Arc::new(Shown { app: app.clone(), analyst: analyst.clone(), rules: rules.clone() });
        let server = lumenview_mcp::Server::new(guard.clone(), ui.clone())
            .with_analyses(analyses)
            .with_records(Arc::new(Recorded(app.clone())))
            .with_figures(Arc::new(figures.clone()))
            .with_rules(Arc::new(rules.clone()));
        let router = lumenview_mcp::router(server, &token);
        tokio::spawn(async move { axum::serve(listener, router).await });
        println!(
            "Access for an AI (MCP): http://{addr}{}, key in {}",
            lumenview_mcp::PATH,
            dir.join("mcp-token").display()
        );
        Ok(Self {
            guard,
            ui,
            analyst,
            figures,
            rules,
            app: app.clone(),
            addr,
            token,
            allowed: Mutex::default(),
            temporary,
        })
    }

    /// Ends every permission. Before a logout, and before a login, because a
    /// session also ends without a logout if the broker refuses it.
    pub(crate) fn revoke(&self) {
        for a in self.allowed.lock().unwrap_or_else(|e| e.into_inner()).drain() {
            // It holds even if it could not be noted.
            let _ = self.guard.revoke(&a);
        }
    }

    /// To be called when a login has succeeded. The automatic one from `.env`
    /// needs it not: it is the first of this start, and [`Guard::open`] has
    /// already done the same while reading the log.
    pub(crate) async fn logged_in(&self) {
        for account in self.app.accounts().await.unwrap_or_default() {
            self.guard.logged_in(&account.account_id);
        }
    }

    pub(crate) async fn view(&self) -> View {
        let account = self.app.accounts().await.unwrap_or_default().into_iter().next();
        View {
            url: format!("http://{}{}", self.addr, lumenview_mcp::PATH),
            token: self.token.clone(),
            status: account.as_ref().map(|a| self.guard.status(&a.account_id)),
            currency: account.as_ref().map(|a| a.currency.clone()),
            margin_mode: account.as_ref().and_then(|a| a.margin_mode),
            is_demo: account.as_ref().and_then(|a| a.is_demo),
            log: self.guard.log(LOG),
            account_id: account.map(|a| a.account_id),
        }
    }

    /// The account must be the one the user sees, and logged in.
    pub(crate) async fn allow(&self, a: &str, policy: Policy) -> Result<()> {
        if !self.app.accounts().await?.iter().any(|x| x.account_id == a) {
            return Err(ApiError::new(ErrorCode::NotFound, "this account is not logged in"));
        }
        let mut allowed = self.allowed.lock().unwrap_or_else(|e| e.into_inner());
        allowed.insert(a.into());
        self.guard.set_policy(a, policy)
    }
}

/// The analyses of the interface, with the risk rules of the user.
struct Shown {
    app: App,
    analyst: Analyst,
    rules: RuleBook,
}

#[async_trait]
impl Analyses for Shown {
    async fn analysis(&self, a: &str, symbol: &str, tf: Timeframe) -> Result<Analysis> {
        analyze(&self.app, &self.analyst, &self.rules, a, symbol, tf).await
    }
    async fn overlays(&self, a: &str, symbol: &str, tf: Timeframe) -> Result<Overlays> {
        self.analyst.overlays(a, symbol, tf, &self.rules.risk(a).reading).await
    }
    async fn events(&self, a: &str, symbol: &str, days: u32) -> Result<Events> {
        self.analyst.events(a, symbol, days, &self.rules.risk(a).reading).await
    }
    async fn study(&self, a: &str, study: Study) -> Result<Studied> {
        self.analyst.study(a, study, &self.rules.risk(a)).await
    }
    fn changes(&self) -> Receiver<Change> {
        self.analyst.changes()
    }
}

/// The archive without what deletes.
struct Recorded(App);

#[async_trait]
impl Records for Recorded {
    async fn state(&self) -> Result<Value> {
        let mut all = self.0.records().await?;
        // The other accounts of the user are none of its business.
        let (own, others): (Vec<_>, Vec<_>) = all.symbols.into_iter().partition(|r| r.own);
        all.symbols = own;
        let mut state = json!(all);
        for symbol in state["symbols"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
            symbol.retain(|name, _| name != "source" && name != "own");
        }
        // Files that the user imported belong to no account.
        let files = others.iter().filter(|r| r.source == HISTDATA);
        let of = |r: &Record| json!({"symbol": r.symbol, "ticks": r.ticks, "tickDays": r.tick_days, "bytes": r.bytes});
        state["imports"] = files.map(of).collect();
        Ok(state)
    }
    async fn imported(&self, symbol: &str, from: i64, to: i64) -> Result<Value> {
        Ok(json!(self.0.imported(symbol, from, to).await?))
    }
    async fn imported_ticks(&self, symbol: &str, from: i64, to: i64, count: usize) -> Result<Value> {
        Ok(json!(self.0.imported_ticks(symbol, from, to, count).await?))
    }
    async fn days(&self, symbol: &str, from: i64, to: i64) -> Result<Value> {
        Ok(json!(self.0.record_days(symbol, from, to).await?))
    }
    async fn candle_gaps(&self, symbol: &str, tf: Timeframe, from: i64, to: i64) -> Result<Value> {
        Ok(json!(self.0.candle_gaps(symbol, tf, from, to).await?))
    }
    async fn record(&self, symbol: &str, on: bool) -> Result<()> {
        self.0.record_symbol(symbol, Some(on)).await
    }
}

impl Drop for Ai {
    fn drop(&mut self) {
        if let Some(dir) = &self.temporary {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// What the interface shows about the access.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    url: String,
    token: String,
    account_id: Option<String>,
    currency: Option<String>,
    /// `None` if the broker does not tell.
    is_demo: Option<bool>,
    /// An AI only trades on hedging accounts.
    margin_mode: Option<MarginMode>,
    status: Option<Status>,
    /// Newest first.
    log: Vec<LogEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Allow {
    pub account_id: String,
    pub policy: Policy,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Account {
    pub account_id: String,
}

fn name() -> String {
    rand::random::<[u8; 16]>().iter().map(|b| format!("{b:02x}")).collect()
}

/// Only the user can look into it.
fn create(dir: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// The accounts an AI was ever allowed to trade on, apart from its log.
struct Accounts {
    path: PathBuf,
    /// One change at a time.
    one: Mutex<()>,
}

impl Accounts {
    fn read(&self) -> io::Result<Vec<String>> {
        match std::fs::read(&self.path) {
            // A damaged file is an error: the AI then stays locked.
            Ok(raw) => Ok(serde_json::from_slice(&raw)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }
}

impl Marks for Accounts {
    fn is_marked(&self, a: &str) -> io::Result<bool> {
        Ok(self.read()?.iter().any(|x| x == a))
    }

    fn mark(&self, a: &str) -> io::Result<()> {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = self.read()?;
        if all.iter().any(|x| x == a) {
            return Ok(());
        }
        all.push(a.into());
        let new = self.path.with_extension("tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&new)?;
        file.write_all(&serde_json::to_vec(&all)?)?;
        file.sync_all()?;
        std::fs::rename(new, &self.path)?;
        // The name itself must survive a power cut, too.
        #[cfg(unix)]
        std::fs::File::open(self.path.parent().expect("in a folder"))?.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marked_accounts_are_kept_and_a_damaged_file_is_no_empty_one() {
        let dir = std::env::temp_dir().join(format!("lumenview-test-{}", name()));
        create(&dir).unwrap();
        let open = || Accounts { path: dir.join("a.json"), one: Mutex::default() };
        assert!(!open().is_marked("a").unwrap());
        open().mark("a").unwrap();
        open().mark("b").unwrap();
        open().mark("a").unwrap();
        assert_eq!(open().read().unwrap(), ["a", "b"]);
        std::fs::write(dir.join("a.json"), "[").unwrap();
        assert!(open().is_marked("a").is_err());
        assert!(open().mark("c").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
