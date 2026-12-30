//! One new order after the other, in the core and in front of it.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::MutexGuard;
use tokio::time::{Instant, sleep, timeout_at};

use crate::{ApiError, ErrorCode, Result};

/// How long a new order may wait for the one before it. Later it would meet
/// another market than the one that it was meant for.
const LIMIT: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Queue {
    turn: tokio::sync::Mutex<()>,
    /// Orders that wait for their turn or are being sent.
    asked: Mutex<HashSet<String>>,
}

/// Nobody else deals with this order until it is dropped.
pub struct Asked<'a> {
    queue: &'a Queue,
    key: String,
    since: Instant,
}

impl Queue {
    /// Waits as long as it takes while the same order is dealt with already:
    /// "not sent" would be wrong if that one still goes out.
    pub async fn ask(&self, key: String) -> Asked<'_> {
        let since = Instant::now();
        while !self.asked.lock().unwrap_or_else(PoisonError::into_inner).insert(key.clone()) {
            sleep(Duration::from_millis(20)).await;
        }
        Asked { queue: self, key, since }
    }

    /// For changes of what exists, which may wait for long.
    pub async fn turn(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().await
    }
}

impl<'a> Asked<'a> {
    /// An error if it took too long. Then nothing may be sent.
    pub async fn turn(&self) -> Result<MutexGuard<'a, ()>> {
        let end = self.since + LIMIT;
        let turn = if Instant::now() < end { timeout_at(end, self.queue.turn()).await.ok() } else { None };
        turn.ok_or_else(|| {
            ApiError::new(ErrorCode::NotSent, "the order or change before is still on its way, nothing was sent")
        })
    }
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        self.queue.asked.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.key);
    }
}
