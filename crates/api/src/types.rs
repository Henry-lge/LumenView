use std::fmt;

use serde::{Deserialize, Serialize};

/// The most candles one call returns.
pub const MAX_CANDLES: u32 = 5000;
/// The most order books that one [`crate::Core::watch_depth`] can ask for.
pub const MAX_DEPTHS: usize = 4;

/// Adds the derives and the camelCase names that all types share.
macro_rules! api_types {
    ($($(#[$meta:meta])* $kind:ident $name:ident $body:tt)*) => {$(
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[serde(rename_all = "camelCase")]
        $(#[$meta])*
        pub $kind $name $body
    )*};
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Timeframe {
    M1,
    M5,
    M15,
    M30,
    H1,
    H4,
    D1,
    W1,
    MN1,
}

api_types! {
    #[derive(Copy, Eq, Hash)]
    enum Side {
        Buy,
        Sell,
    }

    #[derive(Copy, Eq, Hash)]
    enum OrderKind {
        Market,
        Limit,
        Stop,
        StopLimit,
    }

    #[derive(Copy, Eq, Hash)]
    enum ConnectionState {
        Disconnected,
        Connecting,
        Connected,
        Reconnecting,
        AuthFailed,
    }

    #[derive(Copy, Eq, Hash)]
    enum MarginMode {
        Hedging,
        Netting,
        Exchange,
    }

    struct AccountInfo {
        /// Always the same for this account, and never the account number.
        pub account_id: String,
        pub server: String,
        pub is_demo: Option<bool>,
        /// The built-in simulator with invented prices, no broker.
        pub simulation: bool,
        pub margin_mode: Option<MarginMode>,
        pub currency: String,
        pub leverage: u32,
        /// `None`: the server did not tell a valid number.
        pub balance: Option<f64>,
        pub credit: Option<f64>,
        pub equity: Option<f64>,
        pub margin: Option<f64>,
        pub free_margin: Option<f64>,
        /// How far the server's clock is ahead of UTC.
        pub server_utc_offset_minutes: Option<i32>,
    }

    struct SymbolInfo {
        pub name: String,
        pub description: Option<String>,
        pub path: Option<String>,
        pub digits: u32,
        pub contract_size: Option<f64>,
        /// The smallest price step.
        pub tick_size: Option<f64>,
        /// What one tick of one lot is worth, in the account's currency.
        pub tick_value: Option<f64>,
        pub volume_min: Option<f64>,
        pub volume_max: Option<f64>,
        pub volume_step: Option<f64>,
        pub tradable: Option<bool>,
    }

    struct Quote {
        pub symbol: String,
        pub bid: f64,
        pub ask: f64,
        /// Time of the tick on the server's clock.
        pub time: i64,
        /// Time of arrival in UTC, by this computer's clock.
        pub received_at: i64,
        pub stale: bool,
    }

    /// One price change that this program has seen itself. The broker has no
    /// history of them. Servers often tell only the side that changed, then the
    /// other one is as it was before.
    #[derive(Copy)]
    struct Tick {
        /// On the server's clock. Most servers only tell whole seconds.
        pub time: i64,
        /// Time of arrival in UTC, by this computer's clock.
        pub at: i64,
        pub bid: f64,
        pub ask: f64,
        /// Price of the last trade. `None`: the server does not tell, as usual for forex.
        pub last: Option<f64>,
        /// What was traded at `last`. `None` as above.
        pub volume: Option<f64>,
        /// Why some before it may be missing. `None`: it follows the one
        /// before, also if that one is not in the answer.
        pub gap: Option<Missed>,
    }

    /// Recorded ticks, ascending.
    struct Recording {
        pub ticks: Vec<Tick>,
        /// There are older ones in the time asked for.
        pub more: bool,
        /// Some could not be read.
        pub damaged: bool,
    }

    /// Why there is no recording of a time.
    #[derive(Copy, Eq, Hash)]
    enum Missed {
        /// The program did not run.
        Closed,
        /// No connection to the broker.
        Connection,
        /// Nobody wanted the prices of this symbol.
        NotFollowed,
        /// The recording was damaged, or could not be written.
        Lost,
    }

    #[derive(Copy, Eq, Hash)]
    enum DepthState {
        /// Subscribed, and nothing came yet. It stays so if the broker has no
        /// order book for the symbol.
        Waiting,
        Live,
        /// Something was missed, or the connection. It waits for the whole
        /// book, which was seen to come about every 31 seconds.
        Unknown,
        /// The connection broke right after asking for the book. It is not
        /// asked for again before the next login.
        Refused,
    }

    #[derive(Copy)]
    struct DepthLevel {
        pub price: f64,
        /// The raw number of the server divided by 10^8. Its unit is not
        /// confirmed: never show it as lots.
        pub size: f64,
    }

    /// The order book of the broker right now, never that of a replay.
    struct Depth {
        pub symbol: String,
        pub state: DepthState,
        /// The best one first. Empty unless `live`, and one side can be empty then, too.
        pub bids: Vec<DepthLevel>,
        /// The best one first. It can have the same price as the best bid.
        pub asks: Vec<DepthLevel>,
        /// On the server's clock. `None` unless `live`.
        pub time: Option<i64>,
        /// Time of arrival in UTC, by this computer's clock. `None` unless `live`.
        pub received_at: Option<i64>,
        /// How often the whole book was not what the changes had led to.
        pub corrected: u32,
    }

    /// The book from this moment to the next one.
    struct DepthMoment {
        /// Time of arrival in UTC, by this computer's clock.
        pub at: i64,
        /// On the server's clock. For a gap it is derived from `at`.
        pub time: i64,
        /// `false`: a gap. Nobody knows the book until the next known one.
        pub known: bool,
        pub bids: Vec<DepthLevel>,
        pub asks: Vec<DepthLevel>,
    }

    struct DepthHistory {
        pub symbol: String,
        /// Ascending.
        pub moments: Vec<DepthMoment>,
    }

    struct Candle {
        /// Begin of the candle on the server's clock.
        pub time: i64,
        pub open: f64,
        pub high: f64,
        pub low: f64,
        pub close: f64,
        pub tick_volume: u64,
        /// `false` while the candle is still running.
        pub closed: bool,
    }

    struct Position {
        pub ticket: String,
        pub symbol: String,
        pub side: Side,
        pub volume: f64,
        pub open_price: f64,
        pub open_time: i64,
        /// `None`: not set.
        pub sl: Option<f64>,
        /// `None`: not set.
        pub tp: Option<f64>,
        pub profit: Option<f64>,
        pub swap: Option<f64>,
        pub magic: Option<String>,
        pub comment: Option<String>,
    }

    struct PendingOrder {
        pub ticket: String,
        pub symbol: String,
        pub side: Side,
        pub kind: OrderKind,
        pub volume: f64,
        pub price: f64,
        pub stop_limit_price: Option<f64>,
        /// `None`: not set, or not known.
        pub sl: Option<f64>,
        /// `None`: not set, or not known.
        pub tp: Option<f64>,
        pub magic: Option<String>,
        pub comment: Option<String>,
    }

    #[derive(Copy, Eq, Hash)]
    enum DealEntry {
        In,
        Out,
        Other,
    }

    struct Deal {
        pub ticket: String,
        pub order: String,
        pub position: String,
        pub symbol: String,
        pub side: Side,
        pub entry: DealEntry,
        pub volume: f64,
        pub price: f64,
        pub profit: f64,
        pub commission: f64,
        pub swap: f64,
        pub time: i64,
        pub magic: Option<String>,
        pub comment: Option<String>,
    }

    #[serde(deny_unknown_fields)]
    struct OrderRequest {
        /// Chosen by the caller, one per intended order. The same id is never
        /// sent twice.
        pub client_order_id: String,
        pub symbol: String,
        pub side: Side,
        pub kind: OrderKind,
        /// In lots.
        pub volume: f64,
        /// Required for every kind but `market`.
        pub price: Option<f64>,
        /// Only for `stopLimit`: the limit once `price` was reached.
        pub stop_limit_price: Option<f64>,
        pub sl: Option<f64>,
        pub tp: Option<f64>,
        pub max_deviation_points: Option<u32>,
        pub comment: Option<String>,
    }

    #[derive(Copy, Eq, Hash)]
    enum OrderStatus {
        Filled,
        Partial,
        Placed,
        Rejected,
        /// Perhaps executed. Never send again, compare with the positions,
        /// orders and deals first.
        Unknown,
    }

    struct OrderResult {
        /// `None` for `modify`, `cancel` and `close`.
        pub client_order_id: Option<String>,
        pub status: OrderStatus,
        pub ticket: Option<String>,
        pub price: Option<f64>,
        pub volume: Option<f64>,
        pub retcode: Option<u32>,
        pub message: String,
    }

    /// What to do with a stop loss or take profit.
    #[derive(Copy, Default)]
    enum Change {
        #[default]
        Keep,
        Clear,
        Set(f64),
    }

    #[derive(Default)]
    #[serde(deny_unknown_fields)]
    struct Modify {
        /// New price of a pending order, `None` keeps it.
        pub price: Option<f64>,
        #[serde(default)]
        pub sl: Change,
        #[serde(default)]
        pub tp: Change,
        /// Only for a position and with a new `sl`: it goes out only if it is
        /// certainly closer to the profit than the one of that moment. See
        /// [`ErrorCode::NotTighter`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub only_tighter: bool,
    }

    #[derive(Copy, Eq, Hash)]
    enum ErrorCode {
        NotConnected,
        UnknownSymbol,
        NoQuote,
        InvalidArgument,
        TradingDisabled,
        LimitExceeded,
        NotOwned,
        NotFound,
        /// The connection failed before an order was sent.
        NotSent,
        /// It is not certain which positions and orders exist, or how they
        /// look. From a trade call it means that nothing was sent.
        Unconfirmed,
        /// Nobody knows yet what became of an earlier order. New ones wait until
        /// that is settled or the user has checked. Nothing was sent.
        UnclearOrder,
        /// The stop loss is already as tight as the new one or tighter. Nothing
        /// was sent.
        NotTighter,
        /// The order would break a rule that the user has set for this account.
        /// Nothing was sent.
        RuleBroken,
        /// The user has set rules for this account, and it is not known right
        /// now whether the order would keep them. Nothing was sent.
        RulesUnknown,
        Timeout,
        Protocol,
        Internal,
    }

    struct ApiError {
        pub code: ErrorCode,
        /// For people. Never contains a password or an account number.
        pub message: String,
    }

    /// Who asks for a trade.
    #[derive(Eq, Hash)]
    enum Actor {
        User,
        Ai { client: String },
    }

    #[serde(tag = "type", content = "data")]
    enum Event {
        Connection(ConnectionState),
        Quote(Quote),
        Candle { symbol: String, timeframe: Timeframe, candle: Candle },
        Account(AccountInfo),
        PositionsChanged,
        OrdersChanged,
        Order(OrderResult),
    }
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn json_names() {
        let candle = Candle { time: 1, open: 1.0, high: 2.0, low: 0.5, close: 1.5, tick_volume: 7, closed: false };
        let event = Event::Candle { symbol: "EURUSD".into(), timeframe: Timeframe::MN1, candle };
        assert_eq!(
            serde_json::to_value(event).unwrap(),
            json!({"type": "candle", "data": {"symbol": "EURUSD", "timeframe": "MN1", "candle": {
                "time": 1, "open": 1.0, "high": 2.0, "low": 0.5, "close": 1.5, "tickVolume": 7, "closed": false}}})
        );
        assert_eq!(serde_json::to_value(Event::PositionsChanged).unwrap(), json!({"type": "positionsChanged"}));
        assert_eq!(serde_json::to_value(OrderKind::StopLimit).unwrap(), json!("stopLimit"));
        let ai = Actor::Ai { client: "x".into() };
        assert_eq!(serde_json::to_value(ai).unwrap(), json!({"ai": {"client": "x"}}));
    }

    #[test]
    fn modify_keeps_what_is_not_named() {
        let m: Modify = serde_json::from_value(json!({"sl": {"set": 1.05}})).unwrap();
        assert_eq!(m, Modify { price: None, sl: Change::Set(1.05), tp: Change::Keep, only_tighter: false });
        assert_eq!(serde_json::to_value(&m).unwrap().get("onlyTighter"), None);
        let m: Modify = serde_json::from_value(json!({"sl": {"set": 1.05}, "onlyTighter": true})).unwrap();
        assert!(m.only_tighter);
        let m: Modify = serde_json::from_value(json!({"tp": "clear"})).unwrap();
        assert_eq!(m.tp, Change::Clear);
    }

    #[test]
    fn misspelt_order_fields_are_refused() {
        let order = json!({"clientOrderId": "1", "symbol": "EURUSD", "side": "buy", "kind": "market", "volume": 0.01});
        assert!(serde_json::from_value::<OrderRequest>(order.clone()).is_ok());
        let mut wrong = order;
        wrong["stopLoss"] = json!(1.05);
        assert!(serde_json::from_value::<OrderRequest>(wrong).is_err());
    }
}
