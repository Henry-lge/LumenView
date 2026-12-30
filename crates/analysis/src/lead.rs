//! Which timeframes of the matrix decide on the bias.

use lumenview_api::Timeframe;
use serde::Deserialize;

use crate::types::Bias;

/// All of it is up to the user, this is what it begins with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Lead {
    pub m15: bool,
    pub h1: bool,
    pub h4: bool,
    pub d1: bool,
}

impl Default for Lead {
    fn default() -> Self {
        Self::USUAL
    }
}

impl Lead {
    pub const USUAL: Self = Self { m15: false, h1: false, h4: true, d1: true };

    /// Takes what the interface stored under `lead`, all or nothing like the reading.
    pub fn from_saved(saved: Option<&serde_json::Value>) -> Self {
        let own = saved.and_then(|v| v.get("lead")).and_then(|v| Self::deserialize(v).ok());
        own.filter(|l| l.m15 || l.h1 || l.h4 || l.d1).unwrap_or_default()
    }

    pub fn has(&self, tf: Timeframe) -> bool {
        match tf {
            Timeframe::M15 => self.m15,
            Timeframe::H1 => self.h1,
            Timeframe::H4 => self.h4,
            Timeframe::D1 => self.d1,
            _ => false,
        }
    }
}

/// What the leading timeframes say together. A neutral one does not object, two that contradict each other say nothing.
pub fn together(leading: &[Bias]) -> Bias {
    let mut sides = leading.iter().filter(|b| **b != Bias::Neutral);
    match sides.next() {
        Some(first) if sides.all(|b| b == first) => *first,
        _ => Bias::Neutral,
    }
}
