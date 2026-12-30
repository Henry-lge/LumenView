//! Trade requests and their results.

use super::Malformed;
use super::field::{Field, Reader, Text, record};

record! {
    /// A trade request, command 12.
    TradeRequest[248] {
        /// Own random number, not 0. It returns in the result.
        0 => number: u32,
        /// 2 instant, 3 market, 4 exchange, 5 place, 6 stops, 7 change, 8 cancel.
        4 => action: u32,
        /// Symbol.
        8 => symbol: Text<64>,
        /// Volume in units.
        72 => volume: u64,
        /// Digits of the symbol.
        80 => digits: u32,
        /// Ticket of the pending order to change or cancel.
        84 => order: u64,
        /// Kind of the order, 0 to 7.
        92 => kind: u32,
        /// 0 all or nothing, 1 as much as possible, 2 the rest stays.
        96 => filling: u32,
        /// Validity as in an order record.
        100 => validity: u32,
        /// 2 for a new order, 3 for one that closes, 0 for changes.
        104 => purpose: u32,
        /// Price.
        112 => price: f64,
        /// Limit price of a stop limit order.
        120 => limit_price: f64,
        /// Stop loss, 0 for none.
        128 => stop_loss: f64,
        /// Take profit, 0 for none.
        136 => take_profit: f64,
        /// Allowed deviation in points.
        144 => deviation: u32,
        /// Comment.
        164 => comment: Text<64>,
        /// Position to close or to change.
        228 => position: u64,
        /// Expiry, if the validity needs one.
        244 => expiry: u32,
    }
}

/// Result part of command 19.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TradeResult {
    /// Return code, see [`classify`].
    pub code: u32,
    /// Deal, 0 for none. Only a deal means that something was executed.
    pub deal: u64,
    /// Order ticket. For a new position it is also the position's ticket.
    pub order: u64,
    /// Executed volume in units.
    pub volume: u64,
    /// Price.
    pub price: f64,
    /// Comment of the server; empty if the message ends before it.
    pub comment: Text<64>,
}

const RESULT_MIN: usize = 36;
const RESULT_COMMENT: usize = 64;

/// Reads command 19: the request it belongs to, and the result.
pub fn read_result(body: &[u8]) -> Result<(TradeRequest, TradeResult), Malformed> {
    let mut reader = Reader::new(body);
    reader.bytes(4)?;
    let request = TradeRequest::read(reader.bytes(TradeRequest::SIZE)?)
        .ok_or_else(|| Malformed::new("the result ends inside the request"))?;
    let at = 4 + TradeRequest::SIZE;
    let result = &body[at..];
    if result.len() < RESULT_MIN {
        return Err(Malformed::new("the result of a trade is too short"));
    }
    Ok((
        request,
        TradeResult {
            code: u32::get(&result[0..4]),
            deal: u64::get(&result[4..12]),
            order: u64::get(&result[12..20]),
            volume: u64::get(&result[20..28]),
            price: f64::get(&result[28..36]),
            comment: result
                .get(RESULT_COMMENT..RESULT_COMMENT + 64)
                .map(Text::get)
                .unwrap_or_default(),
        },
    ))
}

/// Builds command 19.
pub fn write_result(request: &TradeRequest, result: &TradeResult) -> Vec<u8> {
    let mut body = vec![0; 4];
    body.extend(request.write());
    let mut tail = vec![0; RESULT_COMMENT + 64];
    result.code.put(&mut tail[0..4]);
    result.deal.put(&mut tail[4..12]);
    result.order.put(&mut tail[12..20]);
    result.volume.put(&mut tail[20..28]);
    result.price.put(&mut tail[28..36]);
    result.comment.put(&mut tail[RESULT_COMMENT..]);
    body.extend(tail);
    body
}

/// Reads the code in the answer to command 12, if there is one.
pub fn read_short_answer(body: &[u8]) -> Option<u32> {
    body.get(..4).map(u32::get).filter(|code| *code != 0)
}

/// What a return code says about a trade request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeClass {
    /// The result follows.
    UnderWay,
    /// Accepted. Only a deal means that something was executed.
    Success,
    /// Certainly nothing was executed.
    Refused,
    /// Nobody knows what happened.
    Unclear,
}

/// Sorts a return code.
pub fn classify(code: u32) -> CodeClass {
    match code {
        10001..=10003 | 10028 => CodeClass::UnderWay,
        10008..=10010 | 11001 => CodeClass::Success,
        10004 | 10006 | 10007 | 10013..=10027 | 10029 | 10030 | 10032..=10036 | 10038..=10046 => {
            CodeClass::Refused
        }
        _ => CodeClass::Unclear,
    }
}
