//! Records of a fixed size, declared by their offsets.

use super::field::{Text, record};

record! {
    /// Answer to the account question. It may be longer; the rest is unknown.
    AccountRecord[816] {
        /// 0 real, 1 demo, 2 contest, 3 preliminary.
        0 => kind: u8,
        /// Trading is off if any of 4, 8 and 512 is set.
        1 => flags: u32,
        /// Balance.
        9 => balance: f64,
        /// Credit.
        17 => credit: f64,
        /// Currency of the account.
        25 => currency: Text<64>,
        /// Leverage.
        93 => leverage: u32,
        /// 0 netting, 1 exchange, 2 hedging.
        744 => margin_mode: u32,
    }
}

record! {
    /// One entry of the symbol list.
    SymbolRecord[526] {
        /// Name.
        0 => name: Text<64>,
        /// Description.
        64 => description: Text<128>,
        /// Digits after the point.
        192 => digits: u32,
        /// Number of the symbol, valid for one login.
        196 => number: u32,
        /// Path, separated by backslashes.
        200 => path: Text<256>,
    }
}

record! {
    /// One quote. Both prices are in points.
    QuoteRecord[50] {
        /// Number of the symbol.
        0 => symbol: u32,
        /// Seconds on the server clock.
        4 => time: i32,
        /// Bit 0: the bid is set. Bit 1: the ask is set.
        8 => fields: u32,
        /// Bid in points, 0 if it did not change.
        12 => bid: f64,
        /// Ask in points, 0 if it did not change.
        20 => ask: f64,
        /// Last price.
        28 => last: f64,
        /// Volume.
        36 => volume: i64,
        /// Milliseconds within the second.
        44 => milliseconds: u32,
        /// Flags without a known meaning.
        48 => flags: u16,
    }
}

record! {
    /// Question for candles.
    BarQuestion[74] {
        /// Name of the symbol.
        0 => symbol: Text<64>,
        /// Number of the timeframe.
        64 => timeframe: u16,
        /// First second, server clock.
        66 => from: i32,
        /// Last second, server clock, inclusive.
        70 => to: i32,
    }
}

record! {
    /// One candle, made of bid prices.
    BarRecord[48] {
        /// Begin, seconds on the server clock.
        0 => time: i32,
        /// Opening price.
        4 => open: f64,
        /// Highest price.
        12 => high: f64,
        /// Lowest price.
        20 => low: f64,
        /// Closing price.
        28 => close: f64,
        /// Tick volume.
        36 => volume: i64,
    }
}

record! {
    /// Contract details of a symbol.
    TermsRecord[3068] {
        /// Name of the symbol.
        0 => symbol: Text<64>,
        /// Profit currency.
        1308 => profit_currency: Text<32>,
        /// Smallest digit of a price.
        1396 => point: f64,
        /// Value of one tick.
        1440 => tick_value: f64,
        /// Size of one tick; 0 means one point.
        1448 => tick_size: f64,
        /// Contract size.
        1456 => contract_size: f64,
        /// How profit is calculated.
        1468 => calculation: u32,
        /// Which trades are allowed.
        1800 => trading: u32,
        /// Smallest distance of stops in points.
        1804 => stops_distance: i32,
        /// How orders are executed.
        1812 => execution: u32,
        /// Bit 0: all or nothing. Bit 1: as much as possible.
        1816 => fillings: u32,
        /// Largest volume for instant execution.
        1852 => instant_volume: u64,
        /// Smallest volume.
        1872 => volume_min: u64,
        /// Largest volume.
        1880 => volume_max: u64,
        /// Volume step.
        1888 => volume_step: u64,
    }
}

record! {
    /// An open position. In a change message, volume 0 means closed.
    PositionRecord[344] {
        /// Ticket.
        0 => ticket: u64,
        /// Time it was opened, server clock.
        16 => time: u32,
        /// Symbol.
        24 => symbol: Text<64>,
        /// 0 buy, 1 sell.
        88 => side: u32,
        /// Opening price.
        92 => open_price: f64,
        /// Price at the time of the message.
        100 => current_price: f64,
        /// Stop loss, 0 for none.
        108 => stop_loss: f64,
        /// Take profit, 0 for none.
        116 => take_profit: f64,
        /// Volume in units.
        124 => volume: u64,
        /// Profit.
        132 => profit: f64,
        /// Commission.
        156 => commission: f64,
        /// Swap.
        164 => swap: f64,
        /// Number given by the program that opened it.
        172 => magic: u64,
        /// Comment.
        188 => comment: Text<64>,
    }
}

record! {
    /// A pending or finished order.
    OrderRecord[356] {
        /// Ticket.
        0 => ticket: u64,
        /// Symbol.
        72 => symbol: Text<64>,
        /// Time it was placed, server clock.
        136 => time: u32,
        /// Expiry, if the validity needs one.
        140 => expiry: u32,
        /// 0 buy, 1 sell, 2 to 7 pending kinds.
        148 => kind: u32,
        /// 0 until cancelled, 1 day, 2 until a time, 3 until a day.
        156 => validity: u32,
        /// Price; 0 for market orders.
        164 => price: f64,
        /// Limit price of a stop limit order.
        172 => limit_price: f64,
        /// Stop loss, 0 for none.
        188 => stop_loss: f64,
        /// Take profit, 0 for none.
        196 => take_profit: f64,
        /// Volume at the start.
        204 => volume_start: u64,
        /// Volume still open.
        212 => volume_open: u64,
        /// State.
        220 => state: u32,
        /// Number given by the program that placed it.
        224 => magic: u64,
        /// Position it belongs to.
        232 => position: u64,
        /// Comment.
        240 => comment: Text<64>,
    }
}

record! {
    /// A deal.
    DealRecord[356] {
        /// Ticket.
        0 => ticket: u64,
        /// Order that caused it.
        72 => order: u64,
        /// Time, server clock.
        80 => time: u32,
        /// Symbol.
        88 => symbol: Text<64>,
        /// 0 buy, 1 sell, others are deposits, corrections and the like.
        152 => kind: u32,
        /// 0 opens, 1 closes, 2 turns around, 3 closes by an opposite position.
        156 => entry: u32,
        /// Price.
        160 => price: f64,
        /// Volume in units.
        192 => volume: u64,
        /// Profit.
        200 => profit: f64,
        /// Commission.
        224 => commission: f64,
        /// Swap.
        232 => swap: f64,
        /// Number given by the program that caused it.
        240 => magic: u64,
        /// Position it belongs to.
        248 => position: u64,
        /// Comment.
        256 => comment: Text<64>,
    }
}

record! {
    /// Question for deals and finished orders.
    HistoryQuestion[8] {
        /// First second, server clock.
        0 => from: u32,
        /// Last second, server clock.
        4 => to: u32,
    }
}
