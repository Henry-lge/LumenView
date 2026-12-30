//! Indicators in Python, one file each, that others may have written.
//!
//! A plugin gets candles and gives lines. There is no way for it to an order,
//! an account, a file or the network, see [`sandbox`]. None runs before the
//! user turned it on, and what the user allowed is exactly the text that was
//! there then: any change turns it off again.
//!
//! Such a file begins with what it is, as JSON in comments:
//!
//! ```python
//! # /// lumenview
//! # {"id": "sma", "title": "SMA", "version": "1.0", "rights": ["candles"],
//! #  "inputs": [{"key": "length", "title": "Length", "default": 20, "min": 1}]}
//! # ///
//! def calculate(bars, inputs):
//!     return {"plots": [{"title": "SMA", "values": [...]}]}
//! ```
//!
//! With `"card": true` it also has a card in the analysis, which shows text,
//! numbers and lines and nothing else: `"card": {"says": "Calm", "rows":
//! [{"label": "ATR", "value": 12.5}], "lines": [{"title": "ATR", "values":
//! [...]}]}`. With `"draws": false` it has only that.

mod sandbox;

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{OnceCell, Semaphore};

pub use sandbox::Sandbox;
use sandbox::Stopped;

const MAX_SOURCE: usize = 256 << 10;
const MAX_PLUGINS: usize = 100;
pub const MAX_BARS: usize = 20_000;
const MAX_PLOTS: usize = 16;
const MAX_LEVELS: usize = 50;
const MAX_TRADES: usize = 5000;
const MAX_ROWS: usize = 12;
const MAX_LINES: usize = 4;
const MAX_POINTS: usize = 500;
const LIMIT: Duration = Duration::from_secs(10);
/// More than this wait for nothing: the page asks again with newer candles.
const MOST_WAITING: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Right {
    /// Those of the chart that it is in.
    Candles,
    /// The user's closed trades of the symbol.
    Trades,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Field {
    pub key: String,
    #[serde(default)]
    pub title: String,
    /// Its type is that of the values: a number, a text or yes and no.
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

fn yes() -> bool {
    true
}

/// What a plugin says about itself. Nobody checked whether it is true.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub title: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub license: String,
    /// Draws over the candles instead of below them.
    #[serde(default)]
    pub overlay: bool,
    /// Has a card of its own in the analysis.
    #[serde(default)]
    pub card: bool,
    /// `false`: only the card, nothing in the chart.
    #[serde(default = "yes")]
    pub draws: bool,
    /// Unknown ones are a mistake, so nobody allows what does not exist.
    pub rights: Vec<Right>,
    #[serde(default)]
    pub inputs: Vec<Field>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Off,
    On,
    /// It was on, but the file is another one now.
    Changed,
    /// The file is no plugin, or too large.
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    pub id: String,
    pub state: State,
    /// Of the file as it is now. Goes back with [`Plugins::turn_on`].
    pub hash: Option<String>,
    pub manifest: Option<Manifest>,
    /// What the user allowed, while it is on.
    pub allowed: Vec<Right>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub sandbox: Sandbox,
    /// Where the files are, for the user who wants to look.
    pub folder: Option<PathBuf>,
    pub plugins: Vec<Plugin>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "code")]
