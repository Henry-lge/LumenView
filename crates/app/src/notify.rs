//! Sends alarms to the user's phone over Telegram, and to webhooks.
//!
//! Where they go is up to the user alone: an AI can neither read nor change
//! it. The token of the bot and the addresses are secrets. They stay in a file
//! of their own, and neither the interface nor an error ever shows them.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::http::Uri;
use lumenview_api::Unfinished;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::sleep;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

const TELEGRAM: &str = "https://api.telegram.org";
const FILE: &str = "notify.json";
const LIMIT: Duration = Duration::from_secs(15);
/// How long Telegram holds a question while nothing was written to the bot.
const LISTEN: u64 = 10;
/// Two open windows find the same alarm at about the same time.
const SAME: Duration = Duration::from_secs(10);
/// After this time an alarm is no news.
const TOO_LATE: Duration = Duration::from_secs(300);
const PAUSES: [u64; 4] = [2, 10, 30, 60];
const MAX_WAITING: usize = 30;
const MAX_WEBHOOKS: usize = 5;
const MAX_TEXT: usize = 1000;
const MAX_ANSWER: u64 = 1 << 20;

/// What an alarm says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Alarm {
    pub symbol: String,
    /// For example "Preis" or the name of a script.
    pub from: String,
    pub text: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub timeframe: Option<String>,
    /// Unix milliseconds on the broker's clock.
    pub time: i64,
}

