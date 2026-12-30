//! Names for accounts that stay the same and do not give the number away.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

const FILE: &str = "account-key";

/// The secret behind the names. Without it a name could be traced back to the
/// account by trying all numbers.
pub struct AccountKey([u8; 32]);

impl AccountKey {
    /// For programs that remember nothing.
    pub fn temporary() -> Self {
        Self(rand::random())
    }

    /// Reads the key in `dir` or makes one if there is none. A damaged file is
    /// an error: a new key would silently rename all accounts.
    pub fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join(FILE);
        match read(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            done => return done,
        }
        let new = dir.join(format!("{FILE}.{:016x}.tmp", rand::random::<u64>()));
        let made = create(&new, &rand::random()).and_then(|()| match fs::hard_link(&new, &path) {
            // Another start of the program was faster. Its key counts.
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(()),
            done => done,
        });
        let _ = fs::remove_file(&new);
        made.map_err(|e| io::Error::new(e.kind(), format!("{} cannot be created: {e}", path.display())))?;
        read(&path)
    }

    /// 128 bits in hex digits.
    pub fn account_id(&self, server: &str, login: u64) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.0).expect("any length is fine");
        // Server names contain no NUL, so the two parts cannot be mixed up.
        mac.update(server.trim().to_lowercase().as_bytes());
        mac.update(&[0]);
        mac.update(login.to_string().as_bytes());
        mac.finalize().into_bytes()[..16].iter().map(|b| format!("{b:02x}")).collect()
    }
}

fn read(path: &Path) -> io::Result<AccountKey> {
    let explain = |kind, why: String| io::Error::new(kind, format!("{} {why}", path.display()));
    let bytes = fs::read(path).map_err(|e| explain(e.kind(), format!("cannot be read: {e}")))?;
    let key = bytes.try_into().map_err(|_| explain(ErrorKind::InvalidData, "is damaged".into()))?;
    Ok(AccountKey(key))
}

fn create(path: &Path, key: &[u8; 32]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(key)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_survive_a_restart_and_tell_accounts_apart() {
        let dir = tempfile::tempdir().unwrap();
        let id = AccountKey::open(dir.path()).unwrap().account_id("Broker-Demo", 1234);
        let key = AccountKey::open(dir.path()).unwrap();
        assert_eq!(key.account_id(" broker-DEMO", 1234), id);
        assert_ne!(key.account_id("Broker-Demo", 1235), id);
        assert_ne!(key.account_id("Broker-Live", 1234), id);
        assert_ne!(key.account_id("Broker-Demo1", 234), key.account_id("Broker-Demo", 1234));
        assert_eq!(id.len(), 32);
        assert_ne!(AccountKey::temporary().account_id("Broker-Demo", 1234), id);
        // No temporary file stays behind.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_reads_the_key() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        AccountKey::open(dir.path()).unwrap();
        assert_eq!(fs::metadata(dir.path().join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_damaged_key_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        for content in [&b""[..], &[1; 31], &[1; 33]] {
            fs::write(dir.path().join(FILE), content).unwrap();
            assert!(AccountKey::open(dir.path()).is_err());
            assert_eq!(fs::read(dir.path().join(FILE)).unwrap(), content);
        }
        assert!(AccountKey::open(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn simultaneous_starts_agree() {
        let dir = tempfile::tempdir().unwrap();
        let ids: Vec<_> = std::thread::scope(|s| {
            let starts: Vec<_> =
                (0..8).map(|_| s.spawn(|| AccountKey::open(dir.path()).unwrap().account_id("a", 1))).collect();
            starts.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert!(ids.windows(2).all(|w| w[0] == w[1]));
    }
}
