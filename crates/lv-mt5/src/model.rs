//! The values that the client gives out and takes.

use crate::calendar::{DAY, date, day_number};
use crate::error::Error;
use crate::wire::{
    AccountRecord, BarRecord, CodeClass, DealRecord, OrderRecord, PositionRecord, SymbolRecord,
    TermsRecord, classify, units_to_lots,
};

/// NaN and infinity are not values, and must not turn into a 0 that looks real.
fn number(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

fn price(value: f64) -> Option<f64> {
    number(value).filter(|price| *price > 0.0)
}

/// Kind of an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountKind {
    /// Real money.
    Real,
    /// Demo account.
    Demo,
    /// Account of a contest.
    Contest,
    /// Preliminary account.
    Preliminary,
    /// Not known. Treat it like real money.
    Unknown,
}

/// How positions of one symbol are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginMode {
    /// One position for each symbol.
    Netting,
    /// One position for each symbol, on an exchange.
    Exchange,
    /// Any number of positions for each symbol.
    Hedging,
    /// Not known.
    Unknown,
}

/// The account.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    /// Real, demo or another kind.
    pub kind: AccountKind,
    /// Whether this login may trade.
    pub trading_allowed: bool,
    /// Currency.
    pub currency: String,
    /// Balance; `None` if the server sent no number.
    pub balance: Option<f64>,
    /// Credit; `None` if the server sent no number.
    pub credit: Option<f64>,
    /// Leverage.
    pub leverage: u32,
    /// How positions are kept.
    pub margin_mode: MarginMode,
}

impl From<AccountRecord> for Account {
    fn from(record: AccountRecord) -> Self {
        const TRADING_OFF: u32 = 4 | 8 | 512;
        Self {
            kind: match record.kind {
                0 => AccountKind::Real,
                1 => AccountKind::Demo,
                2 => AccountKind::Contest,
                3 => AccountKind::Preliminary,
                _ => AccountKind::Unknown,
            },
            trading_allowed: record.flags & TRADING_OFF == 0,
            currency: record.currency.to_string(),
            balance: number(record.balance),
            credit: number(record.credit),
            leverage: record.leverage,
            margin_mode: match record.margin_mode {
                0 => MarginMode::Netting,
                1 => MarginMode::Exchange,
                2 => MarginMode::Hedging,
                _ => MarginMode::Unknown,
            },
        }
    }
}

/// A symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instrument {
    /// Name.
    pub name: String,
    /// Description.
    pub description: String,
    /// Path, separated by backslashes.
    pub path: String,
    /// Number, valid for the current login only.
    pub number: u32,
    /// Digits after the point.
    pub digits: u32,
}

impl From<SymbolRecord> for Instrument {
    fn from(record: SymbolRecord) -> Self {
        Self {
            name: record.name.to_string(),
            description: record.description.to_string(),
            path: record.path.to_string(),
            number: record.number,
            digits: record.digits,
        }
    }
}

impl Instrument {
    /// Converts a price in points.
    pub fn price(&self, points: f64) -> f64 {
        points / 10f64.powi(self.digits as i32)
    }
}

/// The latest prices of a symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    /// Name of the symbol.
    pub symbol: String,
    /// Digits after the point.
    pub digits: u32,
    /// Bid; unknown until it arrived once.
    pub bid: Option<f64>,
    /// Ask; unknown until it arrived once.
    pub ask: Option<f64>,
    /// Seconds on the server clock.
    pub time: i64,
    /// Arrival in Unix milliseconds.
    pub received_at: i64,
}

/// A candle, made of bid prices.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    /// Begin, seconds on the server clock.
    pub time: i64,
    /// Opening price.
    pub open: f64,
    /// Highest price.
    pub high: f64,
    /// Lowest price.
    pub low: f64,
    /// Closing price.
    pub close: f64,
    /// Number of price changes.
    pub tick_volume: i64,
}

impl Bar {
    /// `None` if a price is not a number.
    pub(crate) fn read(record: &BarRecord) -> Option<Self> {
        [record.open, record.high, record.low, record.close]
            .iter()
            .all(|price| price.is_finite())
            .then(|| Self {
                time: record.time.into(),
                open: record.open,
                high: record.high,
                low: record.low,
                close: record.close,
                tick_volume: record.volume,
            })
    }
}

