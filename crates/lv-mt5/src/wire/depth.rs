//! Market depth, command 23. The subscription has the form of the quote one.

use super::Malformed;
use super::field::Reader;

// The type looks like two bits: 1 for a full state, 2 for a time with
// milliseconds. This fits everything measured, but is not certain.

/// Change of a book at a full second, otherwise like [`STATE_CHANGE`].
pub const STATE_CHANGE_ON_SECOND: u32 = 0;
/// First state of a book. Probably also a [`STATE_CHECK`] at a full second.
pub const STATE_FIRST: u32 = 1;
/// Change of a book.
pub const STATE_CHANGE: u32 = 2;
/// Full state for checking.
pub const STATE_CHECK: u32 = 3;

/// The level clears the book.
pub const SIDE_CLEAR: u8 = 0;
/// The level belongs to the sellers.
pub const SIDE_ASK: u8 = 1;
/// The level belongs to the buyers.
pub const SIDE_BID: u8 = 2;

/// One level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DepthLevel {
    /// [`SIDE_CLEAR`], [`SIDE_ASK`] or [`SIDE_BID`].
    pub side: u8,
    /// Price in points.
    pub price: i64,
    /// Amount. In a change it is added, and 0 removes the level.
    pub amount: i64,
}

/// One record of a depth message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepthRecord {
    /// Number of the symbol.
    pub symbol: u32,
    /// Seconds on the server clock.
    pub time: u32,
    /// Milliseconds within the second.
    pub milliseconds: u32,
    /// [`STATE_FIRST`], [`STATE_CHANGE`], [`STATE_CHECK`] or
    /// [`STATE_CHANGE_ON_SECOND`].
    pub state: u32,
    /// Without a known meaning; 2 with [`STATE_CHECK`].
    pub flags: u32,
    /// The levels.
    pub levels: Vec<DepthLevel>,
}

impl DepthRecord {
    /// Reads a message. It counts only as a whole.
    pub fn read_all(body: &[u8]) -> Result<Vec<Self>, Malformed> {
        let mut reader = Reader::new(body);
        let count: u32 = reader.value()?;
        let mut records = Vec::new();
        for _ in 0..count {
            let mut record = Self {
                symbol: reader.value()?,
                time: reader.value()?,
                milliseconds: reader.value()?,
                state: reader.value()?,
                flags: reader.value()?,
                levels: Vec::new(),
            };
            for _ in 0..reader.value::<u16>()? {
                let _: u32 = reader.value()?;
                record.levels.push(DepthLevel {
                    side: reader.value()?,
                    price: reader.value()?,
                    amount: reader.value()?,
                });
            }
            records.push(record);
        }
        reader.finish()?;
        Ok(records)
    }

    /// Builds a message.
    pub fn write_all(records: &[Self]) -> Vec<u8> {
        let mut body = (records.len() as u32).to_le_bytes().to_vec();
        for record in records {
            for value in [
                record.symbol,
                record.time,
                record.milliseconds,
                record.state,
                record.flags,
            ] {
                body.extend(value.to_le_bytes());
            }
            body.extend((record.levels.len() as u16).to_le_bytes());
            for level in &record.levels {
                body.extend([0; 4]);
                body.push(level.side);
                body.extend(level.price.to_le_bytes());
                body.extend(level.amount.to_le_bytes());
            }
        }
        body
    }
}
