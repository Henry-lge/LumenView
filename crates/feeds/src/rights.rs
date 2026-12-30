//! The one place that decides who may see the data of a source.

use serde::Serialize;

use crate::{Failure, Id};

/// What the terms of a source allow. Not a setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rights {
    /// Its data may be stored: in the archive, in the journal, in logs.
    pub keep: bool,
    /// An AI may read its data.
    pub ai: bool,
    /// Has to stand wherever its data is shown.
    pub credit: Option<&'static str>,
}

/// The terms of this source do not allow it. Say so instead of showing nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Withheld(pub Id);

/// Data that knows where it is from. It has no other way out than the three
/// functions below, and what is made of it keeps the label.
#[derive(Debug, Clone, PartialEq)]
pub struct Labeled<T> {
    value: T,
    source: Id,
    rights: Rights,
    at: i64,
}

impl<T> Labeled<T> {
    /// `at`: when it was read, in Unix milliseconds.
    pub fn new(value: T, source: Id, rights: Rights, at: i64) -> Self {
        Self { value, source, rights, at }
    }

    pub fn source(&self) -> Id {
        self.source
    }

    pub fn at(&self) -> i64 {
        self.at
    }

    /// For the interface on this computer. A picture of it for an AI or for
    /// the journal needs [`Self::for_ai`] or [`Self::for_disk`].
    pub fn for_user(&self) -> &T {
        &self.value
    }

    /// For everything that goes out over MCP, also alarms and results.
    pub fn for_ai(&self) -> Result<&T, Withheld> {
        if self.rights.ai { Ok(&self.value) } else { Err(Withheld(self.source)) }
    }

    pub fn for_disk(&self) -> Result<&T, Withheld> {
        if self.rights.keep { Ok(&self.value) } else { Err(Withheld(self.source)) }
    }

    /// Something worked out from it.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Labeled<U> {
        Labeled { value: f(self.value), source: self.source, rights: self.rights, at: self.at }
    }
}

pub(crate) type Answer<T> = Result<Labeled<T>, Failure>;