/// Length of a candle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[allow(missing_docs)]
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

impl Timeframe {
    /// All timeframes, shortest first.
    pub const ALL: [Self; 9] = [
        Self::M1,
        Self::M5,
        Self::M15,
        Self::M30,
        Self::H1,
        Self::H4,
        Self::D1,
        Self::W1,
        Self::MN1,
    ];

    /// Usual short name. It can be read back with `parse`.
    pub fn name(self) -> &'static str {
        match self {
            Self::M1 => "M1",
            Self::M5 => "M5",
            Self::M15 => "M15",
            Self::M30 => "M30",
            Self::H1 => "H1",
            Self::H4 => "H4",
            Self::D1 => "D1",
            Self::W1 => "W1",
            Self::MN1 => "MN1",
        }
    }

    /// Number on the wire.
    pub fn number(self) -> u16 {
        match self {
            Self::M1 => 1,
            Self::M5 => 5,
            Self::M15 => 15,
            Self::M30 => 30,
            Self::H1 => 16385,
            Self::H4 => 16388,
            Self::D1 => 16408,
            Self::W1 => 32769,
            Self::MN1 => 49153,
        }
    }

    /// Length in seconds. A month counts as 30 days here; see [`Self::next`].
    pub fn seconds(self) -> i64 {
        match self {
            Self::M1 => 60,
            Self::M5 => 300,
            Self::M15 => 900,
            Self::M30 => 1_800,
            Self::H1 => 3_600,
            Self::H4 => 14_400,
            Self::D1 => DAY,
            Self::W1 => 7 * DAY,
            Self::MN1 => 30 * DAY,
        }
    }

    /// Begin of the candle after the one that begins at `begin`.
    ///
    /// A month is a calendar month.
    pub fn next(self, begin: i64) -> i64 {
        if self != Self::MN1 {
            return begin + self.seconds();
        }
        let (year, month, _) = date(begin.div_euclid(DAY));
        let (year, month) = if month == 12 {
            (year + 1, 1)
        } else {
            (year, month + 1)
        };
        day_number(year, month, 1) * DAY
    }
}

impl std::str::FromStr for Timeframe {
    type Err = Error;

    /// Reads the short name, `M1` to `MN1`.
    fn from_str(name: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|frame| frame.name() == name)
            .ok_or_else(|| Error::InvalidInput("unknown timeframe".into()))
    }
}

/// Which trades a symbol allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradingMode {
    /// None.
    Off,
    /// Only buying.
    LongOnly,
    /// Only selling.
    ShortOnly,
    /// Only closing.
    CloseOnly,
    /// All.
    Full,
}

/// How a symbol executes market orders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Execution {
    /// The broker names a price on request. Not supported here.
    Request,
    /// At the price of the order.
    Instant,
    /// At the price of the market.
    Market,
    /// On an exchange.
    Exchange,
}

/// How the profit of a symbol is calculated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Calculation {
    /// Price difference times contract size.
    Difference,
    /// Futures, by tick size and tick value.
    Futures,
    /// Not known.
    Unknown,
}

/// Contract details of a symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct Terms {
    /// Name of the symbol.
    pub symbol: String,
    /// Contract size.
    pub contract_size: Option<f64>,
    /// Which trades are allowed.
    pub trading: Option<TradingMode>,
    /// Smallest volume in lots.
    pub lots_min: Option<f64>,
    /// Largest volume in lots.
    pub lots_max: Option<f64>,
    /// Volume step in lots.
    pub lots_step: Option<f64>,
    /// Smallest step of the price.
    pub tick_size: Option<f64>,
    /// Value of one tick.
    pub tick_value: Option<f64>,
    /// How profit is calculated.
    pub calculation: Calculation,
    /// Currency of the profit.
    pub profit_currency: String,
    /// How market orders are executed.
    pub execution: Option<Execution>,
    /// Whether "all or nothing" is allowed.
    pub fill_all: bool,
    /// Whether "as much as possible" is allowed.
    pub fill_partly: bool,
    /// Largest volume for instant execution in lots.
    pub instant_lots_max: Option<f64>,
    /// Smallest distance of stops from the price, in price units.
    pub stops_distance: Option<f64>,
}

