//! The rules of an account, as a prop firm may demand them. The user sets all
//! of them, there are no presets.
//!
//! Everything here only computes. Who asks brings what is known about the
//! account and keeps the [`Record`] between two starts.

mod clock;
mod history;
mod judge;
mod profile;
mod status;
#[cfg(test)]
mod tests;

pub use clock::{Clock, DAY, HOUR, MINUTE, Reset, Zone};
pub use judge::{Judge, Limit};
pub use profile::*;
pub use status::*;
