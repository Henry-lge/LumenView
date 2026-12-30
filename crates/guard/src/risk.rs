//! Checks of an order that need no network.

use std::collections::BTreeSet;

use lumenview_api::{ApiError, Deal, DealEntry, ErrorCode, OrderKind, OrderRequest, Quote, Result, Side, SymbolInfo};

use crate::Policy;

pub(crate) fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}

pub(crate) fn limit(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::LimitExceeded, message)
}

/// `None`, zero, negative and NaN all mean that the value is not usable.
fn known(value: Option<f64>, what: &str, symbol: &str) -> Result<f64> {
    value
        .filter(|v| v.is_finite() && *v > 0.0)
        .ok_or_else(|| limit(format!("the {what} of {symbol} is unknown, so the order cannot be checked")))
}

pub(crate) fn price(value: f64, what: &str) -> Result<f64> {
    if value.is_finite() && value > 0.0 { Ok(value) } else { Err(invalid(format!("{what} must be a positive number"))) }
}

/// Volume, price and stop loss of a position that exists or may come to exist.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Exposure {
    pub side: Side,
    pub entry: f64,
    pub sl: Option<f64>,
    pub volume: f64,
}

impl Exposure {
    /// The loss if the stop is hit, 0 if the stop already secures a profit.
    pub fn loss(&self, s: &SymbolInfo) -> Result<f64> {
        let sl = self.sl.ok_or_else(|| limit(format!("a position of the AI in {} has no stop loss", s.name)))?;
        let distance = match self.side {
            Side::Buy => self.entry - sl,
            Side::Sell => sl - self.entry,
        };
        value(s, distance.max(0.0), self.volume)
    }

    pub fn margin(&self, s: &SymbolInfo, leverage: u32) -> Result<f64> {
        if leverage == 0 {
            return Err(limit("the leverage of the account is unknown, so the order cannot be checked"));
        }
        Ok(value(s, self.entry, self.volume)? / f64::from(leverage))
    }
}

/// What a price difference is worth in the account's currency.
pub(crate) fn value(s: &SymbolInfo, difference: f64, volume: f64) -> Result<f64> {
    let size = known(s.tick_size, "tick size", &s.name)?;
    let tick = known(s.tick_value, "tick value", &s.name)?;
    let value = difference / size * tick * volume;
    if value.is_finite() { Ok(value) } else { Err(limit("the order cannot be calculated")) }
}

pub(crate) fn volume(s: &SymbolInfo, policy: &Policy, volume: f64) -> Result<()> {
    if !volume.is_finite() || volume <= 0.0 {
        return Err(invalid("volume must be a positive number"));
    }
    let min = known(s.volume_min, "smallest volume", &s.name)?;
    let max = known(s.volume_max, "largest volume", &s.name)?;
    let step = known(s.volume_step, "volume step", &s.name)?;
    const EPS: f64 = 1e-9;
    if let Some(most) = policy.max_volume
        && volume > most + EPS
    {
        return Err(limit(format!("the volume is above the limit of {most} lots")));
    }
    if volume < min - EPS || volume > max + EPS {
        return Err(invalid(format!("the broker accepts {min} to {max} lots of {}", s.name)));
    }
    // The core would round, and rounding up could break a limit.
    let steps = volume / step;
    if (steps - steps.round()).abs() > 1e-6 {
        return Err(invalid(format!("the volume must be a multiple of {step} lots")));
    }
    Ok(())
}

