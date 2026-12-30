//! Where the program keeps its settings.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const NAME: &str = "lumenview";
/// What the program was called before.
const OLD: &str = "tradingui";

/// The folder of the settings, which may not exist yet. Asking changes nothing.
pub fn config_dir() -> Option<PathBuf> {
    Some(find(&dirs::config_dir()?))
}

/// The same for the start of the program: a folder from before it got its name
/// is moved first. Whatever asks for the folder before that may get the old one.
pub fn move_config_dir() -> Option<PathBuf> {
    Some(take_over(&dirs::config_dir()?))
}

fn find(parent: &Path) -> PathBuf {
    let [new, old] = [NAME, OLD].map(|n| parent.join(n));
    if new.symlink_metadata().is_err() && old.is_dir() { old } else { new }
}

/// If the old folder cannot be moved, it stays in use: with an empty one the
/// accounts would get new names, and nothing kept for them would be found.
fn take_over(parent: &Path) -> PathBuf {
    let [new, old] = [NAME, OLD].map(|n| parent.join(n));
    if find(parent) == old && adopt(&old, &new).is_err() {
        // Another start of the program may be moving it right now. Between its
        // two steps the old folder is missing for a moment.
        std::thread::sleep(Duration::from_millis(200));
    }
    find(parent)
}

/// Moves the folder in one step.
fn adopt(old: &Path, new: &Path) -> io::Result<()> {
    // Fails while the program runs under its old name. Then the old folder
    // stays, and `App::new` finds the same lock and says so.
    let lock = File::options().write(true).create(true).truncate(false).open(old.join("lock"))?;
    lock.try_lock()?;
    // Windows moves no folder with an open file in it.
    #[cfg(windows)]
    drop(lock);
    fs::rename(old, new)?;
    // Older builds go on with the same settings and the same lock. Without
    // the link only they would start empty.
    #[cfg(unix)]
    let _ = std::os::unix::fs::symlink(NAME, old);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, Error, Options, Settings};

    fn open(dir: &Path) -> crate::Result<App> {
        App::new(Options { config_dir: Some(dir.into()), ..Options::default() })
    }

    /// A folder as the program left it under its old name.
    fn old(parent: &Path) -> PathBuf {
        let old = parent.join(OLD);
        drop(open(&old).unwrap());
        let settings = Settings { symbol: "XAUUSD".into(), ..Settings::default() };
        let raw = serde_json::json!({ "settings": settings, "accounts": [{ "server": "Broker-Demo", "login": 1234 }] });
        fs::write(old.join("settings.json"), raw.to_string()).unwrap();
        fs::write(old.join("mcp-token"), "secret").unwrap();
        fs::create_dir(old.join("journal")).unwrap();
        fs::write(old.join("journal/1.png"), "picture").unwrap();
        old
    }

    fn names(app: &App) -> Vec<String> {
        app.known_accounts().into_iter().map(|a| a.id).collect()
    }

    #[test]
    fn starts_with_the_new_name() {
        let parent = tempfile::tempdir().unwrap();
        assert_eq!(take_over(parent.path()), parent.path().join(NAME));
        assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 0);
    }

    #[test]
    fn asking_changes_nothing() {
        let parent = tempfile::tempdir().unwrap();
        let old = old(parent.path());
        assert_eq!(find(parent.path()), old);
        assert!(old.symlink_metadata().unwrap().is_dir() && !parent.path().join(NAME).exists());
        let new = take_over(parent.path());
        assert_eq!(find(parent.path()), new);
    }

    #[test]
    fn everything_moves_along() {
        let parent = tempfile::tempdir().unwrap();
        let old = old(parent.path());
        let before = names(&open(&old).unwrap());
        assert_eq!(before.len(), 1);
        for _ in 0..2 {
            let dir = take_over(parent.path());
            assert_eq!(dir, parent.path().join(NAME));
            let app = open(&dir).unwrap();
            assert_eq!((names(&app), app.settings().symbol), (before.clone(), "XAUUSD".into()));
            assert_eq!(fs::read(dir.join("mcp-token")).unwrap(), b"secret");
            assert_eq!(fs::read(dir.join("journal/1.png")).unwrap(), b"picture");
        }
    }

    #[cfg(unix)]
    #[test]
    fn older_builds_share_settings_and_lock() {
        let parent = tempfile::tempdir().unwrap();
        let old = old(parent.path());
        let app = open(&take_over(parent.path())).unwrap();
        assert!(matches!(open(&old), Err(Error::Running)));
        let known = names(&app);
        drop(app);
        let older = open(&old).unwrap();
        assert_eq!(names(&older), known);
        assert!(matches!(open(&take_over(parent.path())), Err(Error::Running)));
    }

    #[test]
    fn waits_until_the_old_program_has_ended() {
        let parent = tempfile::tempdir().unwrap();
        let old = old(parent.path());
        let running = open(&old).unwrap();
        assert_eq!(take_over(parent.path()), old);
        assert!(matches!(open(&old), Err(Error::Running)));
        drop(running);
        assert_eq!(take_over(parent.path()), parent.path().join(NAME));
    }

    #[cfg(unix)]
    #[test]
    fn stays_if_it_cannot_be_moved() {
        use std::os::unix::fs::PermissionsExt;
        let parent = tempfile::tempdir().unwrap();
        let old = old(parent.path());
        let mode = |m| fs::set_permissions(parent.path(), fs::Permissions::from_mode(m)).unwrap();
        mode(0o500);
        let found = take_over(parent.path());
        mode(0o700);
        assert_eq!(found, old);
        assert_eq!(names(&open(&found).unwrap()).len(), 1);
    }

    #[test]
    fn many_starts_at_once_agree() {
        let parent = tempfile::tempdir().unwrap();
        let known = names(&open(&old(parent.path())).unwrap());
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| assert!(take_over(parent.path()).join("account-key").exists()));
            }
        });
        assert_eq!(names(&open(&take_over(parent.path())).unwrap()), known);
    }

    #[test]
    fn never_mixes_two_folders() {
        let parent = tempfile::tempdir().unwrap();
        let old = old(parent.path());
        fs::create_dir(parent.path().join(NAME)).unwrap();
        assert_eq!(take_over(parent.path()), parent.path().join(NAME));
        assert!(old.join("settings.json").exists());
    }
}
