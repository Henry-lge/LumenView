//! What the program remembers between starts. The file has the same format as
//! that of the former Go version, so confirmed certificates stay confirmed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Deserializer, Serialize};

/// Never contains an account number or a password.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub server: String,
    pub symbol: String,
    pub timeframe: String,
    /// By server name in lower case.
    #[serde(deserialize_with = "null_as_empty")]
    pub watchlist: BTreeMap<String, Option<Vec<String>>>,
    /// All lists of the user interface with their groups and colours, by server as well. Kept unchecked: `watchlist` is
    /// the one that is shown and gets quotes.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub watchlists: BTreeMap<String, serde_json::Value>,
    /// Belongs to the user interface and is kept unchecked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pine: Option<serde_json::Value>,
    /// The accounts on which lines of orders that the user moved in the chart are sent at once. This was one choice for
    /// all accounts, called `withoutConfirmation`. That one is dropped, so that nobody trades real money with a choice
    /// made for a demo account.
    #[serde(rename = "confirmFreeAccounts", skip_serializing_if = "BTreeSet::is_empty")]
    pub without_confirmation: BTreeSet<String>,
    /// Overlays and the user's risk rules, kept unchecked as well.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis: Option<serde_json::Value>,
    /// Theme and colors, kept unchecked as well.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appearance: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Trusted {
    /// Confirmed by the user.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sha256: String,
    /// Had a publicly valid certificate for its address.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub public: bool,
}

/// For the list to choose from. Never with a password, and never printed: the
/// number says who the user is at the broker.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Remembered {
    pub server: String,
    pub login: u64,
}

const MOST_ACCOUNTS: usize = 20;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    settings: Settings,
    /// Only those that the user wanted to keep, the latest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    accounts: Vec<Remembered>,
    #[serde(deserialize_with = "null_as_empty")]
    trusted: BTreeMap<String, Trusted>,
}

fn null_as_empty<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Option::deserialize(d).map(Option::unwrap_or_default)
}

const LAYOUTS: &str = "layouts.json";

pub(crate) struct Store {
    /// `None`: memory only.
    path: Option<PathBuf>,
    /// Chart layouts of the user interface, kept unchecked. They are large and
    /// have a file of their own, so that nothing else depends on them.
    layouts: Mutex<Option<serde_json::Value>>,
    data: Mutex<File>,
}

pub(crate) fn server_key(server: &str) -> String {
    server.to_lowercase()
}

impl Store {
    pub fn open(dir: Option<&Path>) -> io::Result<Self> {
        let Some(dir) = dir else {
            return Ok(Self { path: None, layouts: Mutex::default(), data: Mutex::default() });
        };
        create_dir(dir)?;
        let path = dir.join("settings.json");
        let data = match fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw)
                .map_err(|e| io::Error::new(ErrorKind::InvalidData, format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == ErrorKind::NotFound => File::default(),
            Err(e) => return Err(e),
        };
        let layouts = open_layouts(&dir.join(LAYOUTS));
        Ok(Self { path: Some(path), layouts: Mutex::new(layouts), data: Mutex::new(data) })
    }

    pub fn settings(&self) -> Settings {
        self.data.lock().unwrap().settings.clone()
    }

    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> io::Result<()> {
        let mut data = self.data.lock().unwrap();
        let before = data.settings.clone();
        change(&mut data.settings);
        if data.settings == before { Ok(()) } else { self.save(&data) }
    }

    /// If it cannot be stored, the account asks again as far as this program goes.
    pub fn set_without_confirmation(&self, account: &str, without: bool) -> io::Result<()> {
        let ask = |s: &mut Settings| _ = s.without_confirmation.remove(account);
        let stored = match without {
            true => self.update(|s| _ = s.without_confirmation.insert(account.into())),
            false => self.update(ask),
        };
        // Or the next change of anything else would store what the user was told is off.
        if stored.is_err() {
            ask(&mut self.data.lock().unwrap().settings);
        }
        stored
    }

    pub fn layouts(&self) -> Option<serde_json::Value> {
        self.layouts.lock().unwrap().clone()
    }

    pub fn set_layouts(&self, value: Option<serde_json::Value>) -> io::Result<()> {
        let mut layouts = self.layouts.lock().unwrap();
        if let Some(path) = self.path.as_ref().map(|p| p.with_file_name(LAYOUTS)) {
            match &value {
                Some(v) => write(&path, &serde_json::to_vec(v)?)?,
                None => match fs::remove_file(path) {
                    Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                    _ => {}
                },
            }
        }
        *layouts = value;
        Ok(())
    }

    pub fn trusted(&self, server: &str) -> Trusted {
        self.data.lock().unwrap().trusted.get(&server_key(server)).cloned().unwrap_or_default()
    }

    pub fn trust(&self, server: &str, what: Trusted) -> io::Result<()> {
        let mut data = self.data.lock().unwrap();
        data.trusted.insert(server_key(server), what);
        self.save(&data)
    }

    pub fn accounts(&self) -> Vec<Remembered> {
        self.data.lock().unwrap().accounts.clone()
    }

    /// Changes nothing if it cannot be written.
    pub fn set_accounts(&self, change: impl FnOnce(&mut Vec<Remembered>)) -> io::Result<()> {
        let mut data = self.data.lock().unwrap();
        let before = data.accounts.clone();
        change(&mut data.accounts);
        data.accounts.truncate(MOST_ACCOUNTS);
        if data.accounts == before {
            return Ok(());
        }
        self.save(&data).inspect_err(|_| data.accounts = before)
    }

    fn save(&self, data: &File) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        write(path, &serde_json::to_vec_pretty(data)?)
    }
}

