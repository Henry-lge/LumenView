//! Sending orders.
//!
//! An error from any function here means that **nothing was sent**. Once
//! something may have been sent, the result is an [`Outcome`]. Each call sends
//! at most one request and never repeats it.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::OwnedMutexGuard;
use tokio::time::{Instant, timeout, timeout_at};

use crate::error::{Error, Result};
use crate::ledger::action;
use crate::model::{
    Execution, NewOrder, OrderPrice, Outcome, PendingKind, PendingOrder, Position, Side, Terms,
};
use crate::session::{Build, Catalog, LastCheck, View, no_connection};
use crate::terminal::{Core, Terminal};
use crate::wire::{TradeRequest, comment, lots_to_units};

/// A new order gives up if its turn does not come within this time.
const TURN: Duration = Duration::from_secs(3);
const PRICE: Duration = Duration::from_secs(2);
const DEVIATION: u32 = 30;

/// Values for [`TradeRequest::purpose`].
const OPENS: u32 = 2;
const CLOSES: u32 = 3;

const FILL_ALL: u32 = 0;
const FILL_PARTLY: u32 = 1;
const FILL_REST_STAYS: u32 = 2;

/// Whether a request may wait behind others.
#[derive(Clone, Copy, PartialEq)]
enum Patience {
    /// A new order: the market moves on.
    Short,
    /// Closing and changing: it has to happen, even if a little later.
    Long,
}

impl Terminal {
    /// Sends a new order.
    ///
    /// Fails with [`Error::Busy`] if it had to wait longer than 3 s for others.
    pub async fn submit(&self, order: &NewOrder) -> Result<Outcome> {
        self.submit_checked(order, None).await
    }

    /// Like [`Terminal::submit`], with a last look at the positions.
    pub async fn submit_checked(
        &self,
        order: &NewOrder,
        check: Option<LastCheck>,
    ) -> Result<Outcome> {
        let request = TradeRequest {
            symbol: order.symbol.as_str().into(),
            volume: units(order.lots)?,
            purpose: OPENS,
            stop_loss: optional_price(order.stop_loss, "the stop loss")?,
            take_profit: optional_price(order.take_profit, "the take profit")?,
            comment: comment(&order.comment),
            ..Default::default()
        };
        let sides = |buy, sell| if order.side == Side::Buy { buy } else { sell };
        let (kind, price, limit_price) = match order.price {
            OrderPrice::Market { deviation } => {
                let request = TradeRequest {
                    kind: order.side.number(),
                    deviation: deviation.unwrap_or(DEVIATION),
                    ..request
                };
                let name = order.symbol.clone();
                let build = move |way: Way| -> Build {
                    Box::new(move |view, catalog| at_market(request, way, &name, view, catalog))
                };
                return self
                    .core
                    .at_market(&order.symbol, order.side, Patience::Short, check, build)
                    .await;
            }
            OrderPrice::Limit(price) => (
                sides(PendingKind::BuyLimit, PendingKind::SellLimit),
                price,
                0.0,
            ),
            OrderPrice::Stop(price) => (
                sides(PendingKind::BuyStop, PendingKind::SellStop),
                price,
                0.0,
            ),
            OrderPrice::StopLimit { stop, limit } => (
                sides(PendingKind::BuyStopLimit, PendingKind::SellStopLimit),
                stop,
                positive(limit, "the limit price")?,
            ),
        };
        let mut request = TradeRequest {
            action: action::PLACE,
            kind: kind.number(),
            filling: FILL_REST_STAYS,
            price: positive(price, "the price")?,
            limit_price,
            ..request
        };
        let turn = self.core.turn(Patience::Short).await?;
        let build: Build = Box::new(move |_, catalog| {
            request.digits = known(catalog, &request.symbol)?.digits;
            Ok(request)
        });
        self.core.current()?.trade(build, check, turn).await
    }

    /// Closes a position or, with `lots`, a part of it.
    pub async fn close_out(
        &self,
        position: &Position,
        lots: Option<f64>,
        deviation: Option<u32>,
    ) -> Result<Outcome> {
        self.close_out_checked(position, lots, deviation, None)
            .await
    }

