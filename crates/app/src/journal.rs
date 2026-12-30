//! What the user writes about finished trades, with pictures of the chart.
//!
//! `journal.json` holds the notes by account and position, `journal/` one
//! file per picture. Only for this computer, nothing of it goes anywhere.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

const MAX_NOTE: usize = 40_000;
const MAX_TAGS: usize = 40;
const MAX_TAG: usize = 40;
/// A picture as the page sends it.
const BEGIN: &str = "data:image/jpeg;base64,";

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Entry {
    pub note: String,
    pub picture: bool,
    /// Codes of the page for what the trade was like when it was opened.
    pub tags: Vec<String>,
    /// The user's own.
    pub own: Vec<String>,
    /// Codes that the user took away.
    pub hidden: Vec<String>,
}

/// Only what is there replaces something.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Tags {
    pub tags: Option<Vec<String>>,
    pub own: Option<Vec<String>>,
    pub hidden: Option<Vec<String>>,
}

type Entries = BTreeMap<String, Entry>;

pub(crate) struct Journal {
    /// `None`: only in memory.
    dir: Option<PathBuf>,
    /// Pictures by account and position, if there is no folder.
    loose: Mutex<BTreeMap<(String, String), String>>,
    /// Read when it is first needed.
    all: Mutex<Option<BTreeMap<String, Entries>>>,
}

fn invalid() -> io::Error {
    ErrorKind::InvalidInput.into()
}

/// Both become names of files.
fn checked<'a>(account: &'a str, position: &'a str) -> io::Result<(&'a str, &'a str)> {
    let fine =
        |s: &str| (1..=80).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if fine(account) && fine(position) { Ok((account, position)) } else { Err(invalid()) }
}

impl Journal {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self { dir, loose: Mutex::default(), all: Mutex::default() }
    }

    pub fn entries(&self, account: &str) -> io::Result<Entries> {
        self.with(|all| Ok(all.get(account).cloned().unwrap_or_default()))
    }

    pub fn set_note(&self, account: &str, position: &str, note: String) -> io::Result<()> {
        let (account, position) = checked(account, position)?;
        if note.len() > MAX_NOTE {
            return Err(invalid());
        }
        self.change(account, position, |e| e.note = note)
    }

    pub fn set_tags(&self, account: &str, position: &str, new: Tags) -> io::Result<()> {
        let (account, position) = checked(account, position)?;
        let code = |t: &String| t.len() <= MAX_TAG && t.bytes().all(|b| b.is_ascii_alphanumeric());
        let text = |t: &String| t.chars().count() <= MAX_TAG && !t.chars().any(char::is_control);
        let fine = |list: &Option<Vec<String>>, each: &dyn Fn(&String) -> bool| {
            list.as_ref().is_none_or(|l| l.len() <= MAX_TAGS && l.iter().all(|t| !t.is_empty() && each(t)))
        };
        if !fine(&new.tags, &code) || !fine(&new.own, &text) || !fine(&new.hidden, &code) {
            return Err(invalid());
        }
        self.change(account, position, |e| {
            for (old, new) in [(&mut e.tags, new.tags), (&mut e.own, new.own), (&mut e.hidden, new.hidden)] {
                if let Some(new) = new {
                    *old = new;
                }
            }
        })
    }

    /// `None` removes it.
    pub fn set_picture(&self, account: &str, position: &str, picture: Option<&str>) -> io::Result<()> {
        let (account, position) = checked(account, position)?;
        let key = || (account.to_owned(), position.to_owned());
        let path = self.picture_path(account, position);
        let Some(picture) = picture else {
            self.change(account, position, |e| e.picture = false)?;
            self.loose().remove(&key());
            return match path.map(fs::remove_file) {
                Some(Err(e)) if e.kind() != ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        };
        let data = picture.strip_prefix(BEGIN).ok_or_else(invalid)?;
        if data.is_empty() || !data.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')) {
            return Err(invalid());
        }
        if let Some(path) = path {
            fs::create_dir_all(path.parent().ok_or_else(invalid)?)?;
            write(&path, picture.as_bytes())?;
        } else {
            self.loose().insert(key(), picture.to_owned());
        }
        self.change(account, position, |e| e.picture = true)
    }

    pub fn picture(&self, account: &str, position: &str) -> io::Result<String> {
        let (account, position) = checked(account, position)?;
        match self.picture_path(account, position) {
            Some(path) => fs::read_to_string(path),
            None => {
                self.loose().get(&(account.to_owned(), position.to_owned())).cloned().ok_or(ErrorKind::NotFound.into())
            }
        }
    }

    fn picture_path(&self, account: &str, position: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join("journal").join(format!("{account}-{position}.jpeg.txt")))
    }

    fn loose(&self) -> MutexGuard<'_, BTreeMap<(String, String), String>> {
        self.loose.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, account: &str, position: &str, f: impl FnOnce(&mut Entry)) -> io::Result<()> {
        self.with(|all| {
            let mut next = all.clone();
            let entries = next.entry(account.to_owned()).or_default();
            let entry = entries.entry(position.to_owned()).or_default();
            f(entry);
            if *entry == Entry::default() {
                entries.remove(position);
            }
            if let Some(dir) = &self.dir {
                write(&dir.join("journal.json"), &serde_json::to_vec(&next)?)?;
            }
            *all = next;
            Ok(())
        })
    }

    /// An unreadable file is an error each time and never written over.
    fn with<T>(&self, f: impl FnOnce(&mut BTreeMap<String, Entries>) -> io::Result<T>) -> io::Result<T> {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        if all.is_none() {
            let read = self.dir.as_ref().map(|d| fs::read(d.join("journal.json")));
            *all = Some(match read {
                None => BTreeMap::new(),
                Some(Err(e)) if e.kind() == ErrorKind::NotFound => BTreeMap::new(),
                Some(Err(e)) => return Err(e),
                Some(Ok(raw)) => serde_json::from_slice(&raw)?,
            });
        }
        f(all.get_or_insert_default())
    }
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
mod tests {
    use super::*;

