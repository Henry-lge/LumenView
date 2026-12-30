//! Numbers of the protocol that a server has to know by name, and ways to build
//! lists that only other servers would send.

use lv_mt5::wire::{OrderRecord, PositionRecord, lots_to_units};

/// What a trade request asks for.
pub mod action {
    pub const INSTANT: u32 = 2;
    pub const MARKET: u32 = 3;
    pub const EXCHANGE: u32 = 4;
    pub const PLACE: u32 = 5;
    pub const SET_STOPS: u32 = 6;
    pub const REVISE: u32 = 7;
    pub const CANCEL: u32 = 8;
}

/// The kinds of orders. Positions and deals only have the first two.
pub mod kind {
    pub const BUY: u32 = 0;
    pub const SELL: u32 = 1;
    pub const BUY_LIMIT: u32 = 2;
    pub const SELL_LIMIT: u32 = 3;
    pub const BUY_STOP: u32 = 4;
    pub const SELL_STOP: u32 = 5;
    pub const BUY_STOP_LIMIT: u32 = 6;
    pub const SELL_STOP_LIMIT: u32 = 7;
}

/// Executes as much as possible of an order.
pub(crate) const FILL_PARTLY: u32 = 1;

/// The volume of so many lots in a message, 0 if that is no volume.
pub fn units(lots: f64) -> u64 {
    lots_to_units(lots).unwrap_or(0)
}

/// How many zero bytes a list has for each position, and in some layouts for
/// each order.
pub(crate) const ZEROS: usize = 12;

/// Where a list of positions and orders has its zero bytes. A real server was
/// seen to use [`ListLayout::End`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListLayout {
    /// Behind the positions.
    Between,
    /// Behind the orders, but only as many as there are positions.
    End,
    /// Behind the positions for them, behind the orders for those.
    BetweenAndEnd,
    /// Behind the orders for both.
    EndForAll,
    /// Nowhere.
    Without,
}

impl ListLayout {
    pub const ALL: [Self; 5] = [Self::Between, Self::End, Self::BetweenAndEnd, Self::EndForAll, Self::Without];

    /// Puts the records together.
    pub(crate) fn join(self, positions: &[PositionRecord], orders: &[OrderRecord]) -> Vec<u8> {
        let (for_positions, for_orders) = (positions.len() * ZEROS, orders.len() * ZEROS);
        let (behind_positions, behind_orders) = match self {
            Self::Between => (for_positions, 0),
            Self::End => (0, for_positions),
            Self::BetweenAndEnd => (for_positions, for_orders),
            Self::EndForAll => (0, for_positions + for_orders),
            Self::Without => (0, 0),
        };
        let mut out = (positions.len() as u32).to_le_bytes().to_vec();
        out.extend(positions.iter().flat_map(PositionRecord::write));
        out.resize(out.len() + behind_positions, 0);
        out.extend((orders.len() as u32).to_le_bytes());
        out.extend(orders.iter().flat_map(OrderRecord::write));
        out.resize(out.len() + behind_orders, 0);
        out
    }
}
