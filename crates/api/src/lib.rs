//! What the core offers to everything built on top of it: the types and the
//! [`Core`] trait. `docs/core-api.md` explains the rules behind them.

mod queue;
mod types;
mod unfinished;

use async_trait::async_trait;
use tokio::sync::broadcast;

pub use queue::{Asked, Queue};
pub use types::*;
pub use unfinished::Unfinished;

pub type Result<T> = std::result::Result<T, ApiError>;

/// Keeps quotes or candles coming. Dropping it ends the subscription.
#[must_use = "dropping a Watch ends the subscription"]
pub struct Watch(#[allow(dead_code)] Box<dyn Send + Sync>);

impl Watch {
    /// `guard` ends the subscription in its `Drop`.
    pub fn new(guard: impl Send + Sync + 'static) -> Self {
        Self(Box::new(guard))
    }
}

/// The trading core. `a` is an [`AccountInfo::account_id`].
#[async_trait]
pub trait Core: Send + Sync {
    async fn accounts(&self) -> Result<Vec<AccountInfo>>;
    async fn connection(&self, a: &str) -> Result<ConnectionState>;
    async fn account(&self, a: &str) -> Result<AccountInfo>;
    async fn symbols(&self, a: &str) -> Result<Vec<SymbolInfo>>;

    /// The latest quote. `noQuote` until both sides are known.
    async fn quote(&self, a: &str, symbol: &str) -> Result<Quote>;

    /// The newest `count` candles that begin before `to`, ascending. `None`
    /// means the newest ones. At most [`MAX_CANDLES`]. An empty answer means
    /// that there is nothing older.
    async fn candles(&self, a: &str, symbol: &str, tf: Timeframe, to: Option<i64>, count: u32) -> Result<Vec<Candle>>;

    /// The newest `most` ticks with `from <= time < to` that this program has
    /// recorded, also in earlier runs. An empty answer means that nothing was
    /// recorded, not that the price stood still.
    async fn ticks(&self, a: &str, symbol: &str, from: i64, to: i64, most: usize) -> Result<Recording> {
        let _ = (a, symbol, from, to, most);
        Err(ApiError::new(ErrorCode::NotFound, "nothing is recorded here"))
    }

    async fn positions(&self, a: &str) -> Result<Vec<Position>>;
    async fn pending_orders(&self, a: &str) -> Result<Vec<PendingOrder>>;

    /// Deals with `from <= time < to`, ascending.
    async fn deals(&self, a: &str, from: i64, to: i64) -> Result<Vec<Deal>>;

    /// All events of the account from now on. After `Lagged` read the current
    /// state again, events are missing then.
    fn events(&self, a: &str) -> Result<broadcast::Receiver<Event>>;

    /// Quotes of these symbols, in addition to what others watch.
    async fn watch(&self, a: &str, symbols: &[String]) -> Result<Watch>;

    /// [`Event::Candle`] for one chart, in addition to what others watch.
    async fn watch_candles(&self, a: &str, symbol: &str, tf: Timeframe) -> Result<Watch>;

    /// Order books of at most [`MAX_DEPTHS`] symbols, in addition to what others
    /// watch. Only watched ones can be read.
    async fn watch_depth(&self, a: &str, symbols: &[String]) -> Result<Watch> {
        let _ = (a, symbols);
        Err(ApiError::new(ErrorCode::NotFound, "there are no order books here"))
    }

    /// `notFound` if nobody watches it.
    async fn depth(&self, a: &str, symbol: &str) -> Result<Depth> {
        let _ = (a, symbol);
        Err(ApiError::new(ErrorCode::NotFound, "there are no order books here"))
    }

    /// How the book was since `from`, in UTC, beginning with what held then.
    /// It goes back to the begin of the watch, at most an hour, with at most
    /// one known state for every second.
    async fn depth_history(&self, a: &str, symbol: &str, from: i64) -> Result<DepthHistory> {
        let _ = (a, symbol, from);
        Err(ApiError::new(ErrorCode::NotFound, "there are no order books here"))
    }

    // An error from the four functions below means that certainly nothing was
    // sent, so `timeout` and `protocol` never occur. As soon as a byte could be
    // on its way they return `Ok`, with `Rejected` or `Unknown` if need be.

    async fn place_order(&self, a: &str, by: &Actor, order: OrderRequest) -> Result<OrderResult>;
    async fn modify(&self, a: &str, by: &Actor, ticket: &str, change: Modify) -> Result<OrderResult>;
    async fn cancel(&self, a: &str, by: &Actor, ticket: &str) -> Result<OrderResult>;

    /// Closes `volume` lots of a position, `None` closes all of it.
    async fn close(&self, a: &str, by: &Actor, ticket: &str, volume: Option<f64>) -> Result<OrderResult>;
}