impl From<TermsRecord> for Terms {
    fn from(r: TermsRecord) -> Self {
        /// No volume is believed above this number of lots.
        const MOST_LOTS: f64 = 1e9;
        let positive = |value: f64| (value.is_finite() && value > 0.0).then_some(value);
        let volumes_fit = r.volume_step > 0
            && r.volume_min >= r.volume_step
            && r.volume_max >= r.volume_min
            && units_to_lots(r.volume_max) <= MOST_LOTS;
        let point = positive(r.point);
        let lots = |units: u64| volumes_fit.then(|| units_to_lots(units));
        Self {
            symbol: r.symbol.to_string(),
            contract_size: positive(r.contract_size),
            trading: match r.trading {
                _ if !volumes_fit => None,
                0 => Some(TradingMode::Off),
                1 => Some(TradingMode::LongOnly),
                2 => Some(TradingMode::ShortOnly),
                3 => Some(TradingMode::CloseOnly),
                4 => Some(TradingMode::Full),
                _ => None,
            },
            lots_min: lots(r.volume_min),
            lots_max: lots(r.volume_max),
            lots_step: lots(r.volume_step),
            tick_size: if r.tick_size == 0.0 {
                point
            } else {
                positive(r.tick_size)
            },
            tick_value: positive(r.tick_value),
            calculation: match r.calculation {
                0 | 2..=5 | 32 | 38 => Calculation::Difference,
                1 | 33 => Calculation::Futures,
                _ => Calculation::Unknown,
            },
            profit_currency: r.profit_currency.to_string(),
            execution: match r.execution {
                _ if !volumes_fit => None,
                0 => Some(Execution::Request),
                1 => Some(Execution::Instant),
                2 => Some(Execution::Market),
                3 => Some(Execution::Exchange),
                _ => None,
            },
            fill_all: r.fillings & 1 != 0,
            fill_partly: r.fillings & 2 != 0,
            instant_lots_max: (volumes_fit && r.instant_volume > 0)
                .then(|| units_to_lots(r.instant_volume)),
            stops_distance: point
                .filter(|_| r.stops_distance >= 0)
                .map(|point| crate::wire::round_significant(point * f64::from(r.stops_distance))),
        }
    }
}

/// Buying or selling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Buying.
    Buy,
    /// Selling.
    Sell,
}

impl Side {
    /// The other side.
    pub fn opposite(self) -> Self {
        match self {
            Self::Buy => Self::Sell,
            Self::Sell => Self::Buy,
        }
    }

    pub(crate) fn from_number(number: u32) -> Self {
        if number == 0 { Self::Buy } else { Self::Sell }
    }

    pub(crate) fn number(self) -> u32 {
        match self {
            Self::Buy => 0,
            Self::Sell => 1,
        }
    }
}

/// What is known about a stop loss or a take profit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stop {
    /// It is set to this price.
    At(f64),
    /// There is none.
    None,
    /// The server sent something that is not a price. Never treat it as none.
    Unknown,
    /// A new login did not show it although it was set before.
    Missing,
}

impl Stop {
    pub(crate) fn read(value: f64) -> Self {
        if value == 0.0 {
            Self::None
        } else if value.is_finite() && value > 0.0 {
            Self::At(value)
        } else {
            Self::Unknown
        }
    }

    /// The number for a request; `None` if it is not known for certain.
    pub(crate) fn write(self) -> Option<f64> {
        match self {
            Self::At(price) if price.is_finite() && price > 0.0 => Some(price),
            Self::None => Some(0.0),
            _ => None,
        }
    }
}

/// An open position.
#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    /// Ticket.
    pub ticket: u64,
    /// Name of the symbol.
    pub symbol: String,
    /// Bought or sold.
    pub side: Side,
    /// Volume in lots.
    pub lots: f64,
    /// Opening price.
    pub open_price: f64,
    /// Current price, if one is known: bid for a buy, ask for a sell.
    pub current_price: Option<f64>,
    /// Time it was opened, seconds on the server clock.
    pub time: i64,
    /// Stop loss.
    pub stop_loss: Stop,
    /// Take profit.
    pub take_profit: Stop,
    /// Profit as the server last stated it. It does not follow the quotes. Like
    /// commission and swap it is `None` if the server sent no number.
    pub profit: Option<f64>,
    /// Commission.
    pub commission: Option<f64>,
    /// Swap.
    pub swap: Option<f64>,
    /// Number given by the program that opened it.
    pub magic: u64,
    /// Comment.
    pub comment: String,
}

