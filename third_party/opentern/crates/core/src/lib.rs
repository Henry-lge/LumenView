//! The market data model Opentern's Pine engine needs, cut out of
//! `opentern-core` (see ../../CHANGES.md).

pub mod b3;
mod b3_list;
pub mod bartime;
pub mod calendar;
pub mod footprint;
pub mod model;
mod venue_days;

pub use model::*;

thread_local! {
    static NOW: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

/// The time now, in Unix milliseconds: what [`set_now`] was given on this
/// thread, or else the system's clock. WebAssembly has none of its own.
pub fn now_ms() -> i64 {
    NOW.get().unwrap_or_else(|| {
        if cfg!(target_family = "wasm") {
            0
        } else {
            jiff::Timestamp::now().as_millisecond()
        }
    })
}

/// Sets the time for the scripts this thread runs from now on.
pub fn set_now(ms: i64) {
    NOW.set(Some(ms));
}
