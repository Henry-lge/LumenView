//! Work that must not be cut off when the program ends.

use std::sync::{Condvar, Mutex, PoisonError};

static LEFT: Mutex<usize> = Mutex::new(0);
static LESS: Condvar = Condvar::new();

/// Held by work that writes or sends something. The end of the program waits
/// for it, but not for anything else that blocks a thread, such as a network
/// that hangs. Move it into the work: work that never began then counts as over.
#[must_use = "the work is only protected while this exists"]
pub struct Unfinished(());

impl Unfinished {
    #[expect(clippy::new_without_default, reason = "it does something")]
    pub fn new() -> Self {
        *LEFT.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Self(())
    }

    /// Blocks until nothing of this kind is left. Stop the runtime first, so
    /// that nothing new begins.
    pub fn wait() {
        let left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
        drop(LESS.wait_while(left, |n| *n > 0).unwrap_or_else(PoisonError::into_inner));
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        *LEFT.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        LESS.notify_all();
    }
}