impl From<PositionRecord> for Position {
    fn from(r: PositionRecord) -> Self {
        Self {
            ticket: r.ticket,
            symbol: r.symbol.to_string(),
            side: Side::from_number(r.side),
            lots: units_to_lots(r.volume),
            open_price: r.open_price,
            current_price: price(r.current_price),
            time: r.time.into(),
            stop_loss: Stop::read(r.stop_loss),
            take_profit: Stop::read(r.take_profit),
            profit: number(r.profit),
            commission: number(r.commission),
            swap: number(r.swap),
            magic: r.magic,
            comment: r.comment.to_string(),
        }
    }
}

/// Kind of a pending order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PendingKind {
    /// Buy at this price or lower.
    BuyLimit,
    /// Sell at this price or higher.
    SellLimit,
    /// Buy when the price rises to this.
    BuyStop,
    /// Sell when the price falls to this.
    SellStop,
    /// Place a buy limit when the price rises to this.
    BuyStopLimit,
    /// Place a sell limit when the price falls to this.
    SellStopLimit,
}

impl PendingKind {
    const ALL: [Self; 6] = [
        Self::BuyLimit,
        Self::SellLimit,
        Self::BuyStop,
        Self::SellStop,
        Self::BuyStopLimit,
        Self::SellStopLimit,
    ];

    /// Bought or sold.
    pub fn side(self) -> Side {
        Side::from_number(self.number() % 2)
    }

    /// Whether it needs a limit price as well.
    pub fn has_limit(self) -> bool {
        matches!(self, Self::BuyStopLimit | Self::SellStopLimit)
    }

    pub(crate) fn number(self) -> u32 {
        2 + self as u32
    }

    fn from_number(number: u32) -> Option<Self> {
        Self::ALL.get(number.checked_sub(2)? as usize).copied()
    }
}

/// How long a pending order stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validity {
    /// Until it is cancelled.
    UntilCancelled,
    /// For the day.
    Day,
    /// Until a time, seconds on the server clock.
    Until(i64),
    /// Until the end of a day, seconds on the server clock.
    UntilDay(i64),
    /// Not known. Such an order cannot be changed here.
    Unknown,
}

impl Validity {
    fn read(kind: u32, expiry: u32) -> Self {
        match (kind, expiry) {
            (0, _) => Self::UntilCancelled,
            (1, _) => Self::Day,
            (2, 1..) => Self::Until(expiry.into()),
            (3, 1..) => Self::UntilDay(expiry.into()),
            _ => Self::Unknown,
        }
    }

    /// Validity and expiry for a request; `None` if they are not known.
    pub(crate) fn write(self) -> Option<(u32, u32)> {
        let expiry = |time: i64| u32::try_from(time).ok().filter(|time| *time > 0);
        match self {
            Self::UntilCancelled => Some((0, 0)),
            Self::Day => Some((1, 0)),
            Self::Until(time) => expiry(time).map(|time| (2, time)),
            Self::UntilDay(time) => expiry(time).map(|time| (3, time)),
            Self::Unknown => None,
        }
    }
}

/// A pending order.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingOrder {
    /// Ticket.
    pub ticket: u64,
    /// Name of the symbol.
    pub symbol: String,
    /// Kind.
    pub kind: PendingKind,
    /// Volume still open, in lots.
    pub lots_open: f64,
    /// Volume at the start, in lots.
    pub lots_start: f64,
    /// Price.
    pub price: f64,
    /// Limit price of a stop limit order.
    pub limit_price: Option<f64>,
    /// Stop loss.
    pub stop_loss: Stop,
    /// Take profit.
    pub take_profit: Stop,
    /// Time it was placed, seconds on the server clock.
    pub time: i64,
    /// How long it stays, with the expiry.
    pub validity: Validity,
    /// Number given by the program that placed it.
    pub magic: u64,
    /// Comment.
    pub comment: String,
}