/// Why something did not work. The interface has the words for it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    Input,
    /// Telegram does not know this token.
    Token,
    /// The user blocked the bot or deleted the chat.
    Chat,
    /// Another program already receives what is written to this bot.
    InUse,
    /// No answer.
    Offline,
    /// The other side does not want it.
    Refused,
    /// The settings could not be stored.
    Storage,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    telegram: Option<Bot>,
    webhooks: Vec<Webhook>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Bot {
    token: String,
    /// The name without the @.
    name: String,
    /// Unknown until the user wrote to the bot.
    chat: Option<Chat>,
    on: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Chat {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Webhook {
    id: String,
    url: String,
    on: bool,
}

/// What became of the last message to one receiver.
#[derive(Debug, Clone, Serialize)]
pub struct Last {
    /// Unix milliseconds.
    at: u64,
    problem: Option<Problem>,
}

/// What the interface may know.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    telegram: Option<BotView>,
    webhooks: Vec<WebhookView>,
}

#[derive(Debug, Serialize)]
struct BotView {
    name: String,
    /// `None` until the user wrote to the bot.
    chat: Option<String>,
    /// What to write to the bot until then.
    code: Option<String>,
    on: bool,
    last: Option<Last>,
}

#[derive(Debug, Serialize)]
struct WebhookView {
    id: String,
    /// Without the path, which can be a secret.
    host: String,
    on: bool,
    last: Option<Last>,
}

/// One receiver. Its messages go out one after the other.
#[derive(Clone)]
struct Line {
    id: String,
    turn: Arc<tokio::sync::Mutex<()>>,
    waiting: Arc<AtomicUsize>,
    last: Option<Last>,
}

#[derive(Default)]
struct State {
    saved: Saved,
    lines: Vec<Line>,
    /// Only who knows it can connect a chat with the bot.
    code: String,
    /// What was already read from the bot.
    offset: i64,
    recent: VecDeque<(Instant, Alarm)>,
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Notifier(Arc<Inner>);

struct Inner {
    /// `None`: memory only.
    path: Option<PathBuf>,
    telegram: String,
    state: Mutex<State>,
    /// Telegram answers only one question for messages at a time.
    listening: tokio::sync::Mutex<()>,
}

const BOT: &str = "telegram";

type Result<T> = std::result::Result<T, Problem>;

/// Why a message did not arrive.
#[derive(Debug, PartialEq)]
enum Failed {
    /// Trying again makes no sense.
    Final(Problem),
    /// Perhaps it works later, at the earliest after this time.
    Later(Problem, Option<Duration>),
}

impl Failed {
    fn problem(&self) -> Problem {
        match self {
            Self::Final(p) | Self::Later(p, _) => *p,
        }
    }
}

impl Notifier {
    /// `telegram` replaces the address of Telegram, for tests.
    pub fn open(dir: Option<PathBuf>, telegram: Option<String>) -> Self {
        let path = dir.map(|d| d.join(FILE));
        let saved = path.as_ref().and_then(|p| match std::fs::read(p) {
            Ok(raw) => serde_json::from_slice(&raw).ok().or_else(|| {
                // It is set aside, not overwritten.
                let _ = std::fs::rename(p, p.with_extension("damaged.json"));
                None
            }),
            Err(_) => None,
        });
        let state = State { saved: saved.unwrap_or_default(), code: secret(), ..State::default() };
        Self(Arc::new(Inner {
            path,
            telegram: telegram.unwrap_or_else(|| TELEGRAM.into()),
            state: Mutex::new(state),
            listening: Default::default(),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the settings, or nothing if they cannot be stored.
    fn change<T>(&self, change: impl FnOnce(&mut Saved) -> Result<T>) -> Result<T> {
        let mut state = self.state();
        let mut next = state.saved.clone();
        let out = change(&mut next)?;
        if let Some(path) = &self.0.path {
            write(path, &next).map_err(|_| Problem::Storage)?;
        }
        state.saved = next;
        Ok(out)
    }

    pub fn view(&self) -> View {
        let state = self.state();
        let last = |id: &str| state.lines.iter().find(|l| l.id == id).and_then(|l| l.last.clone());
        View {
            telegram: state.saved.telegram.as_ref().map(|b| BotView {
                name: b.name.clone(),
                chat: b.chat.as_ref().map(|c| c.name.clone()),
                code: b.chat.is_none().then(|| state.code.clone()),
                on: b.on,
                last: last(BOT),
            }),
            webhooks: state
                .saved
                .webhooks
                .iter()
                .map(|w| WebhookView { id: w.id.clone(), host: host(&w.url), on: w.on, last: last(&w.id) })
                .collect(),
        }
    }

    /// Takes over a bot if Telegram knows the token.
    pub async fn set_bot(&self, token: &str) -> Result<()> {
        let token = token.trim().to_owned();
        // It becomes part of an address.
        let fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-');
        if !(10..=200).contains(&token.len()) || !token.contains(':') || !token.chars().all(fine) {
            return Err(Problem::Token);
        }
        let me = self.ask(&token, "getMe", json!({}), LIMIT).await.map_err(|f| f.problem())?;
        let name = me["username"].as_str().ok_or(Problem::Refused)?.to_owned();
        self.change(|s| {
            // A new token of the same bot keeps the chat.
            let chat = s.telegram.take().filter(|b| b.name == name).and_then(|b| b.chat);
            s.telegram = Some(Bot { token, name, chat, on: true });
            Ok(())
        })?;
        let mut state = self.state();
        (state.offset, state.code) = (0, secret());
        state.lines.retain(|l| l.id != BOT);
        Ok(())
    }

    /// Waits a few seconds for the user to write the code to the bot. Returns
    /// whether a chat is known now.
    pub async fn pair(&self) -> Result<bool> {
        let _one = self.0.listening.lock().await;
        let (bot, code, offset) = {
            let state = self.state();
            let bot = state.saved.telegram.clone().ok_or(Problem::Input)?;
            (bot, state.code.clone(), state.offset)
        };
        if bot.chat.is_some() {
            return Ok(true);
        }
        let question = json!({"offset": offset, "timeout": LISTEN, "allowed_updates": ["message"]});
        let limit = Duration::from_secs(LISTEN) + LIMIT;
        let updates = self.ask(&bot.token, "getUpdates", question, limit).await.map_err(|f| f.problem())?;
        let updates = updates.as_array().ok_or(Problem::Refused)?;
        let found = updates.iter().find_map(|u| {
            let message = &u["message"];
            message["text"].as_str().filter(|t| t.to_lowercase().contains(&code))?;
            let chat = &message["chat"];
            let name = ["title", "first_name", "username"].iter().find_map(|k| chat[k].as_str());
            Some(Chat { id: chat["id"].as_i64()?, name: name.unwrap_or("Telegram").chars().take(60).collect() })
        });
        let read = updates.iter().filter_map(|u| u["update_id"].as_i64()).max();
        let connected = found.is_some();
        if let Some(chat) = found {
            self.change(|s| {
                // Meanwhile the user may have taken another bot.
                let same = s.telegram.as_mut().filter(|b| b.token == bot.token).ok_or(Problem::Input)?;
                same.chat = Some(chat);
                Ok(())
            })?;
        }
        if let Some(read) = read {
            let mut state = self.state();
            if state.saved.telegram.as_ref().is_some_and(|b| b.token == bot.token) {
                state.offset = read + 1;
            }
        }
        Ok(connected)
    }

    pub fn add_webhook(&self, url: &str) -> Result<()> {
        let url = url.trim().to_owned();
        if !allowed(&url) {
            return Err(Problem::Input);
        }
        self.change(|s| {
            if s.webhooks.len() >= MAX_WEBHOOKS || s.webhooks.iter().any(|w| w.url == url) {
                return Err(Problem::Input);
            }
            s.webhooks.push(Webhook { id: secret(), url, on: true });
            Ok(())
        })
    }

    /// `id` is that of a webhook, or "telegram".
    pub fn turn(&self, id: &str, on: bool) -> Result<()> {
        self.change(|s| {
            if id == BOT {
                s.telegram.as_mut().ok_or(Problem::Input)?.on = on;
            } else {
                s.webhooks.iter_mut().find(|w| w.id == id).ok_or(Problem::Input)?.on = on;
            }
            Ok(())
        })
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        self.change(|s| {
            if id == BOT {
                s.telegram = None;
            }
            s.webhooks.retain(|w| w.id != id);
            Ok(())
        })?;
        self.state().lines.retain(|l| l.id != id);
        Ok(())
    }

    /// Sends one message right now and tells what became of it.
    pub async fn test(&self, id: &str, alarm: &Alarm) -> Result<()> {
        let result = self.deliver(id, alarm).await.map_err(|f| f.problem());
        self.note(id, result.err());
        result
    }

    /// Sends an alarm to everything that is on, in the background.
    pub fn send(&self, mut alarm: Alarm) {
        for text in [&mut alarm.symbol, &mut alarm.from, &mut alarm.text].into_iter().chain(&mut alarm.detail) {
            if text.chars().count() > MAX_TEXT {
                *text = text.chars().take(MAX_TEXT).chain(['…']).collect();
            }
        }
        let mut state = self.state();
        state.recent.retain(|(at, _)| at.elapsed() < SAME);
        let same = |a: &Alarm| {
            (&a.symbol, &a.from, &a.text, &a.timeframe) == (&alarm.symbol, &alarm.from, &alarm.text, &alarm.timeframe)
        };
        if state.recent.iter().any(|(_, a)| same(a)) {
            return;
        }
        state.recent.push_back((Instant::now(), alarm.clone()));
        let bot = state.saved.telegram.iter().filter(|b| b.on && b.chat.is_some()).map(|_| BOT.to_owned());
        let ids: Vec<_> = bot.chain(state.saved.webhooks.iter().filter(|w| w.on).map(|w| w.id.clone())).collect();
        for id in ids {
            let line = state.line(&id);
            if line.waiting.fetch_add(1, Ordering::Relaxed) >= MAX_WAITING {
                line.waiting.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let (own, alarm) = (self.clone(), alarm.clone());
            tokio::spawn(async move { own.insist(id, line, alarm).await });
        }
    }

    /// Tries again for a while if the other side does not answer.
    async fn insist(self, id: String, line: Line, alarm: Alarm) {
        let begin = Instant::now();
        let _turn = line.turn.lock().await;
        let mut pauses = PAUSES.into_iter();
        // What waited too long behind others is no news either.
        while begin.elapsed() < TOO_LATE {
            let failed = match self.deliver(&id, &alarm).await {
                Ok(()) => {
                    self.note(&id, None);
                    break;
                }
                Err(f) => f,
            };
            self.note(&id, Some(failed.problem()));
            let Failed::Later(_, wait) = failed else { break };
            let Some(pause) = pauses.next() else { break };
            let pause = wait.unwrap_or(Duration::from_secs(pause));
            if begin.elapsed() + pause >= TOO_LATE {
                break;
            }
            sleep(pause).await;
        }
        line.waiting.fetch_sub(1, Ordering::Relaxed);
    }

    fn note(&self, id: &str, problem: Option<Problem>) {
        let mut state = self.state();
        let known =
            if id == BOT { state.saved.telegram.is_some() } else { state.saved.webhooks.iter().any(|w| w.id == id) };
        if known {
            let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            state.line(id);
            let line = state.lines.iter_mut().find(|l| l.id == id).expect("just there");
            line.last = Some(Last { at, problem });
        }
    }

    async fn deliver(&self, id: &str, alarm: &Alarm) -> std::result::Result<(), Failed> {
        let gone = Failed::Final(Problem::Input);
        if id == BOT {
            // Read anew each time: the user may have changed it.
            let bot = self.state().saved.telegram.clone();
            let Some((token, chat)) = bot.and_then(|b| Some((b.token, b.chat?.id))) else { return Err(gone) };
            let message = json!({"chat_id": chat, "text": words(alarm)});
            return self.ask(&token, "sendMessage", message, LIMIT).await.map(|_| ());
        }
        let Some(url) = self.state().saved.webhooks.iter().find(|w| w.id == id).map(|w| w.url.clone()) else {
            return Err(gone);
        };
        let (status, _) = post(url, hook(alarm), LIMIT, Some(Unfinished::new())).await?;
        match status {
            200..300 => Ok(()),
            429 | 500.. => Err(Failed::Later(Problem::Refused, None)),
            _ => Err(Failed::Final(Problem::Refused)),
        }
    }

    /// Asks Telegram. The token is part of the address, so no error may carry it.
    async fn ask(&self, token: &str, method: &str, body: Value, limit: Duration) -> std::result::Result<Value, Failed> {
        let url = format!("{}/bot{token}/{method}", self.0.telegram);
        let busy = (method == "sendMessage").then(Unfinished::new);
        let (status, answer) = post(url, body, limit, busy).await?;
        let mut answer: Value = serde_json::from_slice(&answer).unwrap_or_default();
        if status == 200 && answer["ok"] == true {
            return Ok(answer["result"].take());
        }
        let wait = answer["parameters"]["retry_after"].as_u64().map(Duration::from_secs);
        Err(match status {
            // A path with a wrong token does not exist.
            401 | 404 => Failed::Final(Problem::Token),
            403 | 400 if method == "sendMessage" => Failed::Final(Problem::Chat),
            409 => Failed::Final(Problem::InUse),
            429 | 500.. => Failed::Later(Problem::Refused, wait),
            _ => Failed::Final(Problem::Refused),
        })
    }
}

impl State {
    fn line(&mut self, id: &str) -> Line {
        if let Some(l) = self.lines.iter().find(|l| l.id == id) {
            return l.clone();
        }
        let line = Line { id: id.into(), turn: Default::default(), waiting: Default::default(), last: None };
        self.lines.push(line.clone());
        line
    }
}

/// Status and body. Every status counts as an answer. The end of the program
/// waits if it is `busy`, which is for messages only.
async fn post(
    url: String,
    body: Value,
    limit: Duration,
    busy: Option<Unfinished>,
) -> std::result::Result<(u16, Vec<u8>), Failed> {
    let offline = || Failed::Later(Problem::Offline, None);
    let task = tokio::task::spawn_blocking(move || {
        let _busy = busy;
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(lumenview_sources::crypto_provider())
            .build();
        // A redirect could lead anywhere, for example out of encryption.
        let config = Agent::config_builder().timeout_global(Some(limit)).tls_config(tls).max_redirects(0);
        let agent = config.http_status_as_error(false).user_agent("LumenView").build().new_agent();
        let request = agent.post(url).header("Content-Type", "application/json");
        let mut answer = request.send(body.to_string()).ok()?;
        let status = answer.status().as_u16();
        Some((status, answer.body_mut().with_config().limit(MAX_ANSWER).read_to_vec().unwrap_or_default()))
    });
    task.await.ok().flatten().ok_or_else(offline)
}

/// One message as the user reads it.
fn words(a: &Alarm) -> String {
    let place = a.timeframe.as_ref().map_or_else(|| a.symbol.clone(), |tf| format!("{} {tf}", a.symbol));
    let detail = a.detail.as_ref().filter(|d| !d.is_empty()).map(|d| format!("\n{d}")).unwrap_or_default();
    format!("🔔 {place}: {}{detail}\n{}", a.text, a.from)
}

/// `content` is what Discord shows and `text` what Slack shows.
fn hook(a: &Alarm) -> Value {
    let words = words(a);
    json!({
        "source": "LumenView", "symbol": a.symbol, "timeframe": a.timeframe, "from": a.from, "alarm": a.text,
        "detail": a.detail, "time": a.time, "text": words, "content": words,
        // Text of a script must not call anybody in Discord.
        "allowed_mentions": { "parse": [] },
    })
}

fn host(url: &str) -> String {
    url.parse::<Uri>().ok().and_then(|u| u.authority().map(|a| a.to_string())).unwrap_or_default()
}

/// Without encryption only within the own network.
fn allowed(url: &str) -> bool {
    let Ok(uri) = url.parse::<Uri>() else { return false };
    let Some(authority) = uri.authority() else { return false };
    if url.len() > 2000 || authority.as_str().contains('@') || authority.host().is_empty() {
        return false;
    }
    let host = authority.host().trim_matches(['[', ']']);
    let near = match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        Err(_) => host == "localhost" || host.ends_with(".local"),
    };
    match uri.scheme_str() {
        Some("https") => true,
        Some("http") => near,
        _ => false,
    }
}

fn secret() -> String {
    rand::random::<[u8; 8]>().iter().map(|b| format!("{b:02x}")).collect()
}

/// Replaces the file in one step, only the user can read it.
fn write(path: &std::path::Path, saved: &Saved) -> io::Result<()> {
    let new = path.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&new)?;
    file.write_all(&serde_json::to_vec_pretty(saved)?)?;
    file.sync_all()?;
    std::fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_encrypted_or_near_webhooks() {
        for good in [
            "https://example.com/x?y=1",
            "http://127.0.0.1:8123/a",
            "http://192.168.1.5/",
            "http://nas.local/x",
            "http://[::1]:80/",
        ] {
            assert!(allowed(good), "{good}");
        }
        for bad in [
            "http://example.com/",
            "ftp://127.0.0.1/",
            "example.com",
            "",
            "https://a:b@example.com/",
            "http://127.0.0.1.example.com/",
            "file:///etc/passwd",
        ] {
            assert!(!allowed(bad), "{bad}");
        }
        assert_eq!(host("https://discord.com/api/webhooks/1/secret"), "discord.com");
    }

    #[test]
    fn says_what_happened() {
        let a = Alarm {
            symbol: "EURUSD".into(),
            from: "Price".into(),
            text: "Price rises above 1.10000".into(),
            detail: Some("1.10002".into()),
            timeframe: Some("H1".into()),
            time: 1,
        };
        assert_eq!(words(&a), "🔔 EURUSD H1: Price rises above 1.10000\n1.10002\nPrice");
        assert_eq!(hook(&a)["content"], hook(&a)["text"]);
        assert_eq!(hook(&a)["allowed_mentions"], serde_json::json!({ "parse": [] }));
    }
}