pub enum Error {
    /// The begin of the file does not say what it is, or something in it is wrong.
    Manifest,
    TooLarge,
    TooMany,
    NotFound,
    /// The file is not the one that the user saw.
    Changed,
    Off,
    /// It may only run shut off, and that is not possible here.
    NoSandbox,
    Input,
    /// Others are waiting already.
    Busy,
    TooSlow,
    Broken,
    /// It answered something that cannot be drawn.
    Answer,
    Disk,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Work {
    pub symbol: String,
    pub timeframe: String,
    pub digits: u32,
    pub bars: Bars,
    #[serde(default)]
    pub inputs: Map<String, Value>,
    /// Only passed on if the user allowed it.
    #[serde(default)]
    pub trades: Vec<Value>,
}

/// Lists of the same length, the oldest candle first.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bars {
    /// Unix milliseconds on the server's clock.
    pub time: Vec<i64>,
    pub open: Vec<f64>,
    pub high: Vec<f64>,
    pub low: Vec<f64>,
    pub close: Vec<f64>,
    pub volume: Vec<f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Style {
    #[default]
    Line,
    Histogram,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plot {
    pub title: String,
    #[serde(default)]
    pub style: Style,
    /// `#rrggbb`
    #[serde(default)]
    pub color: Option<String>,
    /// One per candle.
    pub values: Vec<Option<f64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub price: f64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    Up,
    Down,
    Warn,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Cell {
    Number(f64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub label: String,
    pub value: Cell,
    #[serde(default)]
    pub tone: Option<Tone>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub title: String,
    /// The oldest first. All lines of a card share the scale.
    pub values: Vec<Option<f64>>,
    #[serde(default)]
    pub color: Option<String>,
}

/// Plain text, numbers and lines. The page never reads any of it as HTML or as a link.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    #[serde(default)]
    pub says: String,
    #[serde(default)]
    pub rows: Vec<Row>,
    #[serde(default)]
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drawn {
    #[serde(default)]
    pub plots: Vec<Plot>,
    #[serde(default)]
    pub levels: Vec<Level>,
    #[serde(default)]
    pub card: Option<Card>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Outcome {
    Drawn {
        drawn: Drawn,
        /// What it printed.
        notes: String,
    },
    /// A mistake in the plugin. `line` is 0 if it is unknown.
    Failed { message: String, line: u32, notes: String },
}

#[derive(Deserialize)]
struct Told {
    result: Option<Drawn>,
    error: Option<String>,
    #[serde(default)]
    line: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Allowed {
    hash: String,
    rights: Vec<Right>,
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Plugins(Arc<Inner>);

struct Inner {
    /// Of all settings. `None`: there are no plugins.
    dir: Option<PathBuf>,
    /// One change after the other.
    files: Mutex<()>,
    sandbox: OnceCell<Sandbox>,
    turn: Semaphore,
    waiting: Semaphore,
}

/// It becomes the name of a file.
fn is_id(id: &str) -> bool {
    (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Also without the characters that turn the direction of a text, as they can hide what it says.
fn short(s: &str, most: usize) -> bool {
    let hidden = |c: char| {
        c.is_control() || matches!(c, '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    s.chars().count() <= most && !s.chars().any(hidden)
}

/// Before `lumenview`, the characters of a line of comment.
fn manifest(source: &str) -> Result<Manifest, Error> {
    let mut lines = source.lines().map(str::trim_end).skip_while(|l| *l != "# /// lumenview").skip(1);
    let mut text = String::new();
    loop {
        match lines.next().and_then(|l| l.strip_prefix('#')) {
            Some(" ///") => break,
            Some(line) => text.push_str(line),
            None => return Err(Error::Manifest),
        }
        text.push('\n');
    }
    let m: Manifest = serde_json::from_str(&text).map_err(|_| Error::Manifest)?;
    let fits = |f: &Field| {
        let kind =
            matches!(f.default, Value::Number(_) | Value::Bool(_)) || f.default.as_str().is_some_and(|s| short(s, 200));
        (1..=40).contains(&f.key.len()) && short(&f.key, 40) && short(&f.title, 80) && kind
    };
    let fine = is_id(&m.id)
        && !m.title.trim().is_empty()
        && short(&m.title, 80)
        && short(&m.version, 20)
        && short(&m.author, 80)
        && short(&m.about, 500)
        && short(&m.license, 40)
        && m.inputs.len() <= 30
        && m.inputs.iter().all(fits)
        && (m.card || m.draws)
        // Without candles there would be nothing to compute with.
        && m.rights.contains(&Right::Candles);
    if fine { Ok(m) } else { Err(Error::Manifest) }
}

/// The checksum that a permission is bound to.
pub fn hash(source: &str) -> String {
    Sha256::digest(source.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn disk(_: io::Error) -> Error {
    Error::Disk
}

impl Plugins {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self(Arc::new(Inner {
            dir,
            files: Mutex::default(),
            sandbox: OnceCell::new(),
            turn: Semaphore::new(1),
            waiting: Semaphore::new(MOST_WAITING),
        }))
    }

    pub async fn sandbox(&self) -> &Sandbox {
        self.0.sandbox.get_or_init(sandbox::probe).await
    }

    pub async fn view(&self) -> Result<View, Error> {
        Ok(View { sandbox: self.sandbox().await.clone(), folder: self.folder(), plugins: self.list()? })
    }

    fn list(&self) -> Result<Vec<Plugin>, Error> {
        let _one = self.lock();
        let Some(folder) = self.folder() else { return Ok(vec![]) };
        let allowed = self.allowed()?;
        let entries = match fs::read_dir(folder) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
            other => other.map_err(disk)?,
        };
        let names = entries.flatten().filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".py")?.to_owned()));
        let mut ids: Vec<String> = names.filter(|n| is_id(n)).collect();
        ids.sort();
        ids.truncate(MAX_PLUGINS);
        Ok(ids.into_iter().map(|id| self.plugin(id, &allowed)).collect())
    }

    fn plugin(&self, id: String, allowed: &BTreeMap<String, Allowed>) -> Plugin {
        let read = self.source(&id).and_then(|s| Ok((manifest(&s)?, hash(&s))));
        let Some((manifest, hash)) = read.ok().filter(|(m, _)| m.id == id) else {
            return Plugin { id, state: State::Unreadable, hash: None, manifest: None, allowed: vec![] };
        };
        let (state, rights) = match allowed.get(&id) {
            None => (State::Off, vec![]),
            Some(a) if a.hash == hash => (State::On, a.rights.clone()),
            Some(_) => (State::Changed, vec![]),
        };
        Plugin { id, state, hash: Some(hash), manifest: Some(manifest), allowed: rights }
    }

    /// What the user sees before turning it on.
    pub fn read(&self, id: &str) -> Result<String, Error> {
        let _one = self.lock();
        self.source(id)
    }

    /// Puts a file with the others, instead of one with the same id. It is off, also if the old one was on.
    pub fn add(&self, source: &str) -> Result<Plugin, Error> {
        if source.len() > MAX_SOURCE {
            return Err(Error::TooLarge);
        }
        let m = manifest(source)?;
        if self.list()?.iter().filter(|p| p.id != m.id).count() >= MAX_PLUGINS {
            return Err(Error::TooMany);
        }
        let _one = self.lock();
        let folder = self.folder().ok_or(Error::Disk)?;
        fs::create_dir_all(&folder).map_err(disk)?;
        self.change(|all| _ = all.remove(&m.id))?;
        write(&folder.join(format!("{}.py", m.id)), source.as_bytes()).map_err(disk)?;
        Ok(self.plugin(m.id, &self.allowed()?))
    }

    /// Only for the user. `seen` is the hash of the text that was shown.
    pub async fn turn_on(&self, id: &str, seen: &str, rights: Vec<Right>) -> Result<Plugin, Error> {
        if !matches!(self.sandbox().await, Sandbox::Ready { .. }) {
            return Err(Error::NoSandbox);
        }
        let _one = self.lock();
        let source = self.source(id)?;
        let m = manifest(&source)?;
        if hash(&source) != seen || m.id != id {
            return Err(Error::Changed);
        }
        if !rights.contains(&Right::Candles) || rights.iter().any(|r| !m.rights.contains(r)) {
            return Err(Error::Input);
        }
        self.change(|all| _ = all.insert(id.to_owned(), Allowed { hash: seen.to_owned(), rights }))?;
        Ok(self.plugin(id.to_owned(), &self.allowed()?))
    }

    pub fn turn_off(&self, id: &str) -> Result<(), Error> {
        let _one = self.lock();
        self.change(|all| _ = all.remove(id))
    }

    pub fn remove(&self, id: &str) -> Result<(), Error> {
        let _one = self.lock();
        let path = self.path(id)?;
        self.change(|all| _ = all.remove(id))?;
        fs::remove_file(path).map_err(|e| if e.kind() == ErrorKind::NotFound { Error::NotFound } else { Error::Disk })
    }

    /// Computes a plugin once, over all candles. Nothing of it stays.
    pub async fn run(&self, id: &str, work: Work) -> Result<Outcome, Error> {
        let count = work.bars.time.len();
        let b = &work.bars;
        let same = [&b.open, &b.high, &b.low, &b.close, &b.volume].iter().all(|l| l.len() == count);
        if !same || count > MAX_BARS || work.trades.len() > MAX_TRADES {
            return Err(Error::Input);
        }
        let _place = self.0.waiting.try_acquire().map_err(|_| Error::Busy)?;
        let _turn = self.0.turn.acquire().await.map_err(|_| Error::Busy)?;
        if !matches!(self.sandbox().await, Sandbox::Ready { .. }) {
            return Err(Error::NoSandbox);
        }
        let (source, rights, m) = {
            // The text that is checked is the one that runs, whatever happens to the file.
            let _one = self.lock();
            let source = self.source(id)?;
            let allowed = self.allowed()?.remove(id).ok_or(Error::Off)?;
            if allowed.hash != hash(&source) {
                return Err(Error::Changed);
            }
            let m = manifest(&source)?;
            (source, allowed.rights, m)
        };
        let trades = rights.contains(&Right::Trades).then_some(&work.trades);
        let input = json!({
            "source": source, "bars": work.bars, "inputs": inputs(&m, &work.inputs)?, "trades": trades,
            "symbol": work.symbol, "timeframe": work.timeframe, "digits": work.digits,
        });
        let (answer, notes) = sandbox::run(input.to_string().into_bytes(), LIMIT).await.map_err(|e| match e {
            Stopped::Start => Error::NoSandbox,
            Stopped::TooSlow => Error::TooSlow,
            Stopped::Broken => Error::Broken,
        })?;
        let told: Told = serde_json::from_slice(&answer).map_err(|_| Error::Answer)?;
        if let Some(message) = told.error {
            return Ok(Outcome::Failed { message: message.chars().take(500).collect(), line: told.line, notes });
        }
        let drawn = told.result.filter(|d| fits(d, count, &m)).ok_or(Error::Answer)?;
        Ok(Outcome::Drawn { drawn, notes })
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.0.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn folder(&self) -> Option<PathBuf> {
        Some(self.0.dir.as_ref()?.join("plugins"))
    }

    fn path(&self, id: &str) -> Result<PathBuf, Error> {
        let folder = self.folder().filter(|_| is_id(id)).ok_or(Error::NotFound)?;
        Ok(folder.join(format!("{id}.py")))
    }

    /// Only ordinary files, so that no link leads to something else.
    fn source(&self, id: &str) -> Result<String, Error> {
        let path = self.path(id)?;
        let kind = fs::symlink_metadata(&path).map_err(|_| Error::NotFound)?;
        if !kind.is_file() {
            return Err(Error::NotFound);
        }
        let mut text = String::new();
        let file = fs::File::open(path).map_err(disk)?;
        file.take(MAX_SOURCE as u64 + 1).read_to_string(&mut text).map_err(|_| Error::Manifest)?;
        if text.len() > MAX_SOURCE { Err(Error::TooLarge) } else { Ok(text) }
    }

    /// An unreadable file is an error each time and never written over.
    fn allowed(&self) -> Result<BTreeMap<String, Allowed>, Error> {
        let Some(dir) = &self.0.dir else { return Ok(BTreeMap::new()) };
        match fs::read(dir.join("plugins.json")) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(_) => Err(Error::Disk),
            Ok(raw) => serde_json::from_slice(&raw).map_err(|_| Error::Disk),
        }
    }

    fn change(&self, f: impl FnOnce(&mut BTreeMap<String, Allowed>)) -> Result<(), Error> {
        let dir = self.0.dir.as_ref().ok_or(Error::Disk)?;
        let mut all = self.allowed()?;
        f(&mut all);
        let text = serde_json::to_vec(&all).map_err(|_| Error::Disk)?;
        write(&dir.join("plugins.json"), &text).map_err(disk)
    }
}

/// Each input of the plugin, with its default where nothing is given. Nothing else gets through.
fn inputs(m: &Manifest, given: &Map<String, Value>) -> Result<Map<String, Value>, Error> {
    let one = |f: &Field| {
        let value = given.get(&f.key).unwrap_or(&f.default);
        let fine = match (&f.default, value) {
            (Value::Number(_), Value::Number(n)) => {
                n.as_f64().is_some_and(|n| f.min.is_none_or(|m| n >= m) && f.max.is_none_or(|m| n <= m))
            }
            (Value::Bool(_), Value::Bool(_)) => true,
            (Value::String(_), Value::String(s)) => s.chars().count() <= 200,
            _ => false,
        };
        if fine { Ok((f.key.clone(), value.clone())) } else { Err(Error::Input) }
    };
    m.inputs.iter().map(one).collect()
}

/// Whether the page can draw it. What comes from a plugin is not to be trusted.
fn fits(d: &Drawn, count: usize, m: &Manifest) -> bool {
    let color = |c: &Option<String>| {
        let hex = |c: &str| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit());
        c.as_deref().is_none_or(|c| c.is_ascii() && hex(c))
    };
    let number = |v: &Option<f64>| v.is_none_or(|v| v.is_finite() && v.abs() < 1e15);
    let cell = |c: &Cell| match c {
        Cell::Number(n) => number(&Some(*n)),
        Cell::Text(s) => short(s, 40),
    };
    let card = |c: &Card| {
        short(&c.says, 120)
            && c.rows.len() <= MAX_ROWS
            && c.rows.iter().all(|r| short(&r.label, 40) && cell(&r.value))
            && c.lines.len() <= MAX_LINES
            && c.lines.iter().all(|l| {
                short(&l.title, 40)
                    && color(&l.color)
                    && (2..=MAX_POINTS).contains(&l.values.len())
                    && l.values.iter().all(number)
            })
    };
    // Only what it said about itself, as the user saw that before.
    let said = (m.draws || (d.plots.is_empty() && d.levels.is_empty())) && (m.card || d.card.is_none());
    said && d.card.as_ref().is_none_or(card)
        && d.plots.len() <= MAX_PLOTS
        && d.levels.len() <= MAX_LEVELS
        && d.plots
            .iter()
            .all(|p| short(&p.title, 80) && color(&p.color) && p.values.len() == count && p.values.iter().all(number))
        && d.levels.iter().all(|l| short(&l.title, 80) && color(&l.color) && number(&Some(l.price)))
}

/// All or nothing, and only for the user.
fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    let new = path.with_extension("tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&new)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(new, path)
}

#[cfg(test)]
mod tests;