    #[test]
    fn notes_and_pictures_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Journal::new(Some(dir.path().to_owned()));
        let picture = format!("{BEGIN}/9j/4AAQ==");
        open().set_note("a", "7", "Too early".into()).unwrap();
        open().set_picture("a", "7", Some(&picture)).unwrap();
        let j = open();
        assert_eq!(j.entries("a").unwrap()["7"], Entry { note: "Too early".into(), picture: true, ..Entry::default() });
        assert_eq!(j.entries("b").unwrap(), Entries::new());
        assert_eq!(j.picture("a", "7").unwrap(), picture);
        j.set_picture("a", "7", None).unwrap();
        j.set_note("a", "7", String::new()).unwrap();
        assert_eq!(open().entries("a").unwrap(), Entries::new());
        assert_eq!(j.picture("a", "7").unwrap_err().kind(), ErrorKind::NotFound);
    }

    #[test]
    fn tags_are_codes_and_files_without_them_still_open() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("journal.json"), r#"{"a":{"7":{"note":"x","picture":false}}}"#).unwrap();
        let open = || Journal::new(Some(dir.path().to_owned()));
        let tags = |t: &[&str]| Some(t.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>());
        open().set_tags("a", "7", Tags { tags: tags(&["withTrend", "news"]), ..Tags::default() }).unwrap();
        open().set_tags("a", "7", Tags { own: tags(&["Early in"]), hidden: tags(&["news"]), tags: None }).unwrap();
        let entry = &open().entries("a").unwrap()["7"];
        assert_eq!((entry.note.as_str(), entry.tags.join(" ")), ("x", "withTrend news".to_owned()));
        assert_eq!((&entry.own, &entry.hidden), (&vec!["Early in".to_owned()], &vec!["news".to_owned()]));
        for bad in [tags(&["<b>"]), tags(&[""]), tags(&[&"x".repeat(41)]), tags(&["x"; 41])] {
            let bad = Tags { tags: bad, ..Tags::default() };
            assert_eq!(open().set_tags("a", "7", bad).unwrap_err().kind(), ErrorKind::InvalidInput);
        }
        assert!(open().set_tags("a", "7", Tags { own: tags(&["a\nb"]), ..Tags::default() }).is_err());
    }

    #[test]
    fn without_a_folder_it_is_kept_in_memory() {
        let j = Journal::new(None);
        let picture = format!("{BEGIN}/9j/4AAQ==");
        j.set_picture("a", "7", Some(&picture)).unwrap();
        assert_eq!(j.picture("a", "7").unwrap(), picture);
        j.set_picture("a", "7", None).unwrap();
        assert_eq!(j.picture("a", "7").unwrap_err().kind(), ErrorKind::NotFound);
    }

    #[test]
    fn nothing_leaves_the_folder_and_nothing_but_pictures_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let j = Journal::new(Some(dir.path().to_owned()));
        for (a, p) in [("..", "7"), ("a", "../7"), ("a/b", "7"), ("", "7"), ("a", "")] {
            assert_eq!(j.set_note(a, p, "x".into()).unwrap_err().kind(), ErrorKind::InvalidInput);
            assert_eq!(j.picture(a, p).unwrap_err().kind(), ErrorKind::InvalidInput);
        }
        for bad in ["", "data:text/html;base64,PGI+", "data:image/jpeg;base64,", "data:image/jpeg;base64,a\" onload=\""]
        {
            assert!(j.set_picture("a", "7", Some(bad)).is_err(), "{bad}");
        }
        assert!(j.set_note("a", "7", "x".repeat(MAX_NOTE + 1)).is_err());
    }

    #[test]
    fn a_damaged_file_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.json");
        fs::write(&path, "{").unwrap();
        let j = Journal::new(Some(dir.path().to_owned()));
        assert!(j.entries("a").is_err());
        assert!(j.set_note("a", "7", "x".into()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{");
    }
}