impl PendingOrder {
    /// `None` for a market order.
    pub(crate) fn read(r: &OrderRecord) -> Option<Self> {
        let kind = PendingKind::from_number(r.kind)?;
        Some(Self {
            ticket: r.ticket,
            symbol: r.symbol.to_string(),
            kind,
            lots_open: units_to_lots(r.volume_open),
            lots_start: units_to_lots(r.volume_start),
            price: r.price,
            limit_price: Some(r.limit_price)
                .filter(|price| kind.has_limit() && price.is_finite() && *price > 0.0),
            stop_loss: Stop::read(r.stop_loss),
            take_profit: Stop::read(r.take_profit),
            time: r.time.into(),
            validity: Validity::read(r.validity, r.expiry),
            magic: r.magic,
            comment: r.comment.to_string(),
        })
    }
}

/// Positions and pending orders at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Holdings {
    /// Open positions, by ticket.
    pub positions: Vec<Position>,
    /// Pending orders, by ticket.
    pub orders: Vec<PendingOrder>,
}

/// What a deal was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DealKind {
    /// Something was bought or sold.
    Trade(Side),
    /// A deposit, a correction or the like, with the number from the server.
    Other(u32),
}

/// What a deal did to its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DealEntry {
    /// It opened or enlarged it.
    Opens,
    /// It closed all or a part of it.
    Closes,
    /// It turned it around.
    TurnsAround,
    /// It closed it by an opposite position.
    ClosesBy,
    /// Not known, or not a trade.
    Unknown,
}

/// A deal.
#[derive(Debug, Clone, PartialEq)]
pub struct Deal {
    /// Ticket.
    pub ticket: u64,
    /// Order that caused it.
    pub order: u64,
    /// Position it belongs to.
    pub position: u64,
    /// Name of the symbol; can be empty if it is not a trade.
    pub symbol: String,
    /// What it was.
    pub kind: DealKind,
    /// What it did to the position.
    pub entry: DealEntry,
    /// Volume in lots.
    pub lots: f64,
    /// Price; `None` if there is none, as for a deposit.
    pub price: Option<f64>,
    /// Profit. Like commission and swap it is `None` if the server sent no number.
    pub profit: Option<f64>,
    /// Commission.
    pub commission: Option<f64>,
    /// Swap.
    pub swap: Option<f64>,
    /// Seconds on the server clock.
    pub time: i64,
    /// Number given by the program that caused it.
    pub magic: u64,
    /// Comment.
    pub comment: String,
}

impl From<DealRecord> for Deal {
    fn from(r: DealRecord) -> Self {
        Self {
            ticket: r.ticket,
            order: r.order,
            position: r.position,
            symbol: r.symbol.to_string(),
            kind: match r.kind {
                0 | 1 => DealKind::Trade(Side::from_number(r.kind)),
                other => DealKind::Other(other),
            },
            entry: match r.entry {
                _ if !r.is_trade() => DealEntry::Unknown,
                0 => DealEntry::Opens,
                1 => DealEntry::Closes,
                2 => DealEntry::TurnsAround,
                3 => DealEntry::ClosesBy,
                _ => DealEntry::Unknown,
            },
            lots: units_to_lots(r.volume),
            price: price(r.price),
            profit: number(r.profit),
            commission: number(r.commission),
            swap: number(r.swap),
            time: r.time.into(),
            magic: r.magic,
            comment: r.comment.to_string(),
        }
    }
}

/// How a new order gets its price.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OrderPrice {
    /// At once, at the current price.
    Market {
        /// Allowed deviation in points.
        deviation: Option<u32>,
    },
    /// As a limit order.
    Limit(f64),
    /// As a stop order.
    Stop(f64),
    /// As a limit order that is placed when `stop` is reached.
    StopLimit {
        /// Price that places the limit order.
        stop: f64,
        /// Price of the limit order.
        limit: f64,
    },
}

/// A new order.
#[derive(Debug, Clone, PartialEq)]
pub struct NewOrder {
    /// Name of the symbol.
    pub symbol: String,
    /// Buy or sell.
    pub side: Side,
    /// Volume in lots.
    pub lots: f64,
    /// How it gets its price.
    pub price: OrderPrice,
    /// Stop loss.
    pub stop_loss: Option<f64>,
    /// Take profit.
    pub take_profit: Option<f64>,
    /// Comment; cut off if it is too long.
    pub comment: String,
}

