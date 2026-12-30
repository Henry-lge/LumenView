//! Messages that are made of several records.

use std::io::{Read, Write};

use super::field::Reader;
use super::records::{
    AccountRecord, BarRecord, DealRecord, OrderRecord, PositionRecord, QuoteRecord, SymbolRecord,
    TermsRecord,
};
use super::{Malformed, Text};

/// Largest size a symbol list may have after unpacking.
const UNPACKED_LIMIT: u64 = 256 * 1024 * 1024;

/// Highest number of digits after the point that is believed.
const MAX_DIGITS: u32 = 15;

macro_rules! take {
    ($reader:expr, $record:ty) => {
        <$record>::read($reader.bytes(<$record>::SIZE)?)
            .ok_or_else(|| Malformed::new("the message ends inside a record"))
    };
}

impl AccountRecord {
    /// Reads the answer to the account question.
    pub fn from_answer(body: &[u8]) -> Result<Self, Malformed> {
        Self::read(body).ok_or_else(|| Malformed::new("the account record is too short"))
    }
}

/// The symbol list, command 34.
pub struct Symbols;

impl Symbols {
    /// Reads the list. Entries without a name or with impossible digits are left out.
    pub fn read(body: &[u8]) -> Result<Vec<SymbolRecord>, Malformed> {
        if body.is_empty() {
            return Ok(Vec::new());
        }
        let packed = body
            .get(4..)
            .ok_or_else(|| Malformed::new("the symbol list is too short"))?;
        let plain = unpack(flate2::read::ZlibDecoder::new(packed))
            .or_else(|_| unpack(flate2::read::DeflateDecoder::new(packed)))?;
        let mut reader = Reader::new(&plain);
        let count: u32 = reader.value()?;
        let mut symbols =
            Vec::with_capacity((count as usize).min(plain.len() / SymbolRecord::SIZE));
        for _ in 0..count {
            let symbol = take!(reader, SymbolRecord)?;
            if !symbol.name.is_empty() && symbol.digits <= MAX_DIGITS {
                symbols.push(symbol);
            }
        }
        Ok(symbols)
    }

    /// Builds the packed list.
    pub fn write(symbols: &[SymbolRecord]) -> Vec<u8> {
        let mut plain = (symbols.len() as u32).to_le_bytes().to_vec();
        for symbol in symbols {
            plain.extend(symbol.write());
        }
        let mut body = (plain.len() as u32).to_le_bytes().to_vec();
        let mut packer = flate2::write::ZlibEncoder::new(&mut body, flate2::Compression::fast());
        packer
            .write_all(&plain)
            .expect("writing to memory does not fail");
        packer.finish().expect("writing to memory does not fail");
        body
    }
}

fn unpack(source: impl Read) -> Result<Vec<u8>, Malformed> {
    let mut plain = Vec::new();
    source
        .take(UNPACKED_LIMIT + 1)
        .read_to_end(&mut plain)
        .map_err(|_| Malformed::new("the symbol list cannot be unpacked"))?;
    if plain.len() as u64 > UNPACKED_LIMIT {
        return Err(Malformed::new("the symbol list is too large"));
    }
    Ok(plain)
}

/// Body of a quote or depth subscription. It replaces the whole earlier list.
pub fn quote_subscription(numbers: &[u32]) -> Vec<u8> {
    let mut body = (numbers.len() as u32).to_le_bytes().to_vec();
    for number in numbers {
        body.extend(number.to_le_bytes());
    }
    body
}

/// Reads a quote or depth subscription, as a server does.
pub fn read_subscription(body: &[u8]) -> Result<Vec<u32>, Malformed> {
    let mut reader = Reader::new(body);
    let count: u32 = reader.value()?;
    let mut numbers = Vec::new();
    for _ in 0..count {
        numbers.push(reader.value()?);
    }
    reader.finish()?;
    Ok(numbers)
}

fn read_row<T>(
    body: &[u8],
    size: usize,
    read: impl Fn(&[u8]) -> Option<T>,
) -> Result<Vec<T>, Malformed> {
    if !body.len().is_multiple_of(size) {
        return Err(Malformed::new("the message ends inside a record"));
    }
    Ok(body.chunks_exact(size).filter_map(read).collect())
}

/// Reads the quotes of command 8.
pub fn read_quotes(body: &[u8]) -> Result<Vec<QuoteRecord>, Malformed> {
    read_row(body, QuoteRecord::SIZE, QuoteRecord::read)
}