    /// Like [`Terminal::close_out`], with a last look at the positions.
    pub async fn close_out_checked(
        &self,
        position: &Position,
        lots: Option<f64>,
        deviation: Option<u32>,
        check: Option<LastCheck>,
    ) -> Result<Outcome> {
        let wanted = lots.map(units).transpose()?;
        let side = position.side.opposite();
        let given = position.clone();
        let build = move |way: Way| -> Build {
            Box::new(move |view, catalog| {
                let position = latest_position(view, &given)?;
                let open = units(position.lots)?;
                let volume = wanted.unwrap_or(open);
                if volume > open {
                    return Err(Error::InvalidInput(
                        "the position is smaller than that".into(),
                    ));
                }
                let request = TradeRequest {
                    symbol: position.symbol.as_str().into(),
                    kind: side.number(),
                    volume,
                    purpose: CLOSES,
                    position: position.ticket,
                    deviation: deviation.unwrap_or(DEVIATION),
                    // The rest of the position would lose its comment without this.
                    comment: comment(&position.comment),
                    ..Default::default()
                };
                at_market(request, way, &position.symbol, view, catalog)
            })
        };
        self.core
            .at_market(&position.symbol, side, Patience::Long, check, build)
            .await
    }

    /// Sets stop loss and take profit of a position, both at once. `None`
    /// takes a stop away.
    pub async fn set_stops(
        &self,
        position: &Position,
        stop_loss: Option<f64>,
        take_profit: Option<f64>,
        check: Option<LastCheck>,
    ) -> Result<Outcome> {
        let stop_loss = optional_price(stop_loss, "the stop loss")?;
        let take_profit = optional_price(take_profit, "the take profit")?;
        let given = position.clone();
        let turn = self.core.turn(Patience::Long).await?;
        let build: Build = Box::new(move |view, catalog| {
            let position = latest_position(view, &given)?;
            let instrument = known(catalog, &position.symbol)?;
            // Only for the record: nothing is executed at this price.
            let live = view.order_price(instrument.number, position.side.opposite());
            let price = live
                .or(position.current_price)
                .unwrap_or(position.open_price);
            Ok(TradeRequest {
                action: action::STOPS,
                symbol: position.symbol.as_str().into(),
                volume: units(position.lots)?,
                digits: instrument.digits,
                kind: position.side.number(),
                price,
                stop_loss,
                take_profit,
                position: position.ticket,
                ..Default::default()
            })
        });
        self.core.current()?.trade(build, check, turn).await
    }

    /// Changes a pending order to the prices and the validity in `order`.
    ///
    /// Fails if a stop, the limit price or the validity in `order` is not known:
    /// what a change leaves out would be taken away. If the server's own stop is
    /// not known, `order` has to name a price for it, and [`Stop::None`](crate::model::Stop::None) is
    /// refused. To say that there shall be none, use [`Terminal::revise_exactly`].
    pub async fn revise(&self, order: &PendingOrder) -> Result<Outcome> {
        self.change_pending(order, revision(order)?, false).await
    }

    /// Like [`Terminal::revise`], but [`Stop::None`](crate::model::Stop::None) in `order` means "no stop" on
    /// purpose, whatever the server has. An existing stop is taken away.
    ///
    /// A stop that was not named must stay [`Stop::Unknown`](crate::model::Stop::Unknown) or [`Stop::Missing`](crate::model::Stop::Missing)
    /// in `order`. Then this fails as well, and nothing is sent.
    pub async fn revise_exactly(&self, order: &PendingOrder) -> Result<Outcome> {
        self.change_pending(order, revision(order)?, true).await
    }

