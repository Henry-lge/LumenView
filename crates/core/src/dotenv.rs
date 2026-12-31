//! Login data from the environment and from `.env`. Messages never contain
//! anything of the file but line numbers.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use zeroize::{Zeroize, Zeroizing};

use crate::config_dir;

pub const FILE: &str = ".env";
const SERVER: &str = "MT5_SERVER";
const LOGIN: &str = "MT5_LOGIN";
const PASSWORD: &str = "MT5_PASSWORD";

/// What was found. Anything can be missing.
#[derive(Default)]
pub struct EnvLogin {
    pub server: Option<String>,
    pub login: Option<u64>,
    pub password: Option<Zeroizing<String>>,
    /// Others on this computer can read the file.
    pub open_permissions: bool,
}

impl EnvLogin {
    /// Reads the environment and the first `.env` there is: in the current
    /// folder, else in that of the settings, where a program started from the
    /// menu finds it.
    pub fn load() -> Result<Self, String> {
        let files = [Some(FILE.into()), config_dir().map(|d| d.join(FILE))];
        Self::from(&first(files.into_iter().flatten()).unwrap_or_else(|| FILE.into()), |name| std::env::var(name).ok())
    }

    /// Variables win over the file.
    pub fn from(file: &Path, var: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let mut found = Self::default();
        let mut values = [None, None, None];
        match fs::read(file) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(format!("{FILE} cannot be read")),
            Ok(mut raw) => {
                found.open_permissions = open_permissions(file);
                let parsed = std::str::from_utf8(&raw)
                    .map_err(|_| format!("{FILE} is not text"))
                    .and_then(|t| parse(t, FILE, [SERVER, LOGIN, PASSWORD]));
                raw.zeroize();
                values = parsed?;
            }
        }
        for (value, name) in values.iter_mut().zip([SERVER, LOGIN, PASSWORD]) {
            if let Some(v) = var(name).filter(|v| !v.is_empty()) {
                *value = Some(Zeroizing::new(v));
            }
        }
        let [server, login, password] = values.map(|v| v.filter(|v| !v.is_empty()));
        found.server = server.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        found.password = password;
        if let Some(login) = login {
            let number = login.trim().parse().ok().filter(|n| *n != 0);
            found.login = Some(number.ok_or_else(|| format!("{LOGIN} is not an account number"))?);
        }
        Ok(found)
    }

    pub fn is_complete(&self) -> bool {
        self.server.is_some() && self.login.is_some() && self.password.is_some()
    }
}

/// The first file that exists, readable or not. Two are never mixed.
pub(crate) fn first(files: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    files.into_iter().find(|f| f.symlink_metadata().is_ok())
}

#[cfg(unix)]
fn open_permissions(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(file).is_ok_and(|m| m.permissions().mode() & 0o077 != 0)
}

#[cfg(not(unix))]
fn open_permissions(_: &Path) -> bool {
    false
}

pub(crate) type Values = [Option<Zeroizing<String>>; 3];

/// The values of these names. Messages contain `file` and the line, nothing else.
pub(crate) fn parse(text: &str, file: &str, names: [&str; 3]) -> Result<Values, String> {
    let mut values = Values::default();
    for (n, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let (name, value) =
            line.split_once('=').ok_or_else(|| format!("{file}, line {}: NAME=VALUE is expected", n + 1))?;
        let value = value.trim();
        let quoted = ['"', '\''].iter().find_map(|&q| value.strip_prefix(q)?.strip_suffix(q));
        if let Some(i) = names.iter().position(|k| *k == name.trim()) {
            values[i] = Some(Zeroizing::new(quoted.unwrap_or(value).to_owned()));
        }
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str, vars: &[(&str, &str)]) -> Result<EnvLogin, String> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        fs::write(&file, text).unwrap();
        EnvLogin::from(&file, |n| vars.iter().find(|v| v.0 == n).map(|v| v.1.to_owned()))
    }

    #[test]
    fn reads_values_and_prefers_variables() {
        let text = "# x\n\nexport MT5_SERVER = \"Broker Demo\"\r\nMT5_LOGIN=42\nMT5_PASSWORD='a=b #c'\nOTHER=1\n";
        let e = load(text, &[("MT5_LOGIN", "7"), ("MT5_SERVER", "")]).unwrap();
        assert_eq!((e.server.as_deref(), e.login), (Some("Broker Demo"), Some(7)));
        assert_eq!(e.password.as_ref().unwrap().as_str(), "a=b #c");
        assert!(e.is_complete());
    }

    #[test]
    fn missing_values_and_files() {
        let e = load("MT5_SERVER=Broker-Demo\nMT5_PASSWORD=\n", &[]).unwrap();
        assert_eq!((e.server.as_deref(), e.login, e.password.is_none()), (Some("Broker-Demo"), None, true));
        assert!(!e.is_complete());
        let e = EnvLogin::from(Path::new("/nowhere/.env"), |_| None).unwrap();
        assert!(!e.is_complete() && !e.open_permissions);
    }

    #[test]
    fn only_the_first_file_counts() {
        let dir = tempfile::tempdir().unwrap();
        let [here, settings] = ["here", "settings"].map(|d| dir.path().join(d));
        let load = || EnvLogin::from(&first([here.clone(), settings.clone()]).unwrap_or_default(), |_| None).unwrap();
        assert!(load().server.is_none());
        fs::write(&settings, "MT5_SERVER=B\nMT5_LOGIN=2\nMT5_PASSWORD=b\n").unwrap();
        assert_eq!((load().server.as_deref(), load().is_complete()), (Some("B"), true));
        fs::write(&here, "MT5_SERVER=A\n").unwrap();
        assert_eq!((load().server.as_deref(), load().login), (Some("A"), None));
    }

    #[test]
    fn errors_name_no_values() {
        for text in ["MT5_SERVER=x\nsecret", "MT5_LOGIN=secret"] {
            let e = load(text, &[]).err().unwrap();
            assert!(!e.contains("secret"), "{e}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn notices_open_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        fs::write(&file, "").unwrap();
        for (mode, open) in [(0o600, false), (0o400, false), (0o640, true), (0o644, true)] {
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(EnvLogin::from(&file, |_| None).unwrap().open_permissions, open);
        }
    }
}