/// Builds the quotes of command 8.
pub fn write_quotes(quotes: &[QuoteRecord]) -> Vec<u8> {
    quotes.iter().flat_map(QuoteRecord::write).collect()
}

/// Reads the candles of command 11.
pub fn read_bars(body: &[u8]) -> Result<Vec<BarRecord>, Malformed> {
    read_row(body, BarRecord::SIZE, BarRecord::read)
}

/// Builds the candles of command 11.
pub fn write_bars(bars: &[BarRecord]) -> Vec<u8> {
    bars.iter().flat_map(BarRecord::write).collect()
}

/// Size of the question for contract details.
pub const TERMS_QUESTION_SIZE: usize = 8;

/// Body of the question for contract details of one symbol.
pub fn terms_question(number: u32) -> Vec<u8> {
    quote_subscription(&[number])
}

/// Reads the question for contract details, as a server does.
pub fn read_terms_question(body: &[u8]) -> Result<Vec<u32>, Malformed> {
    read_subscription(body)
}

/// Reads the first contract record; `None` if the server sent none.
pub fn read_terms(body: &[u8]) -> Result<Option<TermsRecord>, Malformed> {
    let mut reader = Reader::new(body);
    let count: u32 = reader.value()?;
    if count == 0 {
        return Ok(None);
    }
    take!(reader, TermsRecord).map(Some)
}

/// Builds the answer with contract details.
pub fn write_terms(terms: &[TermsRecord]) -> Vec<u8> {
    let mut body = (terms.len() as u32).to_le_bytes().to_vec();
    body.extend(terms.iter().flat_map(TermsRecord::write));
    body
}

fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

impl PositionRecord {
    /// Whether the record describes a position that can exist.
    ///
    /// `closed` allows volume 0, as in the change that ends a position. Such a
    /// record has nothing but its ticket and symbol.
    pub fn is_believable(&self, closed: bool, known: &dyn Fn(&str) -> bool) -> bool {
        self.ticket != 0
            && known(&self.symbol)
            && (closed && self.volume == 0
                || self.volume > 0 && self.side <= 1 && positive(self.open_price))
    }
}

impl OrderRecord {
    /// Whether this is a market order, which has no price of its own.
    pub fn is_market(&self) -> bool {
        self.kind <= 1
    }

    /// Whether the record describes an order that can exist.
    pub fn is_believable(&self, known: &dyn Fn(&str) -> bool) -> bool {
        self.ticket != 0
            && known(&self.symbol)
            && self.kind <= 7
            && self.volume_start > 0
            && self.volume_open <= self.volume_start
            && (self.is_market() || positive(self.price))
    }
}

impl DealRecord {
    /// Whether something was bought or sold, in contrast to a deposit.
    pub fn is_trade(&self) -> bool {
        self.kind <= 1
    }

    /// Whether it closed all or a part of a position, directly or by another one.
    pub fn closes(&self) -> bool {
        self.is_trade() && matches!(self.entry, 1 | 3)
    }

    /// Whether the record describes a deal that can exist.
    pub fn is_believable(&self, known: &dyn Fn(&str) -> bool) -> bool {
        self.ticket != 0
            && (!self.is_trade()
                || known(&self.symbol)
                    && self.entry <= 3
                    && self.volume > 0
                    && positive(self.price))
    }
}

/// Positions and pending orders, command 4.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OpenList {
    /// Positions.
    pub positions: Vec<PositionRecord>,
    /// Orders. A market order can be among them for a moment.
    pub orders: Vec<OrderRecord>,
}

/// Zero bytes that follow for each position.
const EXTRA: usize = 12;

