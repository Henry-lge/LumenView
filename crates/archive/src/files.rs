//! Files in a folder, or in memory for a program that remembers nothing.

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) enum Files {
    Disk(PathBuf),
    /// By name, with `/` between the parts.
    Memory(Mutex<BTreeMap<String, Vec<u8>>>),
}

fn lock(all: &Mutex<BTreeMap<String, Vec<u8>>>) -> MutexGuard<'_, BTreeMap<String, Vec<u8>>> {
    all.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Only the user can look into it.
fn create_dir(dir: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

fn missing_is<T>(r: io::Result<T>, instead: T) -> io::Result<T> {
    match r {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(instead),
        r => r,
    }
}

impl Files {
    /// Empty if there is no such file.
    pub fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        match self {
            Self::Disk(root) => missing_is(fs::read(root.join(name)), vec![]),
            Self::Memory(all) => Ok(lock(all).get(name).cloned().unwrap_or_default()),
        }
    }

    pub fn append(&self, name: &str, raw: &[u8]) -> io::Result<()> {
        match self {
            Self::Disk(root) => {
                let path = root.join(name);
                create_dir(path.parent().expect("in a folder"))?;
                options().append(true).open(path)?.write_all(raw)
            }
            Self::Memory(all) => {
                lock(all).entry(name.into()).or_default().extend(raw);
                Ok(())
            }
        }
    }

    /// In one step: there is the old one or the new one.
    pub fn replace(&self, name: &str, raw: Vec<u8>) -> io::Result<()> {
        match self {
            Self::Disk(root) => {
                let path = root.join(name);
                create_dir(path.parent().expect("in a folder"))?;
                let new = path.with_extension("tmp");
                let mut file = options().write(true).truncate(true).open(&new)?;
                file.write_all(&raw)?;
                file.sync_all()?;
                fs::rename(new, path)
            }
            Self::Memory(all) => {
                lock(all).insert(name.into(), raw);
                Ok(())
            }
        }
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        match self {
            Self::Disk(root) => missing_is(fs::remove_file(root.join(name)), ()),
            Self::Memory(all) => {
                lock(all).remove(name);
                Ok(())
            }
        }
    }

    /// All files with their sizes, by name.
    pub fn list(&self) -> io::Result<BTreeMap<String, u64>> {
        fn walk(dir: &Path, name: &str, out: &mut BTreeMap<String, u64>) -> io::Result<()> {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let Ok(own) = entry.file_name().into_string() else { continue };
                let name = if name.is_empty() { own } else { format!("{name}/{own}") };
                // Links are not followed: what they lead to is not ours to delete.
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    walk(&entry.path(), &name, out)?;
                } else if kind.is_file() {
                    out.insert(name, entry.metadata()?.len());
                }
            }
            Ok(())
        }
        match self {
            Self::Disk(root) => {
                let mut out = BTreeMap::new();
                missing_is(walk(root, "", &mut out), ())?;
                Ok(out)
            }
            Self::Memory(all) => Ok(lock(all).iter().map(|(name, raw)| (name.clone(), raw.len() as u64)).collect()),
        }
    }
}

/// A name of the broker as the name of a folder, the same for everybody who
/// asks for it and different from all others.
pub(crate) fn folder(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        // Capitals as well: some systems do not tell them apart.
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_' {
            out.push(b.into());
        } else if b.is_ascii_uppercase() {
            out.extend(['+', b.to_ascii_lowercase().into()]);
        } else {
            out.push_str(&format!("%{b:02x}"));
        }
    }
    out
}

pub(crate) fn name(folder: &str) -> Option<String> {
    let (mut out, mut rest) = (Vec::new(), folder.bytes());
    while let Some(b) = rest.next() {
        out.push(match b {
            b'+' => rest.next()?.to_ascii_uppercase(),
            b'%' => {
                let hex = [rest.next()?, rest.next()?];
                u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?
            }
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_folders() {
        assert_eq!(folder("EURUSD.a"), "+e+u+r+u+s+d%2ea");
        for n in ["EURUSD", "eurusd", "#US10Y_H27", "../..", "Größe", "A+%b", "BTC/USD", "con"] {
            assert_eq!(name(&folder(n)).as_deref(), Some(n));
            assert!(!folder(n).contains(['/', '.', '\\']));
        }
        assert_eq!((name("%f"), name("+")), (None, None));
    }
}
