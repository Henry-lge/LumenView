//! The broker as a source among others. Only for reading, everything about
//! orders goes directly to the [`Core`].

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use lumenview_api::{ApiError, Core, ErrorCode, MAX_CANDLES, Timeframe};
use tokio::sync::Mutex;
use tokio::time::sleep;

use crate::{Abilities, Bar, Book, Failure, Id, Instrument, Result, Rights, Sentiment, Source, Support, Volume};

/// The charts of the user need the same connection.
const REST: Duration = Duration::from_millis(30);
const MOST: usize = 50;

pub const ABILITIES: Abilities = Abilities {
    quotes: Support::Yes,
    candles: Support::Yes,
    volume: Volume::Ticks,
    // Servers can have it. Nobody has checked this one.
    book: Book::Unmeasured,
    orders: Support::No,
    sides: Support::No,
    sentiment: Support::No,
};

pub struct Mt5 {
    core: Arc<dyn Core>,
    account: String,
    /// One question at a time.
    asking: Mutex<()>,
}

impl Mt5 {
    pub fn new(core: Arc<dyn Core>, account: String) -> Self {
        Self { core, account, asking: Mutex::default() }
    }
}

fn failure(e: ApiError) -> Failure {
    match e.code {
        ErrorCode::UnknownSymbol => Failure::UnknownInstrument,
        ErrorCode::NotConnected | ErrorCode::Timeout => Failure::Unreachable,
        ErrorCode::InvalidArgument => Failure::Unsupported,
        _ => Failure::Unexpected,
    }
}

#[async_trait]
impl Source for Mt5 {
    fn id(&self) -> Id {
        Id::Mt5
    }

    fn rights(&self) -> Rights {
        Rights { keep: true, ai: true, credit: None }
    }

    async fn clock(&self) -> Option<i32> {
        self.core.account(&self.account).await.ok()?.server_utc_offset_minutes
    }

    async fn search(&self, text: &str) -> Result<Vec<Instrument>> {
        let text = text.to_lowercase();
        let all = self.core.symbols(&self.account).await.map_err(failure)?;
        let fits = all.into_iter().filter(|s| {
            s.name.to_lowercase().contains(&text)
                || s.description.as_ref().is_some_and(|d| d.to_lowercase().contains(&text))
        });
        let found = fits.take(MOST).map(|s| Instrument {
            name: s.description.unwrap_or_else(|| s.name.clone()),
            id: s.name,
            abilities: ABILITIES,
        });
        Ok(found.collect())
    }

    async fn bars(&self, instrument: &str, tf: Timeframe, to: Option<i64>, count: u32) -> Result<Vec<Bar>> {
        let _one = self.asking.lock().await;
        let got = self.core.candles(&self.account, instrument, tf, to, count.min(MAX_CANDLES)).await;
        sleep(REST).await;
        let bar = |c: lumenview_api::Candle| Bar {
            time: c.time,
            open: c.open,
            high: c.high,
            low: c.low,
            close: c.close,
            volume: Some(c.tick_volume as f64),
            closed: c.closed,
        };
        Ok(got.map_err(failure)?.into_iter().map(bar).collect())
    }

    async fn sentiment(&self, _: &[String]) -> Result<Vec<Sentiment>> {
        Err(Failure::Unsupported)
    }
}
