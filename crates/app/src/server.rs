use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use lumenview_analysis::study::Study;
use lumenview_analysis::{Analyst, Contract, Scanner};
use lumenview_api::{Actor, ApiError, Core, ErrorCode, MAX_DEPTHS, Modify, OrderRequest, Watch};
use lumenview_archive::{Limits, Zone};
use lumenview_core::{App, CertificateNotice, Error, Settings, Stream, Timeframe};
use lumenview_manager::{Manager, Problem as NoPlans, Rules, View};
use lumenview_mcp::Figures as _;
use lumenview_plugins::{Plugins, Right, Work};
use lumenview_sources::{Addresses, Id as SourceId};
use rust_embed::RustEmbed;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::sync::watch::{self, channel};
use tokio::time::{sleep, timeout};
use zeroize::{Zeroize, Zeroizing};

use crate::ai::{self, Ai};
use crate::calendar::{Calendar, Source};
use crate::feeds::{self, Entered, Feeds};
use crate::figures::{Figures, Gauges};
use crate::import::{Imports, Refused as NotImported};
use crate::journal::{Journal, Tags};
use crate::market::Market;
use crate::notify::{Alarm, Notifier, Problem};
use crate::refill::Refiller;
use crate::rules::{self, RuleBook};
use crate::voice::{Language, Manner, Speaker, Voice};

/// Nobody listens there.
const NOWHERE: &str = "http://127.0.0.1:9/";
const NOBODY: u16 = 9;

/// Simulations start all day long and must not bother the real sources.
pub(crate) fn sources_of(app: &App) -> Addresses {
    if app.is_simulation() { Addresses { cot: NOWHERE.into(), treasury: NOWHERE.into() } } else { Addresses::default() }
}

/// A piece of a file with ticks: 3 MB of text, and every end of a line takes more in JSON.
const MAX_PIECE: usize = 4 << 20;
const MAX_BODY: usize = 64 << 10;
/// Bytes. All that the program gives are shorter.
const MAX_ACCOUNT_ID: usize = 100;
/// For the settings of the Pine editor, plus the JSON around them.
const MAX_PINE: usize = (1 << 20) + 64;
const MAX_PICTURE: usize = (3 << 20) + 256;
/// A file with room for what JSON adds, and candles as numbers.
const MAX_PLUGIN: usize = 1 << 20;
const MAX_WORK: usize = 4 << 20;
/// For the trades of a replay.
const MAX_STUDY: usize = 1 << 20;
/// For the chart layouts.
const MAX_LAYOUTS: usize = (4 << 20) + 64;
/// Symbols that alarms can follow.
const MAX_WATCHED: usize = 50;
/// Recorded ticks in one answer.
const MAX_TICKS: usize = 50_000;
const MAX_MESSAGE: usize = 4 << 10;
const BATCH_INTERVAL: Duration = Duration::from_millis(100);
const SEND_LIMIT: Duration = Duration::from_secs(10);

/// Built by `npm run build`. Debug builds read the folder at runtime.
#[derive(RustEmbed)]
#[folder = "../../web/dist"]
#[allow_missing = true]
struct Page;

/// What the interface may know about `.env`. Never login or password.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvHint {
    pub server: Option<String>,
    pub open_permissions: bool,
    /// The file could not be read. The terminal says why.
    pub problem: bool,
}

/// The local interface. Web pages from elsewhere cannot use it: every request
/// must name this exact host, API requests must come from its own origin, and
/// they need a cookie that only the start link gives.
pub struct Server(Arc<Inner>);

struct Inner {
    app: App,
    /// `None`: no access for an AI, or it could not be opened.
    ai: Option<Ai>,
    analyst: Analyst,
    /// `None`: its file cannot be read. The terminal says why, and `plans` that.
    manager: Option<Manager>,
    plans: watch::Receiver<View>,
    rules: RuleBook,
    scanner: Scanner,
    /// Keeps the quotes coming that the alarms of the user need.
    alarms: Mutex<Option<Watch>>,
    journal: Journal,
    plugins: Plugins,
    market: Market,
    /// Brings alarms to the phone.
    notifier: Notifier,
    voice: Voice,
    calendar: Calendar,
    feeds: Feeds,
    figures: Figures,
    imports: Imports,
    refiller: Refiller,
    env: EnvHint,
    /// `127.0.0.1:port`
    host: String,
    origin: String,
    policy: HeaderValue,
    cookie: String,
    token: String,
    /// The one-time code of the start link.
    code: Mutex<Option<String>>,
}

type Shared = State<Arc<Inner>>;

fn secret() -> String {
    rand::random::<[u8; 32]>().iter().map(|b| format!("{b:02x}")).collect()
}

