//! Every record of the protocol, for building and for reading.
//!
//! The same types serve the client, a test server and diagnosis tools, so both
//! directions exist for each of them. Nothing in here does any input or output.
//!
//! All integers are little-endian. Offsets count from the start of a record.
//! Reading never panics: whatever does not fit is a [`Malformed`].

mod cipher;
mod depth;
mod field;
mod lists;
mod packet;
mod records;
mod trade;

pub(crate) use lists::{balance_of, comment};

pub use cipher::Key;
pub use depth::{
    DepthLevel, DepthRecord, SIDE_ASK, SIDE_BID, SIDE_CLEAR, STATE_CHANGE, STATE_CHANGE_ON_SECOND,
    STATE_CHECK, STATE_FIRST,
};
pub use field::{Text, round_significant};
pub use lists::{
    AMOUNTS_SIZE, Change, ChangeBody, History, OpenList, Symbols, TERMS_QUESTION_SIZE,
    quote_subscription, read_bars, read_changes, read_quotes, read_subscription, read_terms,
    read_terms_question, terms_question, write_bars, write_changes, write_quotes, write_terms,
};
pub use packet::{
    ClientFrame, KEY_ANSWER_SIZE, LoginForm, ServerFrame, key_answer, key_question, read_key_answer,
};
pub use records::{
    AccountRecord, BarQuestion, BarRecord, DealRecord, HistoryQuestion, OrderRecord,
    PositionRecord, QuoteRecord, SymbolRecord, TermsRecord,
};
pub use trade::{
    CodeClass, TradeRequest, TradeResult, classify, read_result, read_short_answer, write_result,
};

/// Command numbers.
pub mod command {
    /// Key exchange, both directions.
    pub const KEY_EXCHANGE: u16 = 0;
    /// Account record, both directions.
    pub const ACCOUNT: u16 = 3;
    /// Positions and pending orders, both directions.
    pub const OPEN_LIST: u16 = 4;
    /// Deals and finished orders, both directions.
    pub const HISTORY: u16 = 5;
    /// Quote subscription, to the server.
    pub const SUBSCRIBE_QUOTES: u16 = 7;
    /// Quotes, from the server.
    pub const QUOTES: u16 = 8;
    /// Something changed on the account, from the server.
    pub const CHANGES: u16 = 10;
    /// Candles, both directions.
    pub const BARS: u16 = 11;
    /// Trade request and its short answer.
    pub const TRADE: u16 = 12;
    /// Contract details of a symbol, both directions.
    pub const TERMS: u16 = 18;
    /// Result of a trade request, from the server.
    pub const TRADE_RESULT: u16 = 19;
    /// Market depth subscription, to the server.
    pub const SUBSCRIBE_DEPTH: u16 = 22;
    /// Market depth, from the server.
    pub const DEPTH: u16 = 23;
    /// Login, both directions.
    pub const LOGIN: u16 = 28;
    /// Symbol list, both directions.
    pub const SYMBOLS: u16 = 34;
    /// Heartbeat, both directions.
    pub const HEARTBEAT: u16 = 51;
}

/// Volume units in one lot.
pub const UNITS_PER_LOT: f64 = 100_000_000.0;

/// Converts lots to the integer used on the wire, rounded to the nearest unit.
///
/// `None` if the value is not finite, not above zero or too large.
pub fn lots_to_units(lots: f64) -> Option<u64> {
    let units = (lots * UNITS_PER_LOT).round();
    // 2^63 is far above any volume and exactly representable.
    (1.0..9_223_372_036_854_775_808.0)
        .contains(&units)
        .then_some(units as u64)
}

/// Converts wire units to lots.
pub fn units_to_lots(units: u64) -> f64 {
    units as f64 / UNITS_PER_LOT
}

/// A message or record that does not have the described form.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Malformed(pub String);

impl Malformed {
    pub(crate) fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
}
