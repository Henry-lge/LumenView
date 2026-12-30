//! Where the access to a source is kept: with the system or in memory, never
//! in a file of this program.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use zeroize::Zeroizing;

use crate::Id;

/// A password, key or token. Printing it shows nothing.
#[derive(Clone)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(secret)")
    }
}

/// The store of the system cannot be used: there is none, or it stayed locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Locked;

/// Calls can wait for the user to unlock the store, so they do not belong on
/// a thread that others need.
pub trait Vault: Send + Sync {
    fn read(&self, id: Id) -> Result<Option<Secret>, Locked>;
    fn write(&self, id: Id, secret: &Secret) -> Result<(), Locked>;
    /// Fine if there is none.
    fn remove(&self, id: Id) -> Result<(), Locked>;
}

/// Forgets everything when the program ends. For tests, for the simulation,
/// and for users who want nothing stored.
#[derive(Default)]
pub struct Memory(Mutex<HashMap<Id, Secret>>);

impl Vault for Memory {
    fn read(&self, id: Id) -> Result<Option<Secret>, Locked> {
        Ok(self.0.lock().unwrap_or_else(PoisonError::into_inner).get(&id).cloned())
    }

    fn write(&self, id: Id, secret: &Secret) -> Result<(), Locked> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(id, secret.clone());
        Ok(())
    }

    fn remove(&self, id: Id) -> Result<(), Locked> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
        Ok(())
    }
}

/// The key store of the system, for example the GNOME keyring. It is the one
/// of the user even if `XDG_CONFIG_HOME` points elsewhere, so tests and the
/// simulation must not use it.
pub struct System;

impl System {
    fn entry(id: Id) -> Result<keyring::Entry, Locked> {
        let name = match id {
            Id::Mt5 => "mt5",
            Id::Capital => "capital",
            Id::Binance => "binance",
        };
        keyring::Entry::new("LumenView", name).map_err(|_| Locked)
    }
}

// The errors can hold what was stored, so none of them is passed on.
impl Vault for System {
    fn read(&self, id: Id) -> Result<Option<Secret>, Locked> {
        match Self::entry(id)?.get_password() {
            Ok(text) => Ok(Some(Secret::new(text))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(Locked),
        }
    }

    fn write(&self, id: Id, secret: &Secret) -> Result<(), Locked> {
        Self::entry(id)?.set_password(secret.reveal()).map_err(|_| Locked)
    }

    fn remove(&self, id: Id) -> Result<(), Locked> {
        match Self::entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(Locked),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_keeps_and_forgets() {
        let vault = Memory::default();
        assert!(vault.read(Id::Capital).unwrap().is_none());
        vault.write(Id::Capital, &Secret::new("abc".into())).unwrap();
        assert_eq!(vault.read(Id::Capital).unwrap().unwrap().reveal(), "abc");
        vault.remove(Id::Capital).unwrap();
        vault.remove(Id::Capital).unwrap();
        assert!(vault.read(Id::Capital).unwrap().is_none());
    }

    #[test]
    fn printing_shows_nothing() {
        assert_eq!(format!("{:?}", Some(Secret::new("abc".into()))), "Some((secret))");
    }
}