fn equal(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

impl Server {
    pub fn new(app: App, addr: SocketAddr, env: EnvHint, ai: Option<Ai>) -> Self {
        let policy = format!(
            "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
             img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self' ws://{addr}; \
             worker-src 'self' blob:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        );
        let manager = Manager::start(&app, app.config_dir().as_deref())
            .inspect_err(|e| println!("No trailing stop, the plans cannot be read: {e}"))
            .ok();
        let none = || channel(View { problem: Some(NoPlans::Unreadable), ..View::default() }).1;
        let plans = manager.as_ref().map_or_else(none, Manager::view);
        let rules = ai.as_ref().map_or_else(|| RuleBook::start(&app), |ai| ai.rules.clone());
        // Simulations start all day long and must not bother the real source.
        let calendar = Calendar::open(app.config_dir(), app.is_simulation().then(|| NOWHERE.into()));
        rules.set_calendar(calendar.clone());
        Self(Arc::new(Inner {
            manager,
            plans,
            // The one of the AI if there is one, so that both tell the same.
            analyst: ai.as_ref().map_or_else(|| Analyst::new(Arc::new(app.clone())), |ai| ai.analyst.clone()),
            journal: Journal::new(app.config_dir()),
            plugins: Plugins::new(app.config_dir()),
            market: Market::new(app.is_simulation().then(|| NOWHERE.into())),
            scanner: Scanner::new(Arc::new(app.clone())),
            notifier: Notifier::open(app.config_dir(), None),
            calendar,
            rules,
            voice: Voice::new("spd-say"),
            // The key store belongs to the user and not to a test, see `with_key_store`.
            feeds: Feeds::in_memory(app.is_simulation().then_some(NOBODY)),
            // One for both: two would ask twice and overwrite each other's file.
            figures: ai.as_ref().map_or_else(|| Figures::open(&app, sources_of(&app)), |ai| ai.figures.clone()),
            imports: Imports::default(),
            refiller: Refiller::start(&app),
            app,
            ai,
            alarms: Mutex::default(),
            env,
            host: addr.to_string(),
            origin: format!("http://{addr}"),
            policy: policy.try_into().expect("only plain characters"),
            cookie: format!("lumenview_{}", addr.port()),
            token: secret(),
            code: Mutex::new(Some(secret())),
        }))
    }

    /// For tests: sends alarms to this address instead of to Telegram.
    pub fn telegram_at(mut self, address: String) -> Self {
        let inner = Arc::get_mut(&mut self.0).expect("before the router");
        inner.notifier = Notifier::open(inner.app.config_dir(), Some(address));
        self
    }

    /// For tests: reads the economic calendar from this address.
    pub fn calendar_at(mut self, address: String) -> Self {
        let inner = Arc::get_mut(&mut self.0).expect("before the router");
        inner.calendar = Calendar::open(inner.app.config_dir(), Some(address));
        inner.rules.set_calendar(inner.calendar.clone());
        self
    }

    /// For tests: reads the marketplace from this address.
    pub fn market_at(mut self, address: String) -> Self {
        Arc::get_mut(&mut self.0).expect("before the router").market = Market::new(Some(address));
        self
    }

    /// Remembers the accesses to data sources in the key store of the system.
    /// A simulation never does.
    pub fn with_key_store(mut self) -> Self {
        let inner = Arc::get_mut(&mut self.0).expect("before the router");
        if !inner.app.is_simulation() {
            inner.feeds = Feeds::of_the_user();
        }
        self
    }

    /// For tests: asks this port of this computer instead of Capital.com.
    pub fn capital_at(mut self, port: u16) -> Self {
        let inner = Arc::get_mut(&mut self.0).expect("before the router");
        inner.feeds = Feeds::in_memory(Some(port));
        self
    }

    pub fn has_page() -> bool {
        Page::get("index.html").is_some()
    }

    /// Opens the interface once. The code is in the fragment, which browsers
    /// do not send to servers.
    pub fn start_url(&self) -> String {
        format!("{}/#start={}", self.0.origin, self.0.code.lock().unwrap().as_deref().unwrap_or_default())
    }

    pub fn router(&self) -> Router {
        let shared = self.0.clone();
        Router::new()
            .route("/api/session", post(session))
            .route("/api/events", get(events))
            .route("/api/remote", get(remote))
            .route("/api/{*name}", post(call))
            .fallback(page)
            .layer(from_fn_with_state(shared.clone(), guard))
            .with_state(shared)
    }
}

/// The checks that hold for every request.
async fn guard(State(s): Shared, request: Request, next: Next) -> Response {
    let mut response = match refuse(&s, request.headers(), request.uri().path()) {
        Some(refusal) => refusal,
        None => next.run(request).await,
    };
    let headers = response.headers_mut();
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::HeaderName::from_static("cross-origin-resource-policy"), "same-origin"),
        (header::HeaderName::from_static("cross-origin-opener-policy"), "same-origin"),
        (header::CACHE_CONTROL, "no-store"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.insert(header::CONTENT_SECURITY_POLICY, s.policy.clone());
    response
}

fn refuse(s: &Inner, headers: &HeaderMap, path: &str) -> Option<Response> {
    let is = |name, value: &str| {
        let mut all = headers.get_all(name).iter();
        all.next().is_some_and(|v| v.as_bytes() == value.as_bytes()) && all.next().is_none()
    };
    // The exact host defeats DNS rebinding.
    if !is(header::HOST, &s.host) {
        return Some((StatusCode::FORBIDDEN, "wrong host").into_response());
    }
    if !path.starts_with("/api/") {
        return None;
    }
    if !is(header::ORIGIN, &s.origin) {
        return Some((StatusCode::FORBIDDEN, "wrong origin").into_response());
    }
    let cookies = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok());
    let mut cookies = cookies.flat_map(|v| v.split(';')).filter_map(|c| c.trim().split_once('='));
    if path != "/api/session" && !cookies.any(|(name, value)| name == s.cookie && equal(value, &s.token)) {
        return Some(no_session());
    }
    None
}

fn no_session() -> Response {
    json(StatusCode::UNAUTHORIZED, &ErrorBody { code: "session", certificate: None })
}

async fn page(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    match Page::get(if path.is_empty() { "index.html" } else { path }) {
        Some(file) => {
            ([(header::CONTENT_TYPE, file.metadata.mimetype().to_owned())], file.data.into_owned()).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    code: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    certificate: Option<&'a CertificateNotice>,
}

fn json(status: StatusCode, value: &impl Serialize) -> Response {
    match serde_json::to_vec(value) {
        Ok(body) => (status, [(header::CONTENT_TYPE, "application/json")], body).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Reads a JSON body. It can contain the password, so it is wiped.
async fn read<T: DeserializeOwned>(headers: &HeaderMap, body: Body, limit: usize) -> Result<T, Response> {
    // Forms of other pages cannot send this type.
    if headers.get(header::CONTENT_TYPE).is_none_or(|t| t != "application/json") {
        return Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, "JSON expected").into_response());
    }
    let body = to_bytes(body, limit).await.map_err(|_| StatusCode::PAYLOAD_TOO_LARGE.into_response())?;
    let value = serde_json::from_slice(&body);
    if let Ok(mut body) = body.try_into_mut() {
        body.zeroize();
    }
    value.map_err(|_| (StatusCode::BAD_REQUEST, "invalid JSON").into_response())
}

/// Trades the one-time code for the session cookie.
async fn session(State(s): Shared, headers: HeaderMap, body: Body) -> Response {
    #[derive(Deserialize)]
    struct In {
        code: String,
    }
    let given: In = match read(&headers, body, MAX_BODY).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let mut code = s.code.lock().unwrap();
    if !code.as_deref().is_some_and(|c| equal(c, &given.code)) {
        return no_session();
    }
    *code = None;
    let cookie = format!("{}={}; Path=/; HttpOnly; SameSite=Strict", s.cookie, s.token);
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

#[derive(Deserialize)]
struct Nothing {}

#[derive(Deserialize)]
struct Search {
    query: String,
}

#[derive(Deserialize)]
struct Login {
    server: String,
    login: u64,
    password: String,
    /// For the list of accounts.
    #[serde(default)]
    remember: bool,
}

/// One from the list of accounts.
#[derive(Deserialize)]
struct LoginKnown {
    id: String,
    password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Known {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Logout {
    /// Without waiting for orders that are on their way.
    #[serde(default)]
    at_once: bool,
}

#[derive(Deserialize)]
struct Trust {
    server: String,
    sha256: String,
}

#[derive(Deserialize)]
struct Watchlist {
    symbols: Vec<String>,
}

/// Without an access it tests the one there is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TestAccess {
    access: Option<Entered>,
    symbols: Vec<String>,
}

#[derive(Deserialize)]
struct Choice {
    /// `None` for no calendar.
    source: Option<Source>,
}

#[derive(Deserialize)]
struct Switch {
    on: bool,
}

#[derive(Deserialize)]
struct Screen {
    symbols: Vec<String>,
    timeframe: lumenview_api::Timeframe,
}

/// What the page has already: the first `from` findings of scan `id`.
#[derive(Deserialize)]
struct ReadScreen {
    id: u64,
    from: usize,
}

#[derive(Deserialize)]
struct Watchlists {
    symbols: Vec<String>,
    #[serde(default)]
    lists: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct History {
    symbol: String,
    timeframe: String,
    #[serde(default)]
    before: i64,
    #[serde(default)]
    count: i64,
}

#[derive(Deserialize)]
struct Analysis {
    symbol: String,
    timeframe: lumenview_api::Timeframe,
    /// What the caller already has.
    #[serde(default)]
    revision: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OneOffer {
    id: String,
    version: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OnePlugin {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddPlugin {
    source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowPlugin {
    id: String,
    /// Of the text that the user saw.
    hash: String,
    rights: Vec<Right>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunPlugin {
    id: String,
    work: Work,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventsOf {
    symbol: String,
    days: u32,
}

#[derive(Deserialize)]
struct Stored {
    value: Option<serde_json::Value>,
}

/// Orders name their account, so that one meant for the account before can
/// never reach another.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Place {
    account_id: String,
    order: OrderRequest,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    account_id: String,
    ticket: String,
    change: Modify,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ticket {
    account_id: String,
    ticket: String,
    /// Only to close a part of a position.
    volume: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Dismiss {
    account_id: String,
    client_order_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetPlan {
    account_id: String,
    ticket: String,
    rules: Rules,
}

/// Of a position or an order.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OnePlan {
    account_id: String,
    ticket: String,
}

/// Times in Unix milliseconds on the server's clock.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Period {
    account_id: String,
    from: i64,
    to: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OneAccount {
    account_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetRules {
    account_id: String,
    profile: Box<lumenview_prop::Profile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Restart {
    account_id: String,
    start_balance: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Correct {
    account_id: String,
    base: Option<f64>,
    peak: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetNote {
    account_id: String,
    position: String,
    note: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetTags {
    account_id: String,
    position: String,
    #[serde(flatten)]
    lists: Tags,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OneTrade {
    account_id: String,
    position: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetPicture {
    account_id: String,
    position: String,
    picture: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Confirmation {
    account_id: String,
    without: bool,
}

#[derive(Deserialize)]
struct Token {
    token: String,
}

#[derive(Deserialize)]
struct Address {
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Say {
    text: String,
    language: Language,
    speaker: Speaker,
    rate: u8,
    volume: u8,
    #[serde(default)]
    again: bool,
}

/// Something that gets alarms.
#[derive(Deserialize)]
struct Receiver {
    id: String,
}

#[derive(Deserialize)]
struct Turn {
    id: String,
    on: bool,
}

#[derive(Deserialize)]
struct Tried {
    id: String,
    alarm: Alarm,
}

/// Times on the server's clock, in Unix milliseconds.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recorded {
    symbol: String,
    from: i64,
    to: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordedCandles {
    symbol: String,
    timeframe: lumenview_api::Timeframe,
    from: i64,
    to: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refill {
    symbol: String,
    timeframe: lumenview_api::Timeframe,
    from: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    symbol: String,
    /// `null`: no longer the user's choice.
    on: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteRecord {
    source: String,
    symbol: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TurnSource {
    id: SourceId,
    on: bool,
}

/// What was published from `from` to before `to`, in Unix milliseconds in UTC.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Published {
    from: i64,
    to: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishedOf {
    symbol: String,
    from: i64,
    to: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BeginImport {
    zone: Zone,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Piece {
    id: u32,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportId {
    id: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportAs {
    id: u32,
    symbol: String,
}

#[derive(Deserialize)]
struct Symbol {
    symbol: String,
}

/// `from` in UTC, in Unix milliseconds.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DepthSince {
    symbol: String,
    from: i64,
}

#[derive(Serialize)]
struct AllSettings {
    #[serde(flatten)]
    settings: Settings,
    #[serde(skip_serializing_if = "Option::is_none")]
    layouts: Option<serde_json::Value>,
}

#[derive(Serialize)]
struct StateBody<'a> {
    state: lumenview_core::State,
    settings: AllSettings,
    env: &'a EnvHint,
}

/// All JSON calls. Errors reach the browser as codes only, so that no message
/// can carry something the user typed.
async fn call(State(s): Shared, Path(name): Path<String>, headers: HeaderMap, body: Body) -> Response {
    macro_rules! input {
        ($limit:expr) => {
            match read(&headers, body, $limit).await {
                Ok(v) => v,
                Err(r) => return r,
            }
        };
        () => {
            input!(MAX_BODY)
        };
    }
    let app = &s.app;
    match name.as_str() {
        "state" => {
            let Nothing {} = input!();
            let settings = AllSettings { settings: app.settings(), layouts: app.layouts() };
            json(StatusCode::OK, &StateBody { state: app.state(), settings, env: &s.env })
        }
        "search" => {
            let i: Search = input!();
            answer(app.search(&i.query).await)
        }
        "login" => {
            let i: Login = input!();
            if let Some(ai) = &s.ai {
                ai.revoke();
            }
            let result = app.login(&i.server, i.login, Zeroizing::new(i.password)).await;
            if result.is_ok()
                && i.remember
                && let Err(e) = app.remember_account(&i.server, i.login)
            {
                println!("The account could not be remembered: {}", e.code());
            }
            logged_in(&s, result).await
        }
        "login/known" => {
            let i: LoginKnown = input!();
            if let Some(ai) = &s.ai {
                ai.revoke();
            }
            logged_in(&s, app.login_known(&i.id, Zeroizing::new(i.password)).await).await
        }
        "accounts" => {
            let Nothing {} = input!();
            json(StatusCode::OK, &app.known_accounts())
        }
        "accounts/forget" => {
            let i: Known = input!();
            answer(app.forget_account(&i.id))
        }
        "login/env" => {
            let Nothing {} = input!();
            if let Some(ai) = &s.ai {
                ai.revoke();
            }
            logged_in(&s, app.resume_env_login().await).await
        }
        "trust" => {
            let i: Trust = input!();
            answer(app.trust(&i.server, &i.sha256))
        }
        "logout" => {
            let i: Logout = input!();
            if let Some(ai) = &s.ai {
                ai.revoke();
            }
            if i.at_once {
                app.logout();
                return answer(Ok(()));
            }
            answer(app.leave().await)
        }
        "reconnect" => {
            let Nothing {} = input!();
            answer(app.reconnect())
        }
        "symbols" => {
            let Nothing {} = input!();
            answer(app.symbols())
        }
        "watchlist" => {
            let Nothing {} = input!();
            answer(app.watchlist())
        }
        "watchlist/set" => {
            let i: Watchlists = input!();
            answer(app.set_watchlists(i.symbols, i.lists))
        }
        "watchlist/lists" => {
            let Nothing {} = input!();
            answer(app.watchlists())
        }
        "watch" => {
            let i: Watchlist = input!();
            if i.symbols.len() > MAX_WATCHED {
                return answer::<()>(Err(Error::Input));
            }
            let watch = match account(app).await {
                Ok(a) => app.watch(&a, &i.symbols).await,
                Err(e) => Err(e),
            };
            traded(watch.map(|w| {
                // The old one ends after the new one began, so no quote is missed.
                let old = s.alarms.lock().unwrap().replace(w);
                drop(old);
            }))
        }
        "depth/read" => {
            let i: Symbol = input!();
            traded(match account(app).await {
                Ok(a) => app.depth(&a, &i.symbol).await,
                Err(e) => Err(e),
            })
        }
        "depth/history" => {
            let i: DepthSince = input!();
            traded(match account(app).await {
                Ok(a) => app.depth_history(&a, &i.symbol, i.from).await,
                Err(e) => Err(e),
            })
        }
        "history" => {
            let i: History = input!();
            answer(match i.timeframe.parse::<Timeframe>() {
                Ok(tf) => app.history(&i.symbol, tf, i.before, i.count).await,
                Err(_) => Err(Error::Input),
            })
        }
        "account/deals" => {
            let i: Period = input!();
            traded(app.deals(&i.account_id, i.from, i.to).await)
        }
        "journal" => {
            let i: OneAccount = input!();
            kept("Tagebuch", s.journal.entries(&i.account_id))
        }
        "journal/note" => {
            let i: SetNote = input!();
            kept("Notiz", s.journal.set_note(&i.account_id, &i.position, i.note))
        }
        "journal/tags" => {
            let i: SetTags = input!();
            kept("Merkmale", s.journal.set_tags(&i.account_id, &i.position, i.lists))
        }
        "journal/picture" => {
            let i: OneTrade = input!();
            kept("Bild", s.journal.picture(&i.account_id, &i.position))
        }
        "journal/picture/set" => {
            let i: SetPicture = input!(MAX_PICTURE);
            kept("Bild", s.journal.set_picture(&i.account_id, &i.position, i.picture.as_deref()))
        }
        "plugins" => {
            let Nothing {} = input!();
            plugged(s.plugins.view().await)
        }
        "plugins/read" => {
            let i: OnePlugin = input!();
            plugged(s.plugins.read(&i.id))
        }
        "plugins/add" => {
            let i: AddPlugin = input!(MAX_PLUGIN);
            plugged(s.plugins.add(&i.source))
        }
        "plugins/on" => {
            let i: AllowPlugin = input!();
            plugged(s.plugins.turn_on(&i.id, &i.hash, i.rights).await)
        }
        "plugins/off" => {
            let i: OnePlugin = input!();
            plugged(s.plugins.turn_off(&i.id))
        }
        "plugins/remove" => {
            let i: OnePlugin = input!();
            plugged(s.plugins.remove(&i.id))
        }
        "market" => {
            let Nothing {} = input!();
            json(StatusCode::OK, &s.market.view().await)
        }
        "market/read" => {
            let i: OneOffer = input!();
            match s.market.read(&i.id, &i.version).await {
                Ok(text) => json(StatusCode::OK, &text),
                Err(e) => json(StatusCode::UNPROCESSABLE_ENTITY, &e),
            }
        }
        "plugins/run" => {
            let i: RunPlugin = input!(MAX_WORK);
            plugged(s.plugins.run(&i.id, i.work).await)
        }
        "analysis" => {
            let i: Analysis = input!();
            let analysis = match account(app).await {
                Ok(a) => analyze(app, &s.analyst, &s.rules, &a, &i.symbol, i.timeframe).await,
                Err(e) => Err(e),
            };
            traded(analysis.map(|a| Some(a).filter(|a| a.revision != i.revision)))
        }
        "screener/start" => {
            let i: Screen = input!();
            traded(match account(app).await {
                Ok(a) if s.scanner.start(&a, i.symbols, i.timeframe, s.rules.risk(&a).reading) => Ok(()),
                Ok(_) => Err(ApiError::new(ErrorCode::InvalidArgument, "needs symbols and a timeframe from M5 to D1")),
                Err(e) => Err(e),
            })
        }
        "screener/stop" => {
            let Nothing {} = input!();
            s.scanner.stop();
            answer(Ok(()))
        }
        "screener/read" => {
            let i: ReadScreen = input!();
            traded(account(app).await.map(|a| s.scanner.read(&a, i.id, i.from)))
        }
        "analysis/overlays" => {
            let i: Analysis = input!();
            let overlays = match account(app).await {
                Ok(a) => s.analyst.overlays(&a, &i.symbol, i.timeframe, &s.rules.risk(&a).reading).await,
                Err(e) => Err(e),
            };
            traded(overlays.map(|o| Some(o).filter(|o| o.revision != i.revision)))
        }
        "analysis/events" => {
            let i: EventsOf = input!();
            traded(match account(app).await {
                Ok(a) => s.analyst.events(&a, &i.symbol, i.days, &s.rules.risk(&a).reading).await,
                Err(e) => Err(e),
            })
        }
        "analysis/eventLog" => {
            let i: EventsOf = input!();
            traded(match account(app).await {
                Ok(a) => s.analyst.event_log(&a, &i.symbol, i.days, &s.rules.risk(&a).reading).await,
                Err(e) => Err(e),
            })
        }
        "analysis/spreads" => {
            let i: Symbol = input!();
            traded(match account(app).await {
                Ok(a) => s.analyst.spreads(&a, &i.symbol).await,
                Err(e) => Err(e),
            })
        }
        "analysis/study" => {
            let study: Study = input!(MAX_STUDY);
            traded(match account(app).await {
                Ok(a) => s.analyst.study(&a, study, &s.rules.risk(&a)).await,
                Err(e) => Err(e),
            })
        }
        "settings/analysis" => {
            let i: Stored = input!();
            answer(app.set_analysis(i.value))
        }
        "settings/pine" => {
            let i: Stored = input!(MAX_PINE);
            answer(app.set_pine(i.value))
        }
        "settings/appearance" => {
            let i: Stored = input!();
            answer(app.set_appearance(i.value))
        }
        "settings/confirmation" => {
            let i: Confirmation = input!();
            if i.account_id.is_empty() || i.account_id.len() > MAX_ACCOUNT_ID {
                return (StatusCode::BAD_REQUEST, "no account").into_response();
            }
            answer(app.set_without_confirmation(&i.account_id, i.without))
        }
        "settings/layouts" => {
            let i: Stored = input!(MAX_LAYOUTS);
            answer(app.set_layouts(i.value))
        }
        "trade/contract" => {
            let i: Symbol = input!();
            traded(app.contract(&i.symbol).await)
        }
        "trade/place" => {
            let i: Place = input!();
            traded(app.place_order(&i.account_id, &Actor::User, i.order).await)
        }
        "trade/modify" => {
            let i: Change = input!();
            traded(app.modify(&i.account_id, &Actor::User, &i.ticket, i.change).await)
        }
        "trade/cancel" => {
            let i: Ticket = input!();
            traded(app.cancel(&i.account_id, &Actor::User, &i.ticket).await)
        }
        "trade/close" => {
            let i: Ticket = input!();
            traded(app.close(&i.account_id, &Actor::User, &i.ticket, i.volume).await)
        }
        "trade/dismiss" => {
            let i: Dismiss = input!();
            traded(app.dismiss(&i.account_id, &i.client_order_id))
        }
        // Only for the user, see crates/manager.
        "trade/plan/set" => {
            let i: SetPlan = input!();
            traded(match manager(&s) {
                Ok(m) => m.set(&i.account_id, &i.ticket, i.rules).await,
                Err(e) => Err(e),
            })
        }
        "trade/plan/remove" => {
            let i: OnePlan = input!();
            traded(manager(&s).and_then(|m| m.remove(&i.account_id, &i.ticket)))
        }
        "trade/plan/resume" => {
            let i: OnePlan = input!();
            traded(manager(&s).and_then(|m| m.resume(&i.account_id, &i.ticket)))
        }
        "archive/state" => {
            let Nothing {} = input!();
            traded(app.records().await)
        }
        "archive/days" => {
            let i: Recorded = input!();
            traded(app.record_days(&i.symbol, i.from, i.to).await)
        }
        "archive/ticks" => {
            let i: Recorded = input!();
            traded(match account(app).await {
                Ok(a) => app.ticks(&a, &i.symbol, i.from, i.to, MAX_TICKS).await,
                Err(e) => Err(e),
            })
        }
        "archive/imported" => {
            let i: Recorded = input!();
            traded(app.imported(&i.symbol, i.from, i.to).await)
        }
        "archive/importedTicks" => {
            let i: Recorded = input!();
            traded(app.imported_ticks(&i.symbol, i.from, i.to, MAX_TICKS).await)
        }
        "archive/gaps" => {
            let i: RecordedCandles = input!();
            traded(app.candle_gaps(&i.symbol, i.timeframe, i.from, i.to).await)
        }
        "archive/refill" => {
            let i: Refill = input!();
            traded(app.refill(&i.symbol, i.timeframe, i.from).await)
        }
        "archive/record" => {
            let i: Record = input!();
            traded(app.record_symbol(&i.symbol, i.on).await)
        }
        // Only for the user: these two delete.
        "archive/limits" => {
            let i: Limits = input!();
            traded(app.set_record_limits(i).await)
        }
        "archive/delete" => {
            let i: DeleteRecord = input!();
            traded(app.delete_record(&i.source, &i.symbol).await)
        }
        "archive/checks" => {
            let Nothing {} = input!();
            json(StatusCode::OK, &s.refiller.view())
        }
        "archive/check" => {
            let Nothing {} = input!();
            s.refiller.check();
            json(StatusCode::OK, &s.refiller.view())
        }
        "archive/turn" => {
            let i: Switch = input!();
            noted(if s.refiller.turn(i.on) { Ok(()) } else { Err(Problem::Storage) })
        }
        "archive/open" => {
            let Nothing {} = input!();
            let folder = app.config_dir().map(|d| d.join("archive"));
            let opened = folder.is_some_and(|f| crate::open_browser(&f.to_string_lossy()).is_ok());
            noted(if opened { Ok(()) } else { Err(Problem::Storage) })
        }
        "import/begin" => {
            let i: BeginImport = input!();
            imported(s.imports.begin(i.zone))
        }
        "import/piece" => {
            let i: Piece = input!(MAX_PIECE);
            imported(s.imports.piece(i.id, &i.text))
        }
        "import/check" => {
            let i: ImportAs = input!();
            imported(s.imports.check(app.archive(), i.id, i.symbol).await)
        }
        "import/store" => {
            let i: ImportAs = input!();
            imported(s.imports.store(app.archive(), i.id, i.symbol).await)
        }
        "import/drop" => {
            let i: ImportId = input!();
            s.imports.drop(i.id);
            imported(Ok(()))
        }
        "connection" => {
            let i: Symbol = input!();
            json(StatusCode::OK, &app.pulse(&i.symbol))
        }
        "sources/state" => {
            let Nothing {} = input!();
            json(StatusCode::OK, &s.figures.sources().await)
        }
        "sources/turn" => {
            let i: TurnSource = input!();
            noted(if s.figures.turn(i.id, i.on) { Ok(()) } else { Err(Problem::Storage) })
        }
        "sources/cot" => {
            let i: PublishedOf = input!();
            json(StatusCode::OK, &s.figures.cot(&i.symbol, i.from, i.to).await)
        }
        "sources/yields" => {
            let i: Published = input!();
            json(StatusCode::OK, &s.figures.yields(i.from, i.to).await)
        }
        "sources/gauges" => {
            let Nothing {} = input!();
            json(StatusCode::OK, &s.figures.chosen())
        }
        "sources/choose" => {
            let i: Gauges = input!();
            noted(if s.figures.choose(i) { Ok(()) } else { Err(Problem::Storage) })
        }
        // Only for the user as well. An AI reads them over MCP.
        "rules" => {
            let Nothing {} = input!();
            json(StatusCode::OK, &s.rules.all())
        }
        "rules/read" => {
            let i: OneAccount = input!();
            json(StatusCode::OK, &s.rules.read(&i.account_id))
        }
        "rules/set" => {
            let i: SetRules = input!();
            traded(s.rules.set(&i.account_id, *i.profile))
        }
        "rules/remove" => {
            let i: OneAccount = input!();
            traded(s.rules.remove(&i.account_id))
        }
        "rules/lift" => {
            let i: OneAccount = input!();
            traded(s.rules.lift(&i.account_id))
        }
        "rules/restart" => {
            let i: Restart = input!();
            traded(s.rules.restart(&i.account_id, i.start_balance))
        }
        "rules/correct" => {
            let i: Correct = input!();
            traded(s.rules.correct(&i.account_id, i.base, i.peak))
        }
        "rules/check" => {
            let i: Place = input!();
            traded(s.rules.preview(&i.account_id, &i.order).await)
        }
        "calendar/read" => {
            let Nothing {} = input!();
            json(StatusCode::OK, &s.calendar.view().await)
        }
        "calendar/choose" => {
            let i: Choice = input!();
            noted(if s.calendar.choose(i.source) { Ok(()) } else { Err(Problem::Storage) })
        }
        "feeds/state" => {
            let Nothing {} = input!();
            json(StatusCode::OK, &s.feeds.view())
        }
        "feeds/ai" => {
            let Nothing {} = input!();
            json(StatusCode::OK, &s.feeds.for_ai())
        }
        // The user presses a button for each of these. An AI cannot reach them.
        "feeds/capital/test" => {
            let i: TestAccess = input!();
            let access = i.access.map(Entered::credentials);
            fed(s.feeds.hub().test(access, &i.symbols).await)
        }
        "feeds/capital/connect" => {
            let i: Entered = input!();
            fed(s.feeds.hub().connect(i.credentials()).await)
        }
        "feeds/capital/turn" => {
            let i: Switch = input!();
            fed(s.feeds.hub().turn(i.on).await)
        }
        "feeds/capital/remove" => {
            let Nothing {} = input!();
            fed(s.feeds.hub().remove().await)
        }
        "feeds/sentiment" => {
            let i: Watchlist = input!();
            if i.symbols.len() > feeds::MOST_SYMBOLS {
                return answer::<()>(Err(Error::Input));
            }
            let got = s.feeds.hub().sentiment(&i.symbols).await;
            fed(got.map(|g| feeds::Shown { at: g.at(), value: g.for_user().clone() }))
        }
        "notify/state" => {
            let Nothing {} = input!();
            json(StatusCode::OK, &s.notifier.view())
        }
        "notify/telegram" => {
            let i: Token = input!();
            noted(s.notifier.set_bot(&i.token).await)
        }
        "notify/pair" => {
            let Nothing {} = input!();
            noted(s.notifier.pair().await)
        }
        "notify/webhook" => {
            let i: Address = input!();
            noted(s.notifier.add_webhook(&i.url))
        }
        "notify/turn" => {
            let i: Turn = input!();
            noted(s.notifier.turn(&i.id, i.on))
        }
        "notify/remove" => {
            let i: Receiver = input!();
            noted(s.notifier.remove(&i.id))
        }
        "notify/test" => {
            let i: Tried = input!();
            noted(s.notifier.test(&i.id, &i.alarm).await)
        }
        "notify/send" => {
            let i: Alarm = input!();
            s.notifier.send(i);
            noted(Ok(()))
        }
        "notify/say" => {
            let i: Say = input!();
            let manner = Manner { speaker: i.speaker, rate: i.rate, volume: i.volume, again: i.again };
            json(StatusCode::OK, &s.voice.say(&i.text, i.language, manner).await)
        }
        _ => {
            let Some(ai) = &s.ai else { return StatusCode::NOT_FOUND.into_response() };
            match name.as_str() {
                "ai/state" => {
                    let Nothing {} = input!();
                    json(StatusCode::OK, &ai.view().await)
                }
                "ai/policy" => {
                    let i: ai::Allow = input!();
                    traded(ai.allow(&i.account_id, i.policy).await)
                }
                "ai/stop" => {
                    let Nothing {} = input!();
                    traded(ai.guard.stop())
                }
                "ai/resume" => {
                    let Nothing {} = input!();
                    traded(ai.guard.resume())
                }
                "ai/cancel" => {
                    let i: ai::Account = input!();
                    traded(ai.guard.cancel_orders(&i.account_id))
                }
                "ai/acknowledge" => {
                    let i: ai::Account = input!();
                    traded(ai.guard.acknowledge(&i.account_id).await)
                }
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
    }
}

fn imported<T: Serialize>(result: Result<T, NotImported>) -> Response {
    #[derive(Serialize)]
    struct Refused {
        code: NotImported,
    }
    match result {
        Ok(v) => json(StatusCode::OK, &v),
        Err(code) => json(StatusCode::UNPROCESSABLE_ENTITY, &Refused { code }),
    }
}

/// Only a code, so that no secret can be in an error.
fn noted<T: Serialize>(result: Result<T, Problem>) -> Response {
    #[derive(Serialize)]
    struct Refused {
        code: Problem,
    }
    match result {
        Ok(v) => json(StatusCode::OK, &v),
        Err(code) => json(StatusCode::UNPROCESSABLE_ENTITY, &Refused { code }),
    }
}

/// Something of a data source. Only a code, like [`noted`].
fn fed<T: Serialize, E: Into<feeds::Problem>>(result: Result<T, E>) -> Response {
    #[derive(Serialize)]
    struct Refused {
        code: feeds::Problem,
    }
    match result {
        Ok(v) => json(StatusCode::OK, &v),
        Err(e) => json(StatusCode::UNPROCESSABLE_ENTITY, &Refused { code: e.into() }),
    }
}

async fn logged_in(s: &Inner, result: lumenview_core::Result<()>) -> Response {
    if let (Ok(()), Some(ai)) = (&result, &s.ai) {
        ai.logged_in().await;
    }
    answer(result)
}

fn manager(s: &Inner) -> lumenview_api::Result<&Manager> {
    s.manager.as_ref().ok_or_else(|| ApiError::new(ErrorCode::Internal, "the plans cannot be read"))
}

async fn account(app: &App) -> lumenview_api::Result<String> {
    let mut accounts = app.accounts().await?;
    accounts.pop().map(|a| a.account_id).ok_or_else(|| ApiError::new(ErrorCode::NotConnected, "not logged in"))
}

/// With the rules of the account.
pub(crate) async fn analyze(
    app: &App,
    analyst: &Analyst,
    rules: &RuleBook,
    a: &str,
    symbol: &str,
    tf: lumenview_api::Timeframe,
) -> lumenview_api::Result<lumenview_analysis::Analysis> {
    let risk = rules.risk(a);
    let contract = async {
        let c = app.contract(symbol).await.ok()?;
        Some(Contract {
            unit_value: c.unit_value,
            volume_min: c.volume_min,
            volume_max: c.volume_max,
            volume_step: c.volume_step,
        })
    };
    analyst.analysis(a, symbol, tf, &risk, contract).await
}

fn plugged<T: Serialize>(result: Result<T, lumenview_plugins::Error>) -> Response {
    match result {
        Ok(v) => json(StatusCode::OK, &v),
        Err(e) => json(StatusCode::UNPROCESSABLE_ENTITY, &e),
    }
}

/// An error here means that certainly nothing was sent.
fn traded<T: Serialize>(result: lumenview_api::Result<T>) -> Response {
    #[derive(Serialize)]
    struct Refused {
        code: ErrorCode,
    }
    match result {
        Ok(v) => json(StatusCode::OK, &v),
        Err(e) => json(StatusCode::UNPROCESSABLE_ENTITY, &Refused { code: e.code }),
    }
}

/// Something of the journal. The terminal says what is wrong with the file.
fn kept<T: Serialize>(what: &str, result: std::io::Result<T>) -> Response {
    traded(result.map_err(|e| {
        let code = match e.kind() {
            std::io::ErrorKind::InvalidInput => ErrorCode::InvalidArgument,
            std::io::ErrorKind::NotFound => ErrorCode::NotFound,
            _ => ErrorCode::Internal,
        };
        if code == ErrorCode::Internal {
            println!("Journal, {what}: {e}");
        }
        ApiError::new(code, String::new())
    }))
}

fn answer<T: Serialize>(result: Result<T, Error>) -> Response {
    match result {
        Ok(v) => json(StatusCode::OK, &v),
        Err(e) => {
            let certificate = if let Error::Certificate(c) = &e { Some(&**c) } else { None };
            json(StatusCode::UNPROCESSABLE_ENTITY, &ErrorBody { code: e.code(), certificate })
        }
    }
}

/// Streams changes. The browser sends the chart it shows.
async fn events(State(s): Shared, upgrade: WebSocketUpgrade) -> Response {
    let upgrade = upgrade.max_message_size(MAX_MESSAGE).max_frame_size(MAX_MESSAGE);
    upgrade.on_upgrade(async move |socket| follow(socket, s.app.open_stream(), s.plans.clone(), s.rules.view()).await)
}

/// Lets the window carry out what an AI asks for. Like everything under `/api`
/// it needs the cookie of the interface, which the AI does not have.
async fn remote(State(s): Shared, upgrade: WebSocketUpgrade) -> Response {
    match &s.ai {
        Some(ai) => ai.ui.accept(upgrade),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Waits for other plans. Without a manager there are none after the first.
async fn planned(view: &mut watch::Receiver<View>) -> String {
    #[derive(Serialize)]
    struct Plans<'a> {
        plans: &'a View,
    }
    if view.changed().await.is_ok()
        && let Ok(text) = serde_json::to_string(&Plans { plans: &view.borrow_and_update() })
    {
        return text;
    }
    std::future::pending().await
}

/// Waits for news about the rules of the account.
async fn ruled(view: &mut watch::Receiver<rules::View>) -> String {
    #[derive(Serialize)]
    struct News<'a> {
        rules: &'a rules::View,
    }
    if view.changed().await.is_ok()
        && let Ok(text) = serde_json::to_string(&News { rules: &view.borrow_and_update() })
    {
        return text;
    }
    std::future::pending().await
}

async fn follow(
    mut socket: WebSocket,
    stream: Stream,
    mut plans: watch::Receiver<View>,
    mut rules: watch::Receiver<rules::View>,
) {
    // Whoever connects has to hear of those that are there already, but first of the state.
    plans.mark_changed();
    rules.mark_changed();
    let mut begun = false;
    loop {
        // Only one side of the socket can be used at a time, so waiting for
        // changes and for messages takes turns.
        let batch = tokio::select! {
            message = socket.recv() => match message {
                Some(Ok(m)) if show(&stream, &m) => continue,
                _ => return,
            },
            batch = stream.next() => serde_json::to_string(&batch),
            text = planned(&mut plans), if begun => Ok(text),
            text = ruled(&mut rules), if begun => Ok(text),
        };
        let Ok(text) = batch else { return };
        begun = true;
        if !matches!(timeout(SEND_LIMIT, socket.send(Message::Text(text.into()))).await, Ok(Ok(()))) {
            return;
        }
        let pause = sleep(BATCH_INTERVAL);
        tokio::pin!(pause);
        loop {
            tokio::select! {
                message = socket.recv() => match message {
                    Some(Ok(m)) if show(&stream, &m) => {}
                    _ => return,
                },
                () = &mut pause => break,
            }
        }
    }
}

/// Returns whether to go on.
fn show(stream: &Stream, message: &Message) -> bool {
    #[derive(Deserialize)]
    struct In {
        symbol: Option<String>,
        #[serde(default)]
        timeframe: String,
        #[serde(default)]
        background: bool,
        /// The symbols whose order books this connection shows.
        depth: Option<Vec<String>>,
    }
    let text = match message {
        Message::Text(t) => t,
        Message::Ping(_) | Message::Pong(_) => return true,
        Message::Binary(_) | Message::Close(_) => return false,
    };
    let Ok(i) = serde_json::from_str::<In>(text) else { return false };
    if let Some(symbols) = &i.depth {
        // Too many: nothing in the message counts.
        if symbols.len() > MAX_DEPTHS {
            return true;
        }
        stream.show_depth(symbols);
        // Then it is not about the chart.
        if i.symbol.is_none() {
            return true;
        }
    }
    let symbol = i.symbol.unwrap_or_default();
    if symbol.is_empty() {
        stream.close_chart();
    } else if let Ok(tf) = i.timeframe.parse() {
        // The symbol can be unknown, or the login just over. The chart then
        // stays without news.
        let _ = stream.show_chart(&symbol, tf, i.background);
    }
    true
}