impl OpenList {
    /// Reads the list. It counts only as a whole.
    ///
    /// Servers may put the extra zero bytes in different places. One of the
    /// arrangements has to fit to the last byte; if several fit, they must agree.
    pub fn read(body: &[u8]) -> Result<Self, Malformed> {
        let mut reader = Reader::new(body);
        let positions = reader.value::<u32>()? as usize;
        let positions_end = 4 + positions * PositionRecord::SIZE;
        if positions_end > body.len() {
            return Err(Malformed::new("the list ends inside a position"));
        }

        let arrangement = |between: usize, after_each: &dyn Fn(usize) -> usize| {
            let count_at = positions_end + between;
            let mut reader = Reader::new(body.get(count_at..)?);
            let orders = reader.value::<u32>().ok()? as usize;
            let orders_at = count_at + 4;
            let orders_end = orders_at + orders * OrderRecord::SIZE;
            let fits = body.len() == orders_end + after_each(orders)
                && body[positions_end..count_at].iter().all(|byte| *byte == 0)
                && body[orders_end..].iter().all(|byte| *byte == 0);
            // Without orders, their place makes no difference.
            fits.then_some((if orders == 0 { 0 } else { orders_at }, orders))
        };
        let gap = positions * EXTRA;
        let mut found = [
            arrangement(0, &|_| gap),
            arrangement(0, &|_| 0),
            arrangement(gap, &|_| 0),
            arrangement(0, &|orders| gap + orders * EXTRA),
            arrangement(gap, &|orders| orders * EXTRA),
        ]
        .into_iter()
        .flatten();
        let (orders_at, orders) = found
            .next()
            .ok_or_else(|| Malformed::new("the list does not fit to the last byte"))?;
        if found.any(|other| other != (orders_at, orders)) {
            return Err(Malformed::new("the list can be read in two ways"));
        }

        let mut list = Self::default();
        for _ in 0..positions {
            list.positions.push(take!(reader, PositionRecord)?);
        }
        let mut reader = Reader::new(&body[orders_at..]);
        for _ in 0..orders {
            list.orders.push(take!(reader, OrderRecord)?);
        }
        Ok(list)
    }

    /// Builds the list in the measured arrangement.
    pub fn write(&self) -> Vec<u8> {
        let mut body = (self.positions.len() as u32).to_le_bytes().to_vec();
        body.extend(self.positions.iter().flat_map(PositionRecord::write));
        body.extend((self.orders.len() as u32).to_le_bytes());
        body.extend(self.orders.iter().flat_map(OrderRecord::write));
        body.resize(body.len() + self.positions.len() * EXTRA, 0);
        body
    }

    /// Fails if a single record cannot be right.
    pub fn check(&self, known: &dyn Fn(&str) -> bool) -> Result<(), Malformed> {
        let positions = self.positions.iter().all(|p| p.is_believable(false, known));
        let orders = self.orders.iter().all(|o| o.is_believable(known));
        if positions && orders {
            Ok(())
        } else {
            Err(Malformed::new(
                "the list holds a record that cannot be right",
            ))
        }
    }
}

/// Deals and finished orders, command 5.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    /// Deals.
    pub deals: Vec<DealRecord>,
    /// Orders that were executed, cancelled or expired.
    pub orders: Vec<OrderRecord>,
}

impl History {
    /// Reads the answer. Empty means nothing; the orders may be missing.
    pub fn read(body: &[u8]) -> Result<Self, Malformed> {
        let mut history = Self::default();
        let mut reader = Reader::new(body);
        if reader.is_empty() {
            return Ok(history);
        }
        for _ in 0..reader.value::<u32>()? {
            history.deals.push(take!(reader, DealRecord)?);
        }
        if !reader.is_empty() {
            for _ in 0..reader.value::<u32>()? {
                history.orders.push(take!(reader, OrderRecord)?);
            }
        }
        reader.finish()?;
        Ok(history)
    }

    /// Builds the answer.
    pub fn write(&self) -> Vec<u8> {
        let mut body = (self.deals.len() as u32).to_le_bytes().to_vec();
        body.extend(self.deals.iter().flat_map(DealRecord::write));
        body.extend((self.orders.len() as u32).to_le_bytes());
        body.extend(self.orders.iter().flat_map(OrderRecord::write));
        body
    }

    /// Fails if a single record cannot be right.
    ///
    /// Symbols may be gone from the symbol list by now, so they only need a name.
    /// Finished orders can have kinds that no open order has.
    pub fn check(&self) -> Result<(), Malformed> {
        let named = |name: &str| !name.is_empty();
        if self.deals.iter().all(|d| d.is_believable(&named))
            && self.orders.iter().all(|o| o.ticket != 0)
        {
            Ok(())
        } else {
            Err(Malformed::new(
                "the history holds a record that cannot be right",
            ))
        }
    }
}

/// Size of the account amounts at the end of a deal entry.
pub const AMOUNTS_SIZE: usize = 48;