    /// Cancels a pending order.
    pub async fn withdraw(&self, order: &PendingOrder) -> Result<Outcome> {
        // Nothing of the order stays, so unknown values do no harm here.
        let (validity, expiry) = order.validity.write().unwrap_or((0, 0));
        let request = TradeRequest {
            action: action::CANCEL,
            symbol: order.symbol.as_str().into(),
            volume: units(order.lots_start)?,
            order: order.ticket,
            kind: order.kind.number(),
            validity,
            price: order.price,
            limit_price: order.limit_price.unwrap_or(0.0),
            stop_loss: order.stop_loss.write().unwrap_or(0.0),
            take_profit: order.take_profit.write().unwrap_or(0.0),
            comment: comment(&order.comment),
            expiry,
            ..Default::default()
        };
        self.change_pending(order, request, true).await
    }

    async fn change_pending(
        &self,
        order: &PendingOrder,
        mut request: TradeRequest,
        none_is_meant: bool,
    ) -> Result<Outcome> {
        if order.ticket == 0 {
            return Err(Error::InvalidInput("the order has no ticket".into()));
        }
        let turn = self.core.turn(Patience::Long).await?;
        let build: Build = Box::new(move |view, catalog| {
            request.digits = known(catalog, &request.symbol)?.digits;
            let existing = view.ledger.order(request.order);
            if existing.is_none() && view.ledger.uncertainty().is_none() {
                return Err(Error::InvalidInput("the order is not open any more".into()));
            }
            if let Some(existing) = existing.filter(|_| !none_is_meant) {
                // "None" could also mean that the caller never knew of it.
                for (known, new, what) in [
                    (existing.stop_loss, request.stop_loss, "the stop loss"),
                    (existing.take_profit, request.take_profit, "the take profit"),
                ] {
                    if new == 0.0 && known.write().is_none() {
                        return Err(unknown(what));
                    }
                }
            }
            Ok(request)
        });
        self.core.current()?.trade(build, None, turn).await
    }
}

fn unknown(what: &str) -> Error {
    Error::InvalidInput(format!("{what} of the order is not known"))
}

fn revision(order: &PendingOrder) -> Result<TradeRequest> {
    Ok(TradeRequest {
        action: action::REVISE,
        ..pending_request(order)?
    })
}

/// All values of a pending order, if every one of them is known.
fn pending_request(order: &PendingOrder) -> Result<TradeRequest> {
    let (validity, expiry) = order
        .validity
        .write()
        .ok_or_else(|| unknown("the validity"))?;
    let limit_price = match order.limit_price {
        Some(limit) if order.kind.has_limit() => positive(limit, "the limit price")?,
        None if order.kind.has_limit() => return Err(unknown("the limit price")),
        _ => 0.0,
    };
    Ok(TradeRequest {
        symbol: order.symbol.as_str().into(),
        volume: units(order.lots_start)?,
        order: order.ticket,
        kind: order.kind.number(),
        validity,
        price: positive(order.price, "the price")?,
        limit_price,
        stop_loss: order
            .stop_loss
            .write()
            .ok_or_else(|| unknown("the stop loss"))?,
        take_profit: order
            .take_profit
            .write()
            .ok_or_else(|| unknown("the take profit"))?,
        comment: comment(&order.comment),
        expiry,
        ..Default::default()
    })
}

/// How a symbol wants its market orders.
struct Way {
    action: u32,
    filling: u32,
    /// Largest volume in units, for instant execution.
    most: Option<u64>,
}

impl Way {
    fn of(terms: &Terms) -> Result<Self> {
        let filling = if terms.fill_partly {
            FILL_PARTLY
        } else if terms.fill_all {
            FILL_ALL
        } else {
            FILL_REST_STAYS
        };
        match terms.execution {
            Some(Execution::Market) => Ok(Self {
                action: action::MARKET,
                filling,
                most: None,
            }),
            Some(Execution::Exchange) => Ok(Self {
                action: action::EXCHANGE,
                filling,
                most: None,
            }),
            Some(Execution::Instant) => Ok(Self {
                action: action::INSTANT,
                filling: FILL_ALL,
                // Without a known limit, no volume is small enough.
                most: Some(terms.instant_lots_max.and_then(lots_to_units).unwrap_or(0)),
            }),
            Some(Execution::Request) => Err(Error::NotTradable(
                "the broker names prices only on request".into(),
            )),
            None => Err(Error::NotTradable(
                "the way of execution is not known".into(),
            )),
        }
    }
}

