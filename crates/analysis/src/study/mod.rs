//! Tools that need more than the candles of one chart: several symbols, months
//! of history, single ticks, or the user's own trades.
//!
//! Every answer has a [`Basis`]: what it was made of, and why it may only be an
//! approximation. The interface has to show that.

mod activity;
mod anchored;
mod dataset;
mod divergence;
mod equity;
mod exposure;
mod market;
mod math;
mod pairs;
mod regime;
mod run;
mod setups;
mod stats;
#[cfg(test)]
mod tests;
mod ticks;
mod trades;
mod volatility;

pub(crate) use activity::efforts;
pub use activity::*;
pub use anchored::*;
pub use dataset::*;
pub use divergence::*;
pub use equity::*;
pub use exposure::*;
pub use market::*;
pub use pairs::*;
pub use regime::*;
pub(crate) use run::Studies;
pub use run::*;
pub use setups::*;
pub use stats::*;
pub use ticks::*;
pub use trades::*;
pub use volatility::*;

use lumenview_api::{Candle, Timeframe};

use crate::types::types;

types! {
    #[derive(Copy, Eq, Hash)]
    enum Source { Candles, Ticks, Trades, Positions }

    /// Why a result is only an approximation.
    #[derive(Copy, Eq, Hash)]
    enum Caveat {
        /// Volume counts price changes. Nobody tells what was really traded.
        TickVolume,
        /// The volume of a candle was spread evenly over its range.
        SpreadOverRange,
        /// Who bought and who sold is guessed from the direction of the price.
        TickRule,
        /// Before the recording it is guessed from where a candle closed within its range.
        CandleRule,
        /// Only what this program has seen itself, also in earlier runs if it keeps an archive. The broker has no history of ticks.
        RecordedOnly,
        /// Some of the recording is missing, for example after an outage.
        Gaps,
        /// Only today's distance of the broker's clock to UTC is known. Older sessions can be an hour off.
        ClockShift,
        /// A statistical estimate from the past.
        Estimate,
        /// Too few cases to rely on.
        FewSamples,
        /// Candles are made of bids, so the spread of purchases and sales is not in them.
        BidOnly,
        /// The candles in which a trade began and ended also hold prices from before and after it.
        CoarseEdges,
        /// Only results of closed trades count, not how far they were in loss meanwhile. The real risk is higher.
        NoFloatingLoss,
        /// The currencies were read from the name of the symbol.
        FromName,
    }

    struct Basis {
        pub source: Source,
        /// Of the candles.
        pub timeframe: Option<Timeframe>,
        /// On the broker's clock.
        pub from: Option<i64>,
        pub to: Option<i64>,
        /// Candles, ticks, trades or positions.
        pub count: usize,
        /// Empty: exact, as far as the broker's data is.
        pub caveats: Vec<Caveat>,
    }
}

impl Basis {
    fn candles(tf: Timeframe, c: &[Candle], caveats: &[Caveat]) -> Self {
        Self {
            source: Source::Candles,
            timeframe: Some(tf),
            from: c.first().map(|k| k.time),
            to: c.last().map(|k| k.time + crate::levels::length(tf)),
            count: c.len(),
            caveats: caveats.to_vec(),
        }
    }

    fn few(mut self, few: bool) -> Self {
        if few {
            self.caveats.push(Caveat::FewSamples);
        }
        self
    }
}
