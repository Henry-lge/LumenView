//! When the sessions begin and end. Which ones there are is fixed, as levels,
//! alarms and columns are named after them.

use serde::Deserialize;

/// Minutes of a day. An end that is not after the begin is on the next day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Span {
    pub from: i64,
    pub to: i64,
}

/// Asia by UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Asia {
    pub from: i64,
    /// `None`: when London opens, so that its range is what London can sweep.
    pub to: Option<i64>,
}

/// All of it is up to the user, this is what it begins with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hours {
    pub asia: Asia,
    /// By the clock there, with its summer time, like New York.
    pub london: Span,
    pub new_york: Span,
}

impl Default for Hours {
    fn default() -> Self {
        Self::USUAL
    }
}

impl Hours {
    pub const USUAL: Self = Self {
        asia: Asia { from: 0, to: None },
        london: Span { from: 8 * 60, to: 17 * 60 },
        new_york: Span { from: 8 * 60, to: 17 * 60 },
    };

    /// Takes what the interface stored under `hours`, all or nothing like the reading.
    pub fn from_saved(saved: Option<&serde_json::Value>) -> Self {
        let own = saved.and_then(|v| v.get("hours")).and_then(|v| Self::deserialize(v).ok());
        own.filter(Self::valid).unwrap_or_default()
    }

    fn valid(&self) -> bool {
        let good = |from: i64, to: i64| from != to && [from, to].iter().all(|m| (0..24 * 60).contains(m));
        good(self.london.from, self.london.to)
            && good(self.new_york.from, self.new_york.to)
            && self.asia.to.map_or((0..24 * 60).contains(&self.asia.from), |to| good(self.asia.from, to))
    }
}
