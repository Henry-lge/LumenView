//! Every order that was ever sent, written down before it leaves. That way the
//! same id is never sent twice, not even after a crash.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;
use std::sync::Mutex;

use lumenview_api::{OrderRequest, OrderResult, OrderStatus};
use serde::{Deserialize, Serialize};

const FILE: &str = "orders.jsonl";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    pub request: OrderRequest,
    /// Begins the comment of the order, to find it again.
    pub tag: String,
    /// What was sent, after rounding.
    pub lots: f64,
    /// Unix milliseconds.
    pub at: i64,
    /// `None`: not known, perhaps executed.
    #[serde(default)]
    pub result: Option<OrderResult>,
    /// It is being sent right now, so its result is still to come.
    #[serde(skip)]
    pub sending: bool,
    /// The server reported it as executed, but has not listed its position yet.
    #[serde(skip)]
    pub awaited: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Line {
    Sending {
        account: String,
        entry: Box<Entry>,
    },
    Result {
        account: String,
        result: OrderResult,
        /// See [`Entry::awaited`].
        #[serde(default)]
        awaited: bool,
    },
    /// It turned out that nothing was sent. The id is free again.
    NotSent {
        account: String,
        id: String,
    },
}

type Entries = HashMap<(String, String), Entry>;

pub(crate) struct Journal(Mutex<(Entries, Option<File>)>);

pub(crate) enum Begin {
    /// Written down, to be sent now.
    New,
    /// Not written down: the fate of an earlier order is not known.
    Unclear,
    /// Sent before.
    Known(Box<Entry>),
}

impl Entry {
    pub fn is_unclear(&self) -> bool {
        self.result.is_none() && !self.sending
    }

    pub fn result(&self) -> OrderResult {
        self.result.clone().unwrap_or_else(|| OrderResult {
            client_order_id: Some(self.request.client_order_id.clone()),
            status: OrderStatus::Unknown,
            ticket: None,
            price: None,
            volume: None,
            retcode: None,
            message: "perhaps executed, no result yet".into(),
        })
    }
}

fn apply(entries: &mut Entries, line: Line) {
    match line {
        Line::Sending { account, entry } => {
            entries.insert((account, entry.request.client_order_id.clone()), *entry);
        }
        Line::Result { account, result, awaited } => {
            let id = result.client_order_id.clone().unwrap_or_default();
            if let Some(e) = entries.get_mut(&(account, id)) {
                (e.result, e.sending, e.awaited) = (Some(result), false, awaited);
            }
        }
        Line::NotSent { account, id } => drop(entries.remove(&(account, id))),
    }
}

impl Journal {
    /// `None`: memory only.
    pub fn open(dir: Option<&Path>) -> io::Result<Self> {
        let Some(dir) = dir else { return Ok(Self(Mutex::default())) };
        let path = dir.join(FILE);
        let mut options = OpenOptions::new();
        options.read(true).append(true).create(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&path)?;
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        let mut entries = Entries::new();
        let mut lines = text.split('\n');
        // What follows the last line break was cut off while writing. An order
        // is only sent after its line is complete.
        let rest = lines.next_back().unwrap_or_default();
        for (i, line) in lines.enumerate().filter(|(_, l)| !l.is_empty()) {
            let line = serde_json::from_str(line).map_err(|e| {
                io::Error::new(ErrorKind::InvalidData, format!("{} Zeile {}: {e}", path.display(), i + 1))
            })?;
            apply(&mut entries, line);
        }
        if !rest.is_empty() {
            // Begin a new line. The cut-off one must not stop the next start.
            let keep = text.len() - rest.len();
            file.set_len(keep as u64)?;
        }
        Ok(Self(Mutex::new((entries, Some(file)))))
    }

    fn write(file: &mut Option<File>, line: &Line) -> io::Result<()> {
        let Some(file) = file else { return Ok(()) };
        let mut text = serde_json::to_vec(line)?;
        text.push(b'\n');
        let before = file.metadata()?.len();
        let written = file.write_all(&text).and_then(|()| file.sync_data());
        if written.is_err() {
            let _ = file.set_len(before);
        }
        written
    }

    /// Looks the id up, makes sure that no earlier order is unclear, and writes
    /// the order down, in one step.
    pub fn begin(&self, account: &str, entry: Entry) -> io::Result<Begin> {
        let mut inner = self.0.lock().unwrap();
        let (entries, file) = &mut *inner;
        if let Some(known) = entries.get(&(account.into(), entry.request.client_order_id.clone())) {
            return Ok(Begin::Known(Box::new(known.clone())));
        }
        if entries.iter().any(|((a, _), e)| a == account && e.is_unclear()) {
            return Ok(Begin::Unclear);
        }
        let line = Line::Sending { account: account.into(), entry: Box::new(entry) };
        Self::write(file, &line)?;
        apply(entries, line);
        Ok(Begin::New)
    }

    pub fn get(&self, account: &str, id: &str) -> Option<Entry> {
        self.0.lock().unwrap().0.get(&(account.into(), id.into())).cloned()
    }

