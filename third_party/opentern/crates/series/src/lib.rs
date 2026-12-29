//! Opentern's series runtime: Pine-exact technical analysis primitives
//! ([`ta`]), the study model every indicator and script shares
//! ([`study`]).

pub mod color;
pub mod drawings;
pub mod profile;
pub mod study;
pub mod ta;

pub use color::Rgba;
pub use study::{Instance, Meta};