/// Only the user can look into it.
pub(crate) fn create_dir(dir: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Replaces the file in one step, only the user can read it.
fn write(path: &Path, content: &[u8]) -> io::Result<()> {
    let new = path.with_extension("json.tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&new)?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(new, path)
}

/// A damaged file only costs the layouts. It is set aside, not overwritten.
fn open_layouts(path: &Path) -> Option<serde_json::Value> {
    let read = fs::read(path).and_then(|raw| Ok(serde_json::from_slice(&raw)?));
    if read.as_ref().is_err_and(|e| e.kind() != ErrorKind::NotFound) {
        let _ = fs::rename(path, path.with_extension("damaged.json"));
    }
    read.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_file_of_the_go_version() {
        let dir = tempfile::tempdir().unwrap();
        let go = r#"{
  "settings": {"server": "Broker-Demo", "symbol": "EURUSD", "timeframe": "M5",
    "watchlist": {"broker-demo": ["EURUSD", "XAUUSD"], "other": null}},
  "trusted": {"broker-demo": {"sha256": "ab12"}, "public-demo": {"public": true}}
}"#;
        fs::write(dir.path().join("settings.json"), go).unwrap();
        let store = Store::open(Some(dir.path())).unwrap();
        assert_eq!(store.trusted("Broker-DEMO"), Trusted { sha256: "ab12".into(), public: false });
        assert!(store.trusted("public-demo").public);
        assert_eq!(store.trusted("unknown"), Trusted::default());
        store.update(|s| s.symbol = "GBPUSD".into()).unwrap();

        let text = fs::read_to_string(dir.path().join("settings.json")).unwrap();
        let (new, old): (serde_json::Value, serde_json::Value) =
            (serde_json::from_str(&text).unwrap(), serde_json::from_str(go).unwrap());
        assert_eq!(new["trusted"], old["trusted"]);
        assert_eq!(new["settings"]["watchlist"], old["settings"]["watchlist"]);
        assert_eq!(new["settings"]["symbol"], "GBPUSD");
    }

    #[test]
    fn accounts_are_kept_and_forgotten_one_by_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(Some(dir.path())).unwrap();
        let one = |login| Remembered { server: "Broker-Demo".into(), login };
        for i in 1..=25 {
            store.set_accounts(|all| all.insert(0, one(i))).unwrap();
        }
        store.set_accounts(|all| all.retain(|a| a.login != 24)).unwrap();
        let store = Store::open(Some(dir.path())).unwrap();
        assert_eq!(store.accounts().len(), MOST_ACCOUNTS - 1);
        assert!(store.accounts()[0] == one(25) && store.accounts()[1] == one(23));
        // The page gets the settings as a whole.
        assert!(!serde_json::to_string(&store.settings()).unwrap().contains("accounts"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.path().join("settings.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn every_account_asks_until_the_user_says_otherwise_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let open = || Store::open(Some(dir.path())).unwrap();
        let free = || open().settings().without_confirmation.into_iter().collect::<Vec<_>>();
        // The former choice for all accounts holds for none.
        fs::write(&file, r#"{"settings": {"symbol": "EURUSD", "withoutConfirmation": true}}"#).unwrap();
        assert_eq!((free(), open().settings().symbol), (vec![], "EURUSD".into()));

        open().set_without_confirmation("demo", true).unwrap();
        assert_eq!(free(), ["demo"]);
        assert!(!fs::read_to_string(&file).unwrap().contains("withoutConfirmation"));
        open().set_without_confirmation("real", true).unwrap();
        open().set_without_confirmation("demo", false).unwrap();
        assert_eq!(free(), ["real"]);
        open().set_without_confirmation("real", false).unwrap();
        assert_eq!(free(), [""; 0]);
    }

    #[test]
    fn what_cannot_be_stored_does_not_get_stored_later() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(Some(dir.path())).unwrap();
        // Nothing can be written while a folder has the name of the new file.
        let obstacle = dir.path().join("settings.json.tmp");
        fs::create_dir(&obstacle).unwrap();
        assert!(store.set_without_confirmation("a", true).is_err());
        fs::remove_dir(&obstacle).unwrap();
        store.update(|s| s.symbol = "GBPUSD".into()).unwrap();
        let settings = Store::open(Some(dir.path())).unwrap().settings();
        assert!(settings.symbol == "GBPUSD" && settings.without_confirmation.is_empty());
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("settings.json"), "{").unwrap();
        assert!(Store::open(Some(dir.path())).is_err());
    }

    #[test]
    fn damaged_layouts_cost_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Store::open(Some(dir.path())).unwrap();
        let layouts = serde_json::json!({"charts": [1, 2]});
        open().update(|s| s.symbol = "GBPUSD".into()).unwrap();
        open().set_layouts(Some(layouts.clone())).unwrap();
        assert_eq!(open().layouts(), Some(layouts));
        let settings = fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(!settings.contains("charts"));

        fs::write(dir.path().join(LAYOUTS), "{\"charts\": [1").unwrap();
        let store = open();
        assert_eq!((store.layouts(), store.settings().symbol.as_str()), (None, "GBPUSD"));
        assert_eq!(fs::read_to_string(dir.path().join("layouts.damaged.json")).unwrap(), "{\"charts\": [1");
        store.set_layouts(Some(1.into())).unwrap();
        store.set_layouts(None).unwrap();
        store.set_layouts(None).unwrap();
        assert!(open().layouts().is_none() && !dir.path().join(LAYOUTS).exists());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_reads_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("lumenview");
        Store::open(Some(&sub)).unwrap().trust("x", Trusted::default()).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&sub), mode(&sub.join("settings.json"))), (0o700, 0o600));
    }
}
