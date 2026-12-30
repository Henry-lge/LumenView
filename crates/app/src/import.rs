//! Files with ticks that the user has downloaded, on their way into the archive.
//!
//! They can be larger than what fits into one request, so the page sends them in pieces. They are looked at first and
//! only stored when the user agrees.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::sync::{Mutex, MutexGuard, PoisonError};

use lumenview_api::Unfinished;
use lumenview_archive::{Archive, Checked, Import, Zone};
use serde::Serialize;

/// Files at once.
const MOST: usize = 36;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refused {
    /// Too many files at once.
    TooMany,
    /// No such file, for example after a restart.
    Gone,
    /// It would exceed the limit of the archive, or the disk is full.
    NoRoom,
    Storage,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    #[serde(flatten)]
    pub file: Checked,
    /// How many ticks the archive already has from its time.
    pub already: usize,
}

#[derive(Default)]
pub struct Imports {
    open: Mutex<(u32, BTreeMap<u32, Import>)>,
}

impl Imports {
    fn all(&self) -> MutexGuard<'_, (u32, BTreeMap<u32, Import>)> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn begin(&self, zone: Zone) -> Result<u32, Refused> {
        let mut all = self.all();
        if all.1.len() >= MOST {
            return Err(Refused::TooMany);
        }
        all.0 += 1;
        let id = all.0;
        all.1.insert(id, Import::new(zone));
        Ok(id)
    }

    pub fn piece(&self, id: u32, text: &str) -> Result<(), Refused> {
        self.all().1.get_mut(&id).ok_or(Refused::Gone)?.piece(text);
        Ok(())
    }

    /// After the last piece.
    pub async fn check(&self, archive: &Archive, id: u32, symbol: String) -> Result<Found, Refused> {
        let file = self.all().1.get_mut(&id).ok_or(Refused::Gone)?.check().clone();
        let (archive, checked) = (archive.clone(), file.clone());
        let already = tokio::task::spawn_blocking(move || archive.already(&symbol, &checked)).await;
        let already = already.map_err(|_| Refused::Storage)?.map_err(|_| Refused::Storage)?;
        Ok(Found { file, already })
    }

    pub async fn store(&self, archive: &Archive, id: u32, symbol: String) -> Result<Checked, Refused> {
        let import = self.all().1.remove(&id).ok_or(Refused::Gone)?;
        let archive = archive.clone();
        let busy = Unfinished::new();
        let work = move || {
            let _busy = busy;
            archive.import(&symbol, import)
        };
        let done = tokio::task::spawn_blocking(work).await;
        done.map_err(|_| Refused::Storage)?.map_err(|e| match e.kind() {
            ErrorKind::StorageFull => Refused::NoRoom,
            _ => Refused::Storage,
        })
    }

    pub fn drop(&self, id: u32) {
        self.all().1.remove(&id);
    }
}