/// One entry of command 10.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Running number within its kind, counted for all accounts of the server.
    pub number: u32,
    /// What happened: for open orders 0 new, 1 changed, 2 gone; for deals
    /// 0 a deal, 1 only stops changed.
    pub operation: u32,
    /// The records of the entry.
    pub body: ChangeBody,
}

/// The records of a change.
#[derive(Debug, Clone, PartialEq)]
pub enum ChangeBody {
    /// Kind 0, an open order.
    Order(Box<OrderRecord>),
    /// Kind 1, an order that is finished now.
    Finished(Box<OrderRecord>),
    /// Kind 2, a deal or changed stops.
    Deal {
        /// The deal, all zero if only stops changed.
        deal: Box<DealRecord>,
        /// The position after it.
        position: Box<PositionRecord>,
        /// Account amounts; the first `f64` is the balance after a deal.
        amounts: [u8; AMOUNTS_SIZE],
    },
}

impl ChangeBody {
    /// Number of the kind on the wire.
    pub fn kind(&self) -> u32 {
        match self {
            Self::Order(_) => 0,
            Self::Finished(_) => 1,
            Self::Deal { .. } => 2,
        }
    }
}

/// Reads the balance at the start of the account amounts.
pub(crate) fn balance_of(amounts: &[u8; AMOUNTS_SIZE]) -> f64 {
    <f64 as super::field::Field>::get(&amounts[..8])
}

/// Reads the entries of command 10. They count only as a whole.
pub fn read_changes(body: &[u8]) -> Result<Vec<Change>, Malformed> {
    let mut reader = Reader::new(body);
    let mut changes = Vec::new();
    while !reader.is_empty() || changes.is_empty() {
        let kind: u32 = reader.value()?;
        let number = reader.value()?;
        let operation: u32 = reader.value()?;
        let highest = [2, 0, 1];
        let entry = match kind {
            0 => ChangeBody::Order(Box::new(take!(reader, OrderRecord)?)),
            1 => ChangeBody::Finished(Box::new(take!(reader, OrderRecord)?)),
            2 => {
                let deal = Box::new(take!(reader, DealRecord)?);
                let position = Box::new(take!(reader, PositionRecord)?);
                let mut amounts = [0; AMOUNTS_SIZE];
                amounts.copy_from_slice(reader.bytes(AMOUNTS_SIZE)?);
                ChangeBody::Deal {
                    deal,
                    position,
                    amounts,
                }
            }
            _ => return Err(Malformed::new("a change has an unknown kind")),
        };
        if operation > highest[kind as usize] {
            return Err(Malformed::new("a change has an unknown operation"));
        }
        changes.push(Change {
            number,
            operation,
            body: entry,
        });
    }
    Ok(changes)
}

/// Builds the entries of command 10.
pub fn write_changes(changes: &[Change]) -> Vec<u8> {
    let mut body = Vec::new();
    for change in changes {
        for value in [change.body.kind(), change.number, change.operation] {
            body.extend(value.to_le_bytes());
        }
        match &change.body {
            ChangeBody::Order(order) | ChangeBody::Finished(order) => body.extend(order.write()),
            ChangeBody::Deal {
                deal,
                position,
                amounts,
            } => {
                body.extend(deal.write());
                body.extend(position.write());
                body.extend(amounts);
            }
        }
    }
    body
}

impl Change {
    /// Fails if the entry cannot be right.
    pub fn check(&self, known: &dyn Fn(&str) -> bool) -> Result<(), Malformed> {
        let believable = match &self.body {
            ChangeBody::Order(order) => order.is_believable(known),
            // Only the ticket is used, and finished orders come in more forms.
            ChangeBody::Finished(order) => order.ticket != 0,
            ChangeBody::Deal { deal, position, .. } => {
                if self.operation == 1 {
                    deal.ticket == 0 && position.is_believable(false, known)
                } else if deal.is_trade() {
                    deal.is_believable(known)
                        && position.is_believable(true, known)
                        && deal.position == position.ticket
                        // What was just opened cannot be gone.
                        && (position.volume > 0 || deal.entry != 0)
                } else {
                    // A deposit or correction has no position worth looking at.
                    deal.ticket != 0
                }
            }
        };
        if believable {
            Ok(())
        } else {
            Err(Malformed::new(
                "a change holds a record that cannot be right",
            ))
        }
    }
}

/// Text as short as the server keeps it for comments.
pub(crate) fn comment(text: &str) -> Text<64> {
    // One unit stays free for the zero at the end.
    Text::limited(text, 31)
}