    /// Its answer is overdue, or nobody waits for it any more.
    pub fn not_sending(&self, account: &str, id: &str) {
        if let Some(e) = self.0.lock().unwrap().0.get_mut(&(account.into(), id.into())) {
            e.sending = false;
        }
    }

    /// Orders whose fate is not known, oldest first.
    pub fn unclear(&self, account: &str) -> Vec<Entry> {
        self.of(account, Entry::is_unclear)
    }

    /// Orders that are on their way right now.
    pub fn under_way(&self, account: &str) -> Vec<Entry> {
        self.of(account, |e| e.sending)
    }

    /// Orders whose position was not listed yet, oldest first.
    pub fn awaited(&self, account: &str) -> Vec<Entry> {
        self.of(account, |e| e.awaited)
    }

    fn of(&self, account: &str, which: impl Fn(&Entry) -> bool) -> Vec<Entry> {
        let inner = self.0.lock().unwrap();
        let mut open: Vec<_> =
            inner.0.iter().filter(|((a, _), e)| a == account && which(e)).map(|(_, e)| e.clone()).collect();
        open.sort_by_key(|e| e.at);
        open
    }

    /// If it cannot be written, the next start finds the order without result
    /// and looks for it again. With `awaited` it looks for the position.
    pub fn finish(&self, account: &str, result: &OrderResult, awaited: bool) {
        self.note(Line::Result { account: account.into(), result: result.clone(), awaited });
    }

    /// The position was listed or closed, or the user has looked.
    pub fn not_awaited(&self, account: &str, id: &str) {
        if let Some(Entry { result: Some(result), awaited: true, .. }) = self.get(account, id) {
            self.finish(account, &result, false);
        }
    }

    pub fn not_sent(&self, account: &str, id: &str) {
        self.note(Line::NotSent { account: account.into(), id: id.into() });
    }

    fn note(&self, line: Line) {
        let mut inner = self.0.lock().unwrap();
        let (entries, file) = &mut *inner;
        let _ = Self::write(file, &line);
        apply(entries, line);
    }
}

#[cfg(test)]
mod tests {
    use lumenview_api::{OrderKind, Side};

    use super::*;

    fn entry(id: &str) -> Entry {
        let request = OrderRequest {
            client_order_id: id.into(),
            symbol: "EURUSD".into(),
            side: Side::Buy,
            kind: OrderKind::Market,
            volume: 0.01,
            price: None,
            stop_limit_price: None,
            sl: None,
            tp: None,
            max_deviation_points: None,
            comment: None,
        };
        Entry { request, tag: format!("tag-{id}"), lots: 0.01, at: 1, result: None, sending: true, awaited: false }
    }

    fn is_new(j: &Journal, account: &str, id: &str) -> bool {
        matches!(j.begin(account, entry(id)).unwrap(), Begin::New)
    }

    #[test]
    fn an_id_is_new_only_once_even_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let j = Journal::open(Some(dir.path())).unwrap();
        assert!(is_new(&j, "a", "1") && !is_new(&j, "a", "1") && is_new(&j, "b", "1") && is_new(&j, "a", "2"));
        let done = OrderResult { status: OrderStatus::Filled, ticket: Some("7".into()), ..entry("1").result() };
        j.finish("a", &done, false);
        assert!(is_new(&j, "a", "3"));
        j.not_sent("a", "3");
        assert!(j.unclear("a").is_empty(), "it is on its way");
        j.not_sending("a", "2");
        assert_eq!(j.unclear("a").len(), 1);
        assert!(matches!(j.begin("a", entry("4")).unwrap(), Begin::Unclear) && j.get("a", "4").is_none());
        assert!(is_new(&j, "b", "2"), "another account");
        j.finish("a", &done, true);
        drop(j);

        let j = Journal::open(Some(dir.path())).unwrap();
        assert_eq!(j.get("a", "1").unwrap().result(), done);
        assert_eq!(j.get("a", "2").unwrap().result().status, OrderStatus::Unknown);
        assert_eq!(j.unclear("a"), [Entry { sending: false, ..entry("2") }]);
        assert_eq!(j.awaited("a")[0].result, Some(done));
        assert!(!is_new(&j, "a", "2") && matches!(j.begin("a", entry("3")).unwrap(), Begin::Unclear));
        j.not_awaited("a", "1");
        j.finish("a", &entry("2").result(), false);
        assert!(j.awaited("a").is_empty() && is_new(&j, "a", "3"));
    }

    #[test]
    fn a_cut_off_line_is_dropped_and_a_damaged_one_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        assert!(is_new(&Journal::open(Some(dir.path())).unwrap(), "a", "1"));
        let good = std::fs::read(&path).unwrap();
        std::fs::write(&path, [&good[..], &good[..20]].concat()).unwrap();
        let j = Journal::open(Some(dir.path())).unwrap();
        assert!(!is_new(&j, "a", "1") && is_new(&j, "b", "2"));
        drop(j);
        assert!(!is_new(&Journal::open(Some(dir.path())).unwrap(), "b", "2"));
        std::fs::write(&path, [&good[..20], b"\n", &good[..]].concat()).unwrap();
        assert!(Journal::open(Some(dir.path())).is_err());
    }
}