/// Completes a market order with the price of this moment.
fn at_market(
    request: TradeRequest,
    way: Way,
    name: &str,
    view: &View,
    catalog: &Catalog,
) -> Result<TradeRequest> {
    if way.most.is_some_and(|most| request.volume > most) {
        return Err(Error::NotTradable(
            "the volume is too large for instant execution".into(),
        ));
    }
    let instrument = known(catalog, name)?;
    let price = view
        .order_price(instrument.number, Side::from_number(request.kind))
        .ok_or_else(|| Error::NoPrice(name.to_string()))?;
    Ok(TradeRequest {
        action: way.action,
        filling: way.filling,
        digits: instrument.digits,
        price,
        ..request
    })
}

/// The position as it is now, or as the caller knows it if that is not certain.
fn latest_position(view: &View, given: &Position) -> Result<Position> {
    if given.ticket == 0 {
        return Err(Error::InvalidInput("the position has no ticket".into()));
    }
    let latest = view.ledger.position(given.ticket);
    if view.ledger.uncertainty().is_some() {
        return Ok(given.clone());
    }
    // Without this, a late order to close could open a new position.
    let latest =
        latest.ok_or_else(|| Error::InvalidInput("the position is not open any more".into()))?;
    if (latest.side, &latest.symbol) != (given.side, &given.symbol) {
        return Err(Error::InvalidInput(
            "the position is a different one now".into(),
        ));
    }
    Ok(latest.clone())
}

fn known<'a>(catalog: &'a Catalog, name: &str) -> Result<&'a crate::model::Instrument> {
    catalog
        .named(name)
        .ok_or_else(|| Error::UnknownSymbol(name.to_string()))
}

fn is_price(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

fn positive(value: f64, what: &str) -> Result<f64> {
    if is_price(value) {
        Ok(value)
    } else {
        Err(Error::InvalidInput(format!(
            "{what} has to be a number above 0"
        )))
    }
}

fn optional_price(value: Option<f64>, what: &str) -> Result<f64> {
    value.map_or(Ok(0.0), |value| positive(value, what))
}

fn units(lots: f64) -> Result<u64> {
    lots_to_units(lots)
        .ok_or_else(|| Error::InvalidInput("the volume has to be a number above 0".into()))
}

impl Core {
    /// Waits until no other request is under way.
    async fn turn(&self, patience: Patience) -> Result<OwnedMutexGuard<()>> {
        // Held by a login that is being replaced on purpose, but not during an
        // interruption. So this never waits for a broken connection.
        let turn = self.turn.clone().lock_owned();
        match patience {
            Patience::Short => timeout(TURN, turn).await.map_err(|_| Error::Busy),
            Patience::Long => Ok(turn.await),
        }
    }

    /// Sends an order that is executed at once.
    async fn at_market(
        self: &Arc<Self>,
        symbol: &str,
        side: Side,
        patience: Patience,
        check: Option<LastCheck>,
        build: impl FnOnce(Way) -> Build,
    ) -> Result<Outcome> {
        let turn = self.turn(patience).await?;
        let session = self.current()?;
        let number = known(session.catalog(), symbol)?.number;
        let _need = self.need(symbol);
        let way = Way::of(&self.terms_for_order(&session, symbol).await?)?;
        let until = Instant::now() + PRICE;
        let mut quoted = self.hub.quoted.subscribe();
        loop {
            quoted.borrow_and_update();
            if session.view().order_price(number, side).is_some() {
                break;
            }
            tokio::select! {
                changed = timeout_at(until, quoted.changed()) => {
                    if changed.is_err() {
                        return Err(Error::NoPrice(symbol.to_string()));
                    }
                }
                _ = session.ended() => {
                    return Err(self.current().err().unwrap_or_else(no_connection));
                }
            }
        }
        session.trade(build(way), check, turn).await
    }
}