/// The result of the AI in these deals, and the closing orders of which it is
/// not known.
///
/// "Close by" closes two positions against each other with one order, and books
/// the result of both on the deal of either. If one of them belongs to somebody
/// else, a common loss counts in full and a common profit not at all.
pub(crate) fn result_of(deals: &[Deal], owned: impl Fn(&str) -> bool) -> (f64, BTreeSet<String>) {
    let closes_by = |d: &Deal| d.entry == DealEntry::Out && !matches!(d.order.as_str(), "" | "0");
    let mut mixed = BTreeSet::new();
    for d in deals.iter().filter(|d| closes_by(d) && owned(&d.position)) {
        if deals.iter().any(|o| closes_by(o) && o.order == d.order && !owned(&o.position)) {
            mixed.insert(d.order.clone());
        }
    }
    let value = |d: &Deal| d.profit + d.commission + d.swap;
    let is_mixed = |d: &Deal| closes_by(d) && mixed.contains(&d.order);
    let own: f64 = deals.iter().filter(|d| !is_mixed(d) && (owned(&d.position) || owned(&d.order))).map(value).sum();
    let shared: f64 = mixed
        .iter()
        .map(|order| deals.iter().filter(|d| closes_by(d) && d.order == *order).map(value).sum::<f64>())
        // Unlike `min`, this keeps NaN.
        .map(|sum| if sum > 0.0 { 0.0 } else { sum })
        .sum();
    (own + shared, mixed)
}

/// Whether these deals prove that the position is closed completely.
pub(crate) fn is_closed(deals: &[Deal], position: &str, ordered: f64) -> bool {
    let volume =
        |entry| deals.iter().filter(|d| d.position == position && d.entry == entry).map(|d| d.volume).sum::<f64>();
    let (opened, closed) = (volume(DealEntry::In), volume(DealEntry::Out));
    closed > 0.0 && closed + 1e-9 >= if opened > 0.0 { opened } else { ordered }
}

/// A stop order on the wrong side of the market would be filled at once, at a
/// worse price than the one that its risk is calculated with.
pub(crate) fn trigger(kind: OrderKind, side: Side, price: f64, q: &Quote) -> Result<()> {
    let waits = match side {
        Side::Buy => price > q.ask,
        Side::Sell => price < q.bid,
    };
    if matches!(kind, OrderKind::Stop | OrderKind::StopLimit) && !waits {
        return Err(invalid("the price of a stop order must be above the ask for a buy and below the bid for a sell"));
    }
    Ok(())
}

/// The worst case of a new order. The entry of a market order includes the
/// allowed deviation, if there is one, which this also limits.
pub(crate) fn exposure(r: &mut OrderRequest, s: &SymbolInfo, q: &Quote, policy: &Policy) -> Result<Exposure> {
    if r.sl.is_none() && policy.needs_stop_loss() {
        return Err(limit("the limits of the user only allow orders with a stop loss"));
    }
    if let Some(sl) = r.sl {
        price(sl, "sl")?;
    }
    if let Some(tp) = r.tp {
        price(tp, "tp")?;
    }
    if (r.kind == OrderKind::StopLimit) != r.stop_limit_price.is_some() {
        return Err(invalid("stopLimitPrice belongs to stopLimit orders and only to them"));
    }
    if (r.kind == OrderKind::Market) == r.price.is_some() {
        return Err(invalid("price is required for pending orders and not allowed for market orders"));
    }
    r.max_deviation_points = match (r.max_deviation_points, policy.max_deviation_points) {
        (Some(asked), Some(most)) => Some(asked.min(most)),
        (asked, most) => asked.or(most),
    };

    let (entry, stop_reference) = match (r.kind, r.price, r.stop_limit_price) {
        (OrderKind::Market, ..) => {
            let slip = f64::from(r.max_deviation_points.unwrap_or(0)) * 10f64.powi(-(s.digits as i32));
            match r.side {
                Side::Buy => (price(q.ask, "the ask")? + slip, price(q.bid, "the bid")?),
                Side::Sell => (price(q.bid, "the bid")? - slip, price(q.ask, "the ask")?),
            }
        }
        (_, Some(trigger), limit) => {
            price(trigger, "price")?;
            let entry = price(limit.unwrap_or(trigger), "stopLimitPrice")?;
            (entry, entry)
        }
        (_, None, _) => return Err(invalid("price is required for pending orders")),
    };
    let wrong_side = r.sl.is_some_and(|sl| match r.side {
        Side::Buy => sl >= stop_reference,
        Side::Sell => sl <= stop_reference,
    });
    if wrong_side {
        return Err(invalid("the stop loss must be below the price of a buy and above the price of a sell"));
    }
    Ok(Exposure { side: r.side, entry, sl: r.sl, volume: r.volume })
}
