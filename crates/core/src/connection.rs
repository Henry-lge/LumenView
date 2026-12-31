//! The connection parameters of the MT5 protocol. LumenView does not contain
//! them, the user provides them in a file. Messages never contain a value.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use zeroize::Zeroize;

use crate::dotenv::{first, parse};
use crate::mt5::{self, Directory, DirectoryIdentity, Key};
use crate::{Error, Result, config_dir};

/// Its template in the repository is `connection.conf.example`.
pub const FILE: &str = "connection.conf";
const NAMES: [&str; 3] = ["MT5_CONNECTION_KEY", "MT5_DIRECTORY_KEY", "MT5_USER_AGENT"];

/// All of them, in a usable form.
#[derive(Clone, PartialEq, Eq)]
pub struct Connection {
    key: Key,
    directory_key: Key,
    user_agent: String,
}

impl Connection {
    /// Reads the first file there is: in the current folder, else in that of the
    /// settings.
    pub fn load() -> Result<Self> {
        let files = [Some(FILE.into()), config_dir().map(|d| d.join(FILE))];
        Self::from(&first(files.into_iter().flatten()).unwrap_or_else(|| FILE.into()))
    }

    pub fn from(file: &Path) -> Result<Self> {
        let mut raw = fs::read(file).map_err(|e| {
            if e.kind() == ErrorKind::NotFound {
                let place = config_dir().map_or_else(|| PathBuf::from(FILE), |d| d.join(FILE));
                setup(format!("there is no {FILE}. Copy {FILE}.example to {} and fill it in", place.display()))
            } else {
                setup(format!("{FILE} cannot be read"))
            }
        })?;
        let parsed =
            std::str::from_utf8(&raw).map_err(|_| format!("{FILE} is not text")).and_then(|t| parse(t, FILE, NAMES));
        raw.zeroize();
        let values = parsed.map_err(setup)?.map(|v| v.filter(|v| !v.trim().is_empty()));
        let missing: Vec<&str> = NAMES.into_iter().zip(&values).filter(|(_, v)| v.is_none()).map(|(n, _)| n).collect();
        let [Some(key), Some(directory_key), Some(user_agent)] = values else {
            return Err(setup(format!("{} without a value in {FILE}", missing.join(", "))));
        };
        let read = |name, text: &str| {
            Key::from_hex(text).ok_or_else(|| setup(format!("{name} in {FILE} is not 64 hexadecimal digits")))
        };
        if !user_agent.bytes().all(|b| matches!(b, b' '..=b'~')) {
            return Err(setup(format!("{} in {FILE} has characters that cannot be sent", NAMES[2])));
        }
        Ok(Self {
            key: read(NAMES[0], &key)?,
            directory_key: read(NAMES[1], &directory_key)?,
            user_agent: user_agent.to_string(),
        })
    }

    /// Key of the first exchange with a server.
    pub fn key(&self) -> Key {
        self.key.clone()
    }

    /// The public directory of servers.
    pub fn directory(&self) -> mt5::Result<Directory> {
        Directory::new(DirectoryIdentity { key: self.directory_key.clone(), user_agent: self.user_agent.clone() })
    }
}

fn setup(reason: String) -> Error {
    Error::Setup(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191A1B1C1D1E1F";

    fn read(text: &str) -> std::result::Result<Connection, String> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        fs::write(&file, text).unwrap();
        Connection::from(&file).map_err(|e| {
            assert_eq!(e.code(), "setup");
            e.to_string()
        })
    }

    #[test]
    fn reads_all_three() {
        let agent = "Invented Client/1.0 (System 1.0; x=1) #2";
        let c =
            read(&format!("# x\nMT5_CONNECTION_KEY={KEY}\r\nMT5_DIRECTORY_KEY = \"{KEY}\"\nMT5_USER_AGENT={agent}\n"));
        let c = c.unwrap();
        assert!(c.key == Key::new(std::array::from_fn(|at| at as u8)) && c.directory_key == c.key);
        assert_eq!(c.user_agent, agent);
        c.directory().unwrap();
    }

    #[test]
    fn says_what_is_wrong_without_a_value() {
        let e = Connection::from(Path::new("/nowhere/connection.conf")).err().unwrap().to_string();
        assert!(e.contains("connection.conf.example"), "{e}");
        let e = read(&format!("MT5_CONNECTION_KEY={KEY}\nMT5_USER_AGENT= \n")).err().unwrap();
        assert!(e.contains("MT5_DIRECTORY_KEY, MT5_USER_AGENT without") && !e.contains("MT5_CONNECTION_KEY"), "{e}");
        let all = |key: &str, agent: &str| {
            read(&format!("MT5_CONNECTION_KEY={KEY}\nMT5_DIRECTORY_KEY={key}\nMT5_USER_AGENT={agent}\n")).err().unwrap()
        };
        for e in [all("secret", "x"), all(KEY, "secret\u{e9}"), read("secret").err().unwrap()] {
            assert!(!e.contains("secret") && !e.contains(KEY), "{e}");
        }
    }

    /// Filled in, it would get into the repository.
    #[test]
    fn the_template_is_empty() {
        let e = read(include_str!("../../../connection.conf.example")).err().unwrap();
        assert!(NAMES.iter().all(|n| e.contains(n)), "{e}");
    }
}
