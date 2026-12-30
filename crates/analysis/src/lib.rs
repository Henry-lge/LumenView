//! What a chart means: structure, zones, liquidity, volume, volatility, and
//! whether a trade fits the user's rules. Everything comes from the candles
//! and quotes of a [`lumenview_api::Core`], the tools in [`study`] also from
//! ticks, positions and closed trades. Nothing here can send an order.
//!
//! The answers hold codes and distances, the interface turns them into words.
//! Unknown is `None`, never 0.

mod build;
pub mod clock;
mod entry;
mod events;
mod happened;
mod hours;
mod killzone;
mod label;
mod lead;
mod levels;
mod reading;
mod risk;
mod scan;
pub mod series;
mod service;
mod setup;
mod structure;
pub mod study;
#[cfg(test)]
mod tests;
mod types;
mod volume;
mod zones;

pub use build::{Input, analyze, overlays};
pub use entry::Ote;
pub use events::{Events, LONGEST_PERIOD};
pub use happened::{EventLog, Happened, HappenedKind, PlanOutcome};
pub use hours::{Asia, Hours, Span};
pub use killzone::{Killzone, KillzoneRange, KillzoneTime, Killzones};
pub use label::{Barrier, BarrierRule, Label, Labels, every, triple_barrier};
pub use lead::Lead;
pub use reading::Reading;
pub use risk::{AccountRules, Contract, Limit, RiskSettings};
pub use scan::{Finding, SCANNED, Scan, ScanState, Scanner, Signal, examine};
pub use service::{Analyst, Change, SpreadPart, SpreadPast};
pub use setup::{Counted, Kinds, SetupRules, Weights};
pub use types::*;
