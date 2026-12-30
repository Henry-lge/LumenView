use serde::Serialize;

use crate::{Abilities, Book, Support, Volume};

/// What a tool is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Need {
    /// Structure, sweeps, levels.
    Candles,
    /// Spread and speed.
    Quotes,
    /// Volume profile, VWAP.
    Volume,
    /// Delta, footprint, dots.
    Sides,
    /// Heatmap, imbalance.
    Book,
    /// Stops and icebergs.
    Orders,
    Sentiment,
}

/// Why something is only an approximation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Guess {
    /// Volume counts changes of the price.
    TickVolume,
    /// Nobody knows what the volume counts.
    UnclearVolume,
    /// Buyers and sellers are guessed from the direction of the price.
    TickRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    Ready,
    Approximate(Guess),
    /// The source does not have it.
    Missing,
    /// The source may have it, but nobody has checked.
    Unmeasured,
    /// The source has it, this program has no such tool yet.
    NotBuilt,
}

impl Need {
    pub fn of(self, a: &Abilities) -> Access {
        match self {
            Self::Candles => plain(a.candles),
            Self::Quotes => plain(a.quotes),
            Self::Sentiment => plain(a.sentiment),
            Self::Volume => match a.volume {
                Volume::Traded => Access::Ready,
                Volume::Ticks => Access::Approximate(Guess::TickVolume),
                Volume::Unclear => Access::Approximate(Guess::UnclearVolume),
                Volume::No => Access::Missing,
            },
            // Quotes tell a direction, so a guess is always possible with them.
            Self::Sides => match (a.sides, a.quotes) {
                (Support::Yes, _) => Access::Ready,
                (_, Support::Yes) => Access::Approximate(Guess::TickRule),
                (sides, _) => plain(sides),
            },
            Self::Book => match a.book {
                Book::Levels(2..) => Access::Ready,
                Book::Unmeasured => Access::Unmeasured,
                Book::Levels(_) | Book::No => Access::Missing,
            },
            // There is no approximation of these.
            Self::Orders => match a.orders {
                Support::Yes => Access::NotBuilt,
                other => plain(other),
            },
        }
    }
}

fn plain(s: Support) -> Access {
    match s {
        Support::Yes => Access::Ready,
        Support::No => Access::Missing,
        Support::Unmeasured => Access::Unmeasured,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: Abilities = Abilities {
        quotes: Support::No,
        candles: Support::No,
        volume: Volume::No,
        book: Book::No,
        orders: Support::No,
        sides: Support::No,
        sentiment: Support::No,
    };

    #[test]
    fn nothing_opens_nothing() {
        for need in [Need::Candles, Need::Quotes, Need::Volume, Need::Sides, Need::Book, Need::Orders, Need::Sentiment]
        {
            assert_eq!(need.of(&NOTHING), Access::Missing, "{need:?}");
        }
    }

    #[test]
    fn guesses_are_marked() {
        let quotes = Abilities { quotes: Support::Yes, volume: Volume::Ticks, ..NOTHING };
        assert_eq!(Need::Sides.of(&quotes), Access::Approximate(Guess::TickRule));
        assert_eq!(Need::Volume.of(&quotes), Access::Approximate(Guess::TickVolume));
        let real = Abilities { sides: Support::Yes, volume: Volume::Traded, ..quotes };
        assert_eq!((Need::Sides.of(&real), Need::Volume.of(&real)), (Access::Ready, Access::Ready));
    }

    #[test]
    fn the_best_price_is_no_book_and_orders_stay_closed() {
        let one = Abilities { book: Book::Levels(1), orders: Support::Yes, ..NOTHING };
        assert_eq!(Need::Book.of(&one), Access::Missing);
        assert_eq!(Need::Book.of(&Abilities { book: Book::Levels(10), ..one }), Access::Ready);
        assert_eq!(Need::Book.of(&Abilities { book: Book::Unmeasured, ..one }), Access::Unmeasured);
        assert_eq!(Need::Orders.of(&one), Access::NotBuilt);
    }
}