/// What the server said about a request.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// Return code.
    pub code: u32,
    /// Order ticket. For a new position it is also the position's ticket.
    pub ticket: Option<u64>,
    /// Deal. **Only a deal means that something was executed.**
    pub deal: Option<u64>,
    /// Executed volume in lots.
    pub lots: Option<f64>,
    /// Price.
    pub price: Option<f64>,
    /// Comment of the server.
    pub comment: String,
}

impl Verdict {
    /// Whether the code is a success or a refusal. In an [`Outcome`] it is
    /// always one of them.
    pub fn class(&self) -> CodeClass {
        classify(self.code)
    }

    /// Whether the server accepted the request.
    pub fn is_success(&self) -> bool {
        self.class() == CodeClass::Success
    }

    /// Whether the server refused it, so that certainly nothing was executed.
    pub fn is_refusal(&self) -> bool {
        self.class() == CodeClass::Refused
    }
}

/// What became of a request that was sent.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The server accepted or refused it.
    Verdict(Verdict),
    /// It may or may not have been executed. The server may even have answered,
    /// but with a code that says neither.
    Unknown {
        /// Why nobody knows.
        reason: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_candle() {
        assert_eq!(Timeframe::H4.next(0), 14_400);
        // 2024-01-31 is not a begin, but January has to lead to February.
        assert_eq!(
            date(Timeframe::MN1.next(day_number(2024, 2, 1) * DAY) / DAY),
            (2024, 3, 1)
        );
        assert_eq!(
            date(Timeframe::MN1.next(day_number(2026, 12, 1) * DAY) / DAY),
            (2027, 1, 1)
        );
    }

    #[test]
    fn timeframes_by_name() {
        for frame in Timeframe::ALL {
            assert_eq!(frame.name().parse(), Ok(frame));
        }
        for bad in ["", "m1", "M2", "MN"] {
            assert!(bad.parse::<Timeframe>().is_err());
        }
    }

    #[test]
    fn stops_are_never_guessed() {
        assert_eq!(Stop::read(0.0), Stop::None);
        assert_eq!(Stop::read(1.5), Stop::At(1.5));
        for odd in [-1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(Stop::read(odd), Stop::Unknown);
        }
        assert_eq!(Stop::Unknown.write(), None);
        assert_eq!(Stop::Missing.write(), None);
        assert_eq!(Stop::At(f64::NAN).write(), None);
    }

    #[test]
    fn terms_with_impossible_volumes() {
        let good = TermsRecord {
            point: 0.00001,
            execution: 2,
            trading: 4,
            stops_distance: 20,
            volume_min: 1_000_000,
            volume_max: 100_000_000,
            volume_step: 1_000_000,
            ..Default::default()
        };
        let terms = Terms::from(good.clone());
        assert_eq!((terms.lots_min, terms.lots_max), (Some(0.01), Some(1.0)));
        assert_eq!(terms.execution, Some(Execution::Market));
        assert_eq!(
            (terms.tick_size, terms.stops_distance),
            (Some(0.00001), Some(0.0002))
        );
        for bad in [
            TermsRecord {
                volume_step: 0,
                ..good.clone()
            },
            TermsRecord {
                volume_min: 1,
                ..good.clone()
            },
            TermsRecord {
                volume_max: 1,
                ..good.clone()
            },
            TermsRecord {
                volume_max: u64::MAX,
                ..good.clone()
            },
        ] {
            let terms = Terms::from(bad);
            assert_eq!(
                (terms.lots_min, terms.trading, terms.execution),
                (None, None, None)
            );
        }
    }

    #[test]
    fn pending_kinds() {
        for (at, kind) in PendingKind::ALL.into_iter().enumerate() {
            assert_eq!(kind.number(), at as u32 + 2);
            assert_eq!(PendingKind::from_number(kind.number()), Some(kind));
        }
        assert_eq!(PendingKind::from_number(1), None);
        assert_eq!(PendingKind::from_number(8), None);
        assert_eq!(PendingKind::SellStop.side(), Side::Sell);
    }
}
