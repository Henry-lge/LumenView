//! Sends orders. Nothing leaves without passing the checks here, nothing is
//! sent twice, and what is unclear is looked up instead of repeated.

use std::sync::Weak;
use std::time::Duration;

use async_trait::async_trait;
use lumenview_api::*;
use tokio::time::{sleep, timeout};

use crate::api::{error, from_mt5, invalid};
use crate::app::{App, Inner, Session, now_ms};
use crate::journal::{Begin, Entry};
use crate::mt5::{
    self, Client, DealEntry, Holdings, MarginMode, OrderPrice, Position, Reply, Stop, StopExt, Terms, TradingMode, code,
};
use crate::portfolio::Checking;

type Result<T> = lumenview_api::Result<T>;

/// How long a market order waits for a current price.
const PRICE_LIMIT: Duration = Duration::from_secs(5);
/// How long an order may be held against the rules of the user.
const GATE_LIMIT: Duration = Duration::from_secs(1);
/// Pauses before looking for the outcome of an unclear order. Looks that fail
/// do not count.
const LOOKS: [u64; 4] = [1, 2, 5, 15];
/// The longest comment MT5 keeps.
const MAX_COMMENT: usize = 31;
/// After this many looks that failed, a ticket is free again. Its next change
/// needs certain positions anyway.
const MAX_FAILED_LOOKS: u32 = 60;
const AFTER_FAILED_LOOK: u64 = 5;
const DAY: i64 = 86_400;

/// Why no orders can be sent, as a code for the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Blocked {
    /// The server has not told anything about the account yet.
    NoAccount,
    /// The password only allows reading, or the broker stopped trading.
    ReadOnly,
    /// Orders would melt into positions of other programs.
    NotHedging,
}

/// Rules of the user for new orders, whoever sends them. What changes or ends
/// something that exists never comes by here.
#[async_trait]
pub trait Gate: Send + Sync {
    /// An error means that the order is not sent. It has to come soon, and
    /// must not place orders itself: the next one waits for this one.
    async fn check(&self, account_id: &str, by: &Actor, order: &OrderRequest) -> Result<()>;
}

/// Only what the server itself says about the account counts.
pub(crate) fn blocked(account: Option<&mt5::Account>) -> Option<Blocked> {
    match account {
        None => Some(Blocked::NoAccount),
        Some(a) if !a.trading_allowed => Some(Blocked::ReadOnly),
        Some(a) => (a.margin_mode != MarginMode::Hedging).then_some(Blocked::NotHedging),
    }
}

/// An error before anything was sent.
fn not_sent(e: mt5::Error) -> ApiError {
    let e = from_mt5(e);
    match e.code {
        ErrorCode::NotConnected | ErrorCode::Timeout | ErrorCode::Protocol | ErrorCode::Internal => {
            ApiError { code: ErrorCode::NotSent, ..e }
        }
        _ => e,
    }
}

fn round_to(value: f64, step: f64, digits: u32) -> f64 {
    let scale = 10f64.powi(digits as i32);
    ((value / step).round() * step * scale).round() / scale
}

/// Whole steps, never more than asked for.
fn lots_down(value: f64, step: f64) -> f64 {
    let raw = ((value / step) + 1e-6).floor() * step;
    (raw * 1e8).round() / 1e8
}

fn same_lots(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-7
}

fn price(value: Option<f64>, tick: f64, digits: u32) -> Result<Option<f64>> {
    let Some(v) = value else { return Ok(None) };
    let rounded = if v.is_finite() { round_to(v, tick, digits) } else { 0.0 };
    if rounded > 0.0 { Ok(Some(rounded)) } else { Err(invalid("prices must be positive")) }
}

/// Stop loss and take profit.
pub(crate) type Stops = (Stop, Stop);

/// What is certain about the stops of a ticket, given what the server last
/// confirmed to us. A stop that it accepted and then lists as "none" may have
/// been removed by someone else, or the list is not to be trusted.
fn settled(confirmed: Option<&Stops>, sl: Stop, tp: Stop) -> (Stop, Stop) {
    let one = |listed, confirmed| match (listed, confirmed) {
        (Stop::Unknown, Some(c)) => c,
        (Stop::Missing, _) => Stop::Unknown,
        (Stop::None, Some(Stop::At(_) | Stop::Unknown)) => Stop::Unknown,
        _ => listed,
    };
    (one(sl, confirmed.map(|c| c.0)), one(tp, confirmed.map(|c| c.1)))
}

/// After a change that may have happened. What was and stays absent is certain.
fn doubtful(old: Stop, new: Stop) -> Stop {
    if old == Stop::None && new == Stop::None { Stop::None } else { Stop::Unknown }
}

/// The value to send. All of them go out with every change, so an unknown one
/// has to be chosen by the user.
fn change(change: Change, old: Stop, tick: f64, digits: u32) -> Result<Option<f64>> {
    match change {
        Change::Keep => old.known().ok_or_else(|| {
            invalid("the server does not tell stop loss or take profit, so set or clear both, nothing was sent")
        }),
        Change::Clear => Ok(None),
        Change::Set(v) => price(Some(v), tick, digits),
    }
}

/// Whether the new stop loss is certainly closer to the profit than the old one.
fn tighter(new: Change, p: &Position, tick: f64, digits: u32) -> Result<()> {
    let Change::Set(new) = new else {
        return Err(invalid("onlyTighter needs a new stop loss"));
    };
    let new = price(Some(new), tick, digits)?;
    let (Some(old), Some(_)) = (p.stop_loss.known(), p.take_profit.known()) else {
        let why = "the server does not tell stop loss or take profit, nothing was sent";
        return Err(error(ErrorCode::Unconfirmed, why));
    };
    let old = old.map(|old| round_to(old, tick, digits));
    if let (Some(new), Some(old)) = (new, old)
        && if p.side == mt5::Side::Buy { new <= old } else { new >= old }
    {
        return Err(error(ErrorCode::NotTighter, "the stop loss is already as tight or tighter, nothing was sent"));
    }
    Ok(())
}

/// Stops on the wrong side would close the position at once.
fn check_stops(side: Side, at: f64, sl: Option<f64>, tp: Option<f64>) -> Result<()> {
    let (below, above) = if side == Side::Buy { (sl, tp) } else { (tp, sl) };
    if below.is_some_and(|p| p >= at) || above.is_some_and(|p| p <= at) {
        return Err(invalid("stop loss or take profit is on the wrong side of the price"));
    }
    Ok(())
}

/// What the checks made of a request.
fn build(o: &OrderRequest, spec: &Terms, digits: u32, quote: Option<&Quote>, tag: &str) -> Result<mt5::Order> {
    let missing = || invalid("the broker does not tell the contract details of this symbol");
    let tick = spec.tick_size.ok_or_else(missing)?;
    let (min, max, step) =
        (spec.lots_min.ok_or_else(missing)?, spec.lots_max.ok_or_else(missing)?, spec.lots_step.ok_or_else(missing)?);
    let allowed = match spec.trading.ok_or_else(missing)? {
        TradingMode::Full => true,
        TradingMode::LongOnly => o.side == Side::Buy,
        TradingMode::ShortOnly => o.side == Side::Sell,
        TradingMode::Off | TradingMode::CloseOnly => false,
    };
    if !allowed {
        return Err(error(ErrorCode::TradingDisabled, "the broker does not allow this order for the symbol"));
    }
    if !o.volume.is_finite() || o.volume <= 0.0 {
        return Err(invalid("the volume must be positive"));
    }
    let lots = lots_down(o.volume, step);
    if lots < min - 1e-9 || lots > max + 1e-9 {
        return Err(invalid(format!("the volume must be {min} to {max} lots")));
    }
    let (at, limit) = (price(o.price, tick, digits)?, price(o.stop_limit_price, tick, digits)?);
    let (sl, tp) = (price(o.sl, tick, digits)?, price(o.tp, tick, digits)?);
    if limit.is_some() != (o.kind == OrderKind::StopLimit) || at.is_some() == (o.kind == OrderKind::Market) {
        return Err(invalid("the prices do not fit the kind of order"));
    }
    let entry = match o.kind {
        OrderKind::StopLimit => limit,
        OrderKind::Market => quote.map(|q| if o.side == Side::Buy { q.bid } else { q.ask }),
        _ => at,
    };
    if let Some(entry) = entry {
        check_stops(o.side, entry, sl, tp)?;
    }
    let at = at.unwrap_or_default();
    let mut comment = tag.to_owned();
    if let Some(c) = o.comment.as_deref().filter(|c| !c.is_empty()) {
        comment = format!("{tag} {c}").chars().filter(|c| !c.is_control()).take(MAX_COMMENT).collect();
    }
    Ok(mt5::Order {
        symbol: o.symbol.clone(),
        side: if o.side == Side::Buy { mt5::Side::Buy } else { mt5::Side::Sell },
        price: match o.kind {
            OrderKind::Market => OrderPrice::Market { deviation: o.max_deviation_points },
            OrderKind::Limit => OrderPrice::Limit(at),
            OrderKind::Stop => OrderPrice::Stop(at),
            OrderKind::StopLimit => OrderPrice::StopLimit { stop: at, limit: limit.unwrap_or_default() },
        },
        lots,
        stop_loss: sl,
        take_profit: tp,
        comment,
    })
}

fn describe(code: u32) -> &'static str {
    match code {
        10_004 | 10_020 => "the price changed",
        10_014 => "invalid volume",
        10_015 => "invalid price",
        10_016 => "invalid stop loss or take profit",
        10_017 => "trading is disabled",
        10_018 => "the market is closed",
        10_019 => "not enough money",
        10_021 => "there is no price",
        10_025 => "nothing to change",
        10_030 => "the filling is not supported",
        10_036 => "the position is already closed",
        _ => "refused by the server",
    }
}

fn result(status: OrderStatus, ticket: Option<u64>, message: impl Into<String>) -> OrderResult {
    OrderResult {
        client_order_id: None,
        status,
        ticket: ticket.map(|t| t.to_string()),
        price: None,
        volume: None,
        retcode: None,
        message: message.into(),
    }
}

/// `done` is the status of a complete success.
fn accepted(v: mt5::Verdict, done: OrderStatus) -> OrderResult {
    let status = match v.code {
        code::PLACED => OrderStatus::Placed,
        c if code::PARTLY.contains(&c) => OrderStatus::Partial,
        _ => done,
    };
    OrderResult { price: v.price, volume: v.lots, retcode: Some(v.code), ..result(status, v.ticket, "done") }
}

fn refused(v: &mt5::Verdict) -> OrderResult {
    let mut message = describe(v.code).to_owned();
    if !v.comment.is_empty() {
        message = format!("{message}: {}", v.comment);
    }
    OrderResult { retcode: Some(v.code), ..result(OrderStatus::Rejected, None, message) }
}

/// A change of something that exists.
#[derive(Clone)]
pub(crate) enum Act {
    Modify(Modify),
    Cancel,
    Close(Option<f64>),
}

/// The prices or the volume that a change should lead to.
enum Goal {
    Position {
        sl: Option<f64>,
        tp: Option<f64>,
    },
    Order(Box<mt5::PendingOrder>),
    Cancelled,
    /// From how many lots, and how many of them.
    Closed(f64, f64),
}

/// Blocks a ticket while a change of it is not settled.
struct Busy {
    app: Weak<Inner>,
    session: u64,
    ticket: u64,
}

impl Drop for Busy {
    fn drop(&mut self) {
        let Some(app) = self.app.upgrade().map(App) else { return };
        let mut shared = app.shared();
        if let Some(s) = shared.session.as_mut().filter(|s| s.id == self.session) {
            s.busy.remove(&self.ticket);
        }
    }
}

fn unclear_order() -> ApiError {
    let why = "the outcome of an earlier order is not known, so no new one is sent until the user has checked it";
    error(ErrorCode::UnclearOrder, why)
}

fn stays(s: &Session) -> Result<()> {
    if s.leaving { Err(error(ErrorCode::NotSent, "the user is logging out, nothing was sent")) } else { Ok(()) }
}

/// Marks an order as unclear if it ends without a result, however it ends.
struct Sending {
    app: App,
    account: String,
    id: String,
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.app.0.journal.not_sending(&self.account, &self.id);
    }
}

/// Runs to the end even if the caller gives up.
pub(crate) async fn run(work: impl Future<Output = Result<OrderResult>> + Send + 'static) -> Result<OrderResult> {
    // A panic is the only way to get here without an answer. It could have
    // come after sending.
    tokio::spawn(work).await.unwrap_or_else(|_| Ok(result(OrderStatus::Unknown, None, "interrupted, perhaps executed")))
}

impl App {
    /// The client, if orders may be sent with it right now.
    fn tradable(&self, a: &str) -> Result<(u64, Client)> {
        let client = self.online(a).map_err(|e| ApiError { code: ErrorCode::NotSent, ..e })?;
        let reason = match blocked(client.cached_account().as_ref()) {
            None => {
                let shared = self.shared();
                return Ok((shared.account_ref(a)?.id, client));
            }
            Some(Blocked::NoAccount) => "the server has not told the details of the account yet",
            Some(Blocked::ReadOnly) => "the broker does not accept orders from this login",
            Some(Blocked::NotHedging) => "orders are only sent on hedging accounts",
        };
        Err(error(ErrorCode::TradingDisabled, reason))
    }

    /// Contract details, digits and, for market orders, a current quote. The
    /// quote stays subscribed as long as the watch lives.
    async fn market(&self, a: &str, client: &Client, symbol: &str) -> Result<(Terms, u32, Watch)> {
        let watch = self.watch_symbols(a, &[symbol.into()])?;
        let digits = client.symbol(symbol).map_or(0, |s| s.digits);
        let spec = client.spec(symbol).await.map_err(not_sent)?;
        let spec = spec.ok_or_else(|| invalid("the broker does not tell the contract details of this symbol"))?;
        Ok((spec, digits, watch))
    }

    /// Nobody should open what cannot be changed or closed afterwards.
    async fn certain_positions(&self, a: &str, client: &Client) -> Result<()> {
        let doubted = self.shared().account_ref(a)?.portfolio.as_ref().is_some_and(|p| p.problem.is_some());
        if doubted || client.positions_now().is_err() {
            // Right after another order this only waits for the server's message.
            client.positions().await.map_err(not_sent)?;
        }
        let amounts = |a: mt5::Account| a.balance.is_some() && a.credit.is_some();
        if !client.cached_account().is_some_and(amounts) && client.account().await.is_err() {
            let why = "the server tells no valid balance or credit, so no new order is sent";
            return Err(error(ErrorCode::Unconfirmed, why));
        }
        Ok(())
    }

    /// Whoever does not know what became of one order must not send another.
    fn nothing_unclear(&self, a: &str) -> Result<()> {
        let missing = self.shared().account_ref(a)?.misses_a_position();
        if missing || !self.0.journal.unclear(a).is_empty() { Err(unclear_order()) } else { Ok(()) }
    }

    async fn pass_gate(&self, a: &str, by: &Actor, order: &OrderRequest, client: &Client) -> Result<()> {
        let Some(gate) = self.0.gate.get() else { return Ok(()) };
        let late =
            || error(ErrorCode::RulesUnknown, "the rules of this account could not be checked, nothing was sent");
        timeout(GATE_LIMIT, gate.check(a, by, order)).await.map_err(|_| late())??;
        // Something may have changed meanwhile.
        self.certain_positions(a, client).await
    }

    async fn current_quote(&self, a: &str, symbol: &str) -> Result<Quote> {
        let start = tokio::time::Instant::now();
        loop {
            match self.quote(a, symbol).await {
                Ok(q) if !q.stale => return Ok(q),
                Err(e) if e.code != ErrorCode::NoQuote => return Err(e),
                _ if start.elapsed() > PRICE_LIMIT => {
                    return Err(error(ErrorCode::NoQuote, format!("there is no current price of {symbol}")));
                }
                _ => sleep(Duration::from_millis(50)).await,
            }
        }
    }

    pub(crate) async fn place(self, a: String, by: Actor, order: OrderRequest) -> Result<OrderResult> {
        let id = order.client_order_id.clone();
        if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(invalid("clientOrderId must have 1 to 64 plain characters"));
        }
        self.shared().account_ref(&a)?;
        let known = |e: &Entry| {
            if e.request == order {
                Ok(e.result())
            } else {
                Err(invalid("this clientOrderId belongs to another order"))
            }
        };
        if let Some(e) = self.0.journal.get(&a, &id) {
            return known(&e);
        }
        // One new order at a time. The next one waits for the answer, because
        // without one it must not go out.
        let asked = self.0.placing.ask(format!("{a} {id}")).await;
        if let Some(e) = self.0.journal.get(&a, &id) {
            return known(&e);
        }
        let _turn = asked.turn().await?;
        self.nothing_unclear(&a)?;
        let (session, client) = self.tradable(&a)?;
        let (spec, digits, _watch) = self.market(&a, &client, &order.symbol).await?;
        self.certain_positions(&a, &client).await?;
        // Before the price, which has to be the last one that is asked for.
        self.pass_gate(&a, &by, &order, &client).await?;
        let quote = match order.kind {
            OrderKind::Market => Some(self.current_quote(&a, &order.symbol).await?),
            _ => None,
        };
        let who = if by == Actor::User { "TU" } else { "TA" };
        let tag = format!("{who}{:010x}", rand::random::<u64>() >> 24);
        let ready = build(&order, &spec, digits, quote.as_ref(), &tag)?;
        let stops = (Stop::of(ready.stop_loss), Stop::of(ready.take_profit));
        let entry = Entry {
            request: order.clone(),
            tag,
            lots: ready.lots,
            at: now_ms(),
            result: None,
            sending: true,
            awaited: false,
        };
        match self.0.journal.begin(&a, entry.clone()) {
            Ok(Begin::New) => {}
            Ok(Begin::Known(e)) => return known(&e),
            Ok(Begin::Unclear) => return Err(unclear_order()),
            Err(e) => {
                let why = format!("the order cannot be written down, so it was not sent: {e}");
                return Err(error(ErrorCode::NotSent, why));
            }
        }
        let sending = Sending { app: self.clone(), account: a.clone(), id: id.clone() };
        // Only now: from here on `leave` sees this order, and waits for it.
        let stays = self.shared().account_ref(&a).and_then(stays);
        if let Err(e) = stays {
            self.0.journal.not_sent(&a, &id);
            return Err(e);
        }
        let answer = client.place(&ready).await;
        let mut done = match answer {
            Err(e) => {
                self.0.journal.not_sent(&a, &id);
                return Err(not_sent(e));
            }
            Ok(Reply::Unknown(why)) => {
                drop(sending);
                let unclear = OrderResult { message: format!("{why}, perhaps executed"), ..entry.result() };
                self.announce(session, &unclear);
                self.look_for(session, vec![entry]);
                return Ok(unclear);
            }
            Ok(Reply::Refused(v)) => refused(&v),
            Ok(Reply::Accepted(v)) => {
                // A real server calls a pending order done once it is placed.
                // Only a deal tells that it was executed.
                let placed = order.kind != OrderKind::Market && v.deal.is_none();
                accepted(v, if placed { OrderStatus::Placed } else { OrderStatus::Filled })
            }
        };
        if done.ticket.is_none() && done.status != OrderStatus::Rejected {
            // The server sent the short answer only.
            if let Ok(Some(found)) = find(&client, &entry).await {
                done = OrderResult { retcode: done.retcode, ..found };
            } else {
                // Without its ticket nobody could tell which one it is.
                drop(sending);
                let why = "the server accepted the order, but it does not show up";
                let unclear = OrderResult { message: why.into(), ..entry.result() };
                self.announce(session, &unclear);
                self.look_for(session, vec![entry]);
                return Ok(unclear);
            }
        }
        if let Some(ticket) = done.ticket.as_ref().and_then(|t| t.parse().ok()) {
            self.confirm(session, ticket, stops);
        }
        done.client_order_id = Some(id);
        if let (OrderKind::Market, OrderStatus::Filled | OrderStatus::Partial, Some(ticket)) =
            (order.kind, done.status, &done.ticket)
        {
            let new = Checking {
                ticket: ticket.clone(),
                filled: done.volume.unwrap_or(entry.lots),
                filled_price: done.price,
                at: now_ms(),
                missing: false,
                request: order,
            };
            // Also for the next start, in case the program ends before the
            // position is listed.
            self.0.journal.finish(&a, &done, true);
            let mut shared = self.shared();
            if let Some(s) = shared.session.as_mut().filter(|s| s.id == session) {
                s.expect(new);
                shared.push_portfolio();
            }
            drop(shared);
            self.announce(session, &done);
        } else {
            self.settle(&a, session, &done);
        }
        Ok(done)
    }

    fn confirm(&self, session: u64, ticket: u64, stops: Stops) {
        if let Some(s) = self.shared().session.as_mut().filter(|s| s.id == session) {
            let listed = s.client.positions_now().ok().map(|now| state_of(ticket, &now));
            let listed = listed.and_then(|(p, o)| p.map(|p| (p.1, p.2)).or(o.map(|o| (o.2, o.3))));
            // What the server reported itself needs no note. From then on a
            // missing stop was removed by somebody.
            if listed == Some(stops) && stops.0 != Stop::Unknown && stops.1 != Stop::Unknown {
                s.stops.remove(&ticket);
            } else {
                s.stops.insert(ticket, stops);
            }
        }
    }

    fn settle(&self, a: &str, session: u64, done: &OrderResult) {
        self.0.journal.finish(a, done, false);
        self.announce(session, done);
    }

    /// Tells everybody about a result, and reads the account again.
    fn announce(&self, session: u64, done: &OrderResult) {
        let shared = self.shared();
        let Some(s) = shared.session.as_ref().filter(|s| s.id == session) else { return };
        let _ = s.events.send(Event::Order(done.clone()));
        shared.push_order(done);
        s.refresh.notify_one();
    }

    /// Looks for unclear orders until they are found or have certainly had
    /// the time to appear. What is not found stays unknown.
    pub(crate) fn look_for(&self, session: u64, entries: Vec<Entry>) {
        let app = self.clone();
        self.in_session(session, move |a, client| async move {
            for entry in entries {
                let mut looks = LOOKS.iter();
                let mut pause = LOOKS[0];
                loop {
                    sleep(Duration::from_secs(pause)).await;
                    match find(&client, &entry).await {
                        Ok(Some(done)) => {
                            if let Some(ticket) = done.ticket.as_ref().and_then(|t| t.parse().ok()) {
                                let sent = |v: Option<f64>| doubtful(Stop::None, Stop::of(v));
                                app.confirm(session, ticket, (sent(entry.request.sl), sent(entry.request.tp)));
                            }
                            app.settle(&a, session, &done);
                            break;
                        }
                        Ok(None) => match looks.next() {
                            Some(p) => pause = *p,
                            None => break,
                        },
                        Err(_) => pause = pause.max(AFTER_FAILED_LOOK),
                    }
                }
            }
        });
    }

    /// Runs until the user logs out.
    fn in_session<F: Future<Output = ()> + Send + 'static>(&self, id: u64, work: impl FnOnce(String, Client) -> F) {
        let shared = self.shared();
        let Some(s) = shared.session.as_ref().filter(|s| s.id == id) else { return };
        let work = work(s.account_id.clone(), s.client.clone());
        tokio::spawn(s.cancel.clone().run_until_cancelled_owned(work));
    }

    fn reserve(&self, a: &str, ticket: u64) -> Result<Busy> {
        let mut shared = self.shared();
        let s: &mut Session = shared.account_mut(a)?;
        stays(s)?;
        if !s.busy.insert(ticket) {
            let why = "an earlier change of this ticket is not settled yet, nothing was sent";
            return Err(error(ErrorCode::NotSent, why));
        }
        Ok(Busy { app: std::sync::Arc::downgrade(&self.0), session: s.id, ticket })
    }

    pub(crate) async fn act(self, a: String, ticket: String, act: Act) -> Result<OrderResult> {
        let missing = || error(ErrorCode::NotFound, "there is no such position or order");
        let (session, client) = self.tradable(&a)?;
        let ticket: u64 = ticket.parse().map_err(|_| missing())?;
        let busy = self.reserve(&a, ticket)?;
        // Always the current state: someone else may have changed it, and every
        // change sends stop loss and take profit again.
        let now = client.positions().await.map_err(not_sent)?;
        let seen = state_of(ticket, &now);
        let Holdings { positions, orders } = now;
        let mut position = positions.into_iter().find(|p| p.ticket == ticket);
        let mut order = orders.into_iter().find(|o| o.ticket == ticket);
        self.shared().account_ref(&a)?.settle_stops(&mut position, &mut order);
        let old = position.as_ref().map(|p| (p.stop_loss, p.take_profit));
        let old = old.or(order.as_ref().map(|o| (o.stop_loss, o.take_profit)));
        let symbol = position.as_ref().map(|p| &p.symbol).or(order.as_ref().map(|o| &o.symbol)).ok_or_else(missing)?;
        let (spec, digits, _watch) = self.market(&a, &client, symbol).await?;
        let tick = spec.tick_size.ok_or_else(|| invalid("the broker does not tell the price steps"))?;

        let (goal, reply) = match (act, position, order) {
            (Act::Close(volume), Some(p), _) => {
                let lots = closing_lots(volume, &p, &spec)?;
                self.current_quote(&a, &p.symbol).await?;
                unchanged(&client, ticket, &seen)?;
                (Goal::Closed(p.lots, lots), client.close_position(&p, lots).await)
            }
            (Act::Cancel, None, Some(o)) => {
                unchanged(&client, ticket, &seen)?;
                (Goal::Cancelled, client.cancel_order(&o).await)
            }
            (Act::Modify(m), Some(p), _) => {
                if m.price.is_some() {
                    return Err(invalid("a position has no price to change"));
                }
                if m.only_tighter {
                    tighter(m.sl, &p, tick, digits)?;
                }
                let (sl, tp) = (change(m.sl, p.stop_loss, tick, digits)?, change(m.tp, p.take_profit, tick, digits)?);
                unchanged(&client, ticket, &seen)?;
                // It may still wait for another change, and by then somebody
                // may have set a better stop loss.
                let still: Option<mt5::Still> = m.only_tighter.then(|| {
                    let still = move |now: &Holdings| state_of(ticket, now) == seen;
                    Box::new(still) as mt5::Still
                });
                (Goal::Position { sl, tp }, client.modify_position(&p, sl, tp, still).await)
            }
            (Act::Modify(m), None, Some(o)) => {
                if m.only_tighter {
                    return Err(invalid("onlyTighter is for positions only"));
                }
                let new = mt5::PendingOrder {
                    price: price(m.price, tick, digits)?.unwrap_or(o.price),
                    stop_loss: Stop::of(change(m.sl, o.stop_loss, tick, digits)?),
                    take_profit: Stop::of(change(m.tp, o.take_profit, tick, digits)?),
                    ..o
                };
                unchanged(&client, ticket, &seen)?;
                let reply = client.modify_order(&new).await;
                (Goal::Order(Box::new(new)), reply)
            }
            _ => return Err(missing()),
        };
        let done = match reply.map_err(not_sent)? {
            Reply::Refused(v) => OrderResult { ticket: Some(ticket.to_string()), ..refused(&v) },
            Reply::Accepted(v) => {
                if let Some(stops) = goal.stops() {
                    self.confirm(session, ticket, stops);
                }
                let done = if matches!(goal, Goal::Closed(..)) { OrderStatus::Filled } else { OrderStatus::Placed };
                let mut done = accepted(v, done);
                if let (Goal::Closed(_, lots), None, OrderStatus::Filled) = (&goal, done.volume, done.status) {
                    done.volume = Some(*lots);
                }
                OrderResult { ticket: Some(ticket.to_string()), ..done }
            }
            Reply::Unknown(why) => {
                if let (Some(old), Some(new)) = (old, goal.stops()) {
                    self.confirm(session, ticket, (doubtful(old.0, new.0), doubtful(old.1, new.1)));
                }
                self.check(session, busy, goal);
                result(OrderStatus::Unknown, Some(ticket), format!("{why}, perhaps executed"))
            }
        };
        self.announce(session, &done);
        Ok(done)
    }

    /// Finds out what became of an unclear change. The ticket stays blocked
    /// until then.
    fn check(&self, session: u64, busy: Busy, goal: Goal) {
        let app = self.clone();
        self.in_session(session, move |_, client| async move {
            let mut looks = LOOKS.iter();
            let mut pause = LOOKS[0];
            let mut failed = 0;
            let done = loop {
                sleep(Duration::from_secs(pause)).await;
                let Ok(list) = client.positions().await else {
                    // Nothing follows from a list that is not certain.
                    (failed, pause) = (failed + 1, pause.max(AFTER_FAILED_LOOK));
                    if failed < MAX_FAILED_LOOKS {
                        continue;
                    }
                    let why = "positions cannot be read, look at the position before trying again";
                    break result(OrderStatus::Unknown, Some(busy.ticket), why);
                };
                let mut reached = goal.reached(busy.ticket, &list);
                if reached.is_some() && matches!(goal, Goal::Cancelled) {
                    // It may also be gone because the market reached it.
                    match filled_instead(&client, busy.ticket, &list.positions).await {
                        Ok(None) => {}
                        Ok(filled) => reached = filled,
                        Err(_) => continue,
                    }
                }
                if let Some(done) = reached {
                    if let Some(stops) = goal.stops() {
                        app.confirm(session, busy.ticket, stops);
                    }
                    break done;
                }
                match looks.next() {
                    Some(p) => pause = *p,
                    None => {
                        let why = "no change is visible, look at the position before trying again";
                        break result(OrderStatus::Unknown, Some(busy.ticket), why);
                    }
                }
            };
            drop(busy);
            app.announce(session, &done);
        });
    }

    /// The user looked for an unclear order, or for a missing position.
    pub fn dismiss(&self, a: &str, id: &str) -> Result<()> {
        let session = {
            let mut shared = self.shared();
            let s = shared.account_mut(a)?;
            let before = s.expected.len();
            s.expected.retain(|c| !(c.missing && c.request.client_order_id == id));
            if s.expected.len() < before {
                s.show_expected();
                self.0.journal.not_awaited(a, id);
                shared.push_portfolio();
                return Ok(());
            }
            s.id
        };
        let entry = self.0.journal.get(a, id).filter(Entry::is_unclear);
        let entry = entry.ok_or_else(|| error(ErrorCode::NotFound, "there is no such unclear order"))?;
        self.settle(a, session, &OrderResult { message: "never cleared up".into(), ..entry.result() });
        Ok(())
    }
}

/// What a change of a ticket builds on.
type Basis = (Option<(f64, Stop, Stop)>, Option<(f64, f64, Stop, Stop)>);

fn state_of(ticket: u64, now: &Holdings) -> Basis {
    let position = now.positions.iter().find(|p| p.ticket == ticket);
    let order = now.orders.iter().find(|o| o.ticket == ticket);
    (
        position.map(|p| (p.lots, p.stop_loss, p.take_profit)),
        order.map(|o| (o.lots_open, o.price, o.stop_loss, o.take_profit)),
    )
}

/// The last look before sending. Prices and details may have taken a while.
fn unchanged(client: &Client, ticket: u64, seen: &Basis) -> Result<()> {
    let now = client.positions_now().map_err(not_sent)?;
    if state_of(ticket, &now) == *seen {
        return Ok(());
    }
    Err(error(ErrorCode::Unconfirmed, "the position or order has just changed, nothing was sent"))
}

fn closing_lots(volume: Option<f64>, p: &Position, spec: &Terms) -> Result<f64> {
    let Some(v) = volume else { return Ok(p.lots) };
    let (Some(min), Some(step)) = (spec.lots_min, spec.lots_step) else {
        return Err(invalid("the broker does not tell which volumes are possible"));
    };
    let lots = if v.is_finite() { lots_down(v, step) } else { 0.0 };
    if lots < min - 1e-9 || lots > p.lots + 1e-9 {
        return Err(invalid(format!("the volume must be {min} to {} lots", p.lots)));
    }
    if !same_lots(lots, p.lots) && p.lots - lots < min - 1e-9 {
        return Err(invalid("the rest would be smaller than the smallest volume"));
    }
    Ok(lots)
}

impl Session {
    /// Puts what was confirmed to us beside what the server lists.
    pub fn settle_stops<'a>(
        &self,
        positions: impl IntoIterator<Item = &'a mut Position>,
        orders: impl IntoIterator<Item = &'a mut mt5::PendingOrder>,
    ) {
        for p in positions {
            (p.stop_loss, p.take_profit) = settled(self.stops.get(&p.ticket), p.stop_loss, p.take_profit);
        }
        for o in orders {
            (o.stop_loss, o.take_profit) = settled(self.stops.get(&o.ticket), o.stop_loss, o.take_profit);
        }
    }
}

impl Goal {
    fn stops(&self) -> Option<Stops> {
        match self {
            Self::Position { sl, tp } => Some((Stop::of(*sl), Stop::of(*tp))),
            Self::Order(o) => Some((o.stop_loss, o.take_profit)),
            Self::Cancelled | Self::Closed(..) => None,
        }
    }

    fn reached(&self, ticket: u64, Holdings { positions, orders }: &Holdings) -> Option<OrderResult> {
        let position = positions.iter().find(|p| p.ticket == ticket);
        let order = orders.iter().find(|o| o.ticket == ticket);
        let placed = |message: &str| Some(result(OrderStatus::Placed, Some(ticket), message));
        match self {
            Self::Position { sl, tp } => {
                let set = (Stop::of(*sl), Stop::of(*tp));
                position.filter(|p| (p.stop_loss, p.take_profit) == set).and_then(|_| placed("done"))
            }
            Self::Order(new) => {
                let values = |o: &mt5::PendingOrder| (o.price, o.stop_loss, o.take_profit);
                order.filter(|o| values(o) == values(new)).and_then(|_| placed("done"))
            }
            Self::Cancelled if order.is_none() => placed("the order is gone"),
            Self::Cancelled => None,
            Self::Closed(before, wanted) => {
                let closed = before - position.map_or(0.0, |p| p.lots);
                let status = if closed < wanted - 1e-9 { OrderStatus::Partial } else { OrderStatus::Filled };
                (closed > 1e-9).then(|| OrderResult {
                    volume: Some((closed * 1e8).round() / 1e8),
                    ..result(status, Some(ticket), "the position is closed or smaller")
                })
            }
        }
    }
}

/// The volume of these deals and their average price. `None`: one has no price.
fn filled_at(deals: &[&mt5::Deal]) -> (f64, Option<f64>) {
    let lots: f64 = deals.iter().map(|d| d.lots).sum();
    let paid: Option<f64> = deals.iter().map(|d| Some(d.lots * d.price?)).sum();
    (lots, paid.filter(|_| lots > 0.0).map(|paid| paid / lots))
}

/// Whether a pending order that is gone was executed.
async fn filled_instead(client: &Client, ticket: u64, positions: &[Position]) -> mt5::Result<Option<OrderResult>> {
    let now = now_ms() / 1000;
    let deals = client.deals(now - DAY, now + DAY).await?;
    let opened: Vec<_> = deals.iter().filter(|d| d.entry == DealEntry::Opens && d.order == ticket).collect();
    let (lots, average) = filled_at(&opened);
    // On hedging accounts the position has the ticket of its order.
    let (position, lots, price) = match (opened.first(), positions.iter().find(|p| p.ticket == ticket)) {
        (Some(d), _) if lots > 0.0 => (d.position, lots, average),
        (_, Some(p)) => (p.ticket, p.lots, Some(p.open_price)),
        _ => return Ok(None),
    };
    Ok(Some(OrderResult {
        price,
        volume: Some((lots * 1e8).round() / 1e8),
        ..result(OrderStatus::Filled, Some(position), "the order was executed before it could be deleted")
    }))
}

/// Looks for an order by the tag in its comment. Symbol and volume alone would
/// also fit the orders of other programs.
async fn find(client: &Client, entry: &Entry) -> mt5::Result<Option<OrderResult>> {
    // The server's clock can differ from UTC by most of a day.
    let deals = client.deals(entry.at / 1000 - DAY, now_ms() / 1000 + DAY).await?;
    let ours = |comment: &str| comment.starts_with(&entry.tag);
    let filled = |ticket, lots: f64, price| OrderResult {
        price,
        volume: Some(lots),
        ..result(
            if lots < entry.lots - 1e-9 && entry.request.kind == OrderKind::Market {
                OrderStatus::Partial
            } else {
                OrderStatus::Filled
            },
            Some(ticket),
            "found on the account",
        )
    };
    let opened: Vec<_> = deals.iter().filter(|d| d.entry == DealEntry::Opens && ours(&d.comment)).collect();
    let found = if let Some(first) = opened.first() {
        let (lots, average) = filled_at(&opened);
        Some(filled(first.position, (lots * 1e8).round() / 1e8, average))
    } else {
        // Only a certain list tells that there is none.
        let Holdings { positions, orders } = client.positions().await?;
        if let Some(p) = positions.iter().find(|p| ours(&p.comment)) {
            return Ok(Some(OrderResult {
                client_order_id: Some(entry.request.client_order_id.clone()),
                ..filled(p.ticket, p.lots, Some(p.open_price))
            }));
        }
        let order = orders.iter().find(|o| ours(&o.comment));
        order.map(|o| OrderResult {
            price: Some(o.price),
            volume: Some(o.lots_open),
            ..result(OrderStatus::Placed, Some(o.ticket), "found on the account")
        })
    };
    let id = Some(entry.request.client_order_id.clone());
    Ok(found.map(|f| OrderResult { client_order_id: id, ..f }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mt5::{AccountKind, Calculation};

    fn spec() -> Terms {
        Terms {
            symbol: "EURUSD".into(),
            contract_size: None,
            trading: Some(TradingMode::Full),
            lots_min: Some(0.01),
            lots_max: Some(5.0),
            lots_step: Some(0.01),
            tick_size: Some(1e-5),
            tick_value: None,
            calculation: Calculation::Unknown,
            profit_currency: String::new(),
            execution: None,
            fill_all: false,
            fill_partly: false,
            instant_lots_max: None,
            stops_distance: None,
        }
    }

    fn request(volume: f64) -> OrderRequest {
        OrderRequest {
            client_order_id: "1".into(),
            symbol: "EURUSD".into(),
            side: Side::Buy,
            kind: OrderKind::Market,
            volume,
            price: None,
            stop_limit_price: None,
            sl: None,
            tp: None,
            max_deviation_points: None,
            comment: None,
        }
    }

    fn lots(volume: f64) -> Option<f64> {
        build(&request(volume), &spec(), 5, None, "T").ok().map(|o| o.lots)
    }

    #[test]
    fn lots_are_only_rounded_down() {
        for (asked, got) in [(0.01, Some(0.01)), (0.29, Some(0.29)), (0.0199, Some(0.01)), (0.3, Some(0.3))] {
            assert_eq!(lots(asked), got);
        }
        for bad in [0.0, 0.0099, -1.0, 5.01, f64::NAN, f64::INFINITY] {
            assert_eq!(lots(bad), None, "{bad}");
        }
    }

    #[test]
    fn missing_details_refuse_the_order() {
        let ok = |spec: Terms| build(&request(0.01), &spec, 5, None, "T").is_ok();
        assert!(ok(spec()));
        assert!(!ok(Terms { lots_min: None, ..spec() }) && !ok(Terms { lots_step: None, ..spec() }));
        assert!(!ok(Terms { tick_size: None, ..spec() }) && !ok(Terms { trading: None, ..spec() }));
        assert!(!ok(Terms { trading: Some(TradingMode::CloseOnly), ..spec() }));
        assert!(!ok(Terms { trading: Some(TradingMode::ShortOnly), ..spec() }));
    }

    #[test]
    fn prices_must_fit() {
        let quote = Quote { symbol: "EURUSD".into(), bid: 1.1, ask: 1.2, time: 0, received_at: 0, stale: false };
        let get = |o: OrderRequest| build(&o, &spec(), 5, Some(&quote), "T");
        let limit = |price| OrderRequest { kind: OrderKind::Limit, price, ..request(0.01) };
        assert!(get(limit(None)).is_err() && get(limit(Some(0.0))).is_err() && get(limit(Some(f64::NAN))).is_err());
        let o = get(OrderRequest { sl: Some(0.900_004_9), ..limit(Some(1.0)) }).unwrap();
        assert_eq!((o.price, o.stop_loss), (OrderPrice::Limit(1.0), Some(0.9)));
        assert!(get(OrderRequest { price: Some(1.0), ..request(0.01) }).is_err());
        assert!(get(OrderRequest { sl: Some(1.0), tp: Some(1.3), ..request(0.01) }).is_ok());
        assert!(get(OrderRequest { sl: Some(1.15), ..request(0.01) }).is_err());
        assert!(get(OrderRequest { side: Side::Sell, sl: Some(1.0), ..request(0.01) }).is_err());
        let stop_limit = |limit| OrderRequest { kind: OrderKind::StopLimit, stop_limit_price: limit, ..limit_at() };
        fn limit_at() -> OrderRequest {
            OrderRequest { price: Some(1.3), ..request(0.01) }
        }
        assert!(get(stop_limit(None)).is_err());
        assert_eq!(get(stop_limit(Some(1.25))).unwrap().price, OrderPrice::StopLimit { stop: 1.3, limit: 1.25 });
    }

    #[test]
    fn stops_are_only_what_is_certain() {
        let (at, other) = (Stop::At(1.1), Stop::At(1.2));
        for (confirmed, listed, sure) in [
            (None, Stop::None, Stop::None),
            (None, Stop::Unknown, Stop::Unknown),
            (Some(at), Stop::Unknown, at),
            (Some(at), Stop::None, Stop::Unknown),
            (Some(at), other, other),
            (Some(Stop::None), Stop::Unknown, Stop::None),
            (Some(Stop::Unknown), Stop::None, Stop::Unknown),
            (Some(at), Stop::Missing, Stop::Unknown),
            (None, Stop::Missing, Stop::Unknown),
        ] {
            assert_eq!(settled(confirmed.map(|c| (c, c)).as_ref(), listed, listed), (sure, sure));
        }
    }

    #[test]
    fn comments_keep_the_tag() {
        let order = OrderRequest { comment: Some("x".repeat(50)), ..request(0.01) };
        let o = build(&order, &spec(), 5, None, "TU0123456789").unwrap();
        assert_eq!((o.comment.len(), o.comment.starts_with("TU0123456789 xxx")), (31, true));
    }

    #[test]
    fn every_kind_of_account_may_trade_with_hedging() {
        let demo = mt5::Account {
            kind: AccountKind::Demo,
            trading_allowed: true,
            currency: "EUR".into(),
            balance: Some(0.0),
            credit: Some(0.0),
            leverage: 1,
            margin_mode: MarginMode::Hedging,
        };
        assert_eq!(blocked(Some(&demo)), None);
        assert_eq!(blocked(None), Some(Blocked::NoAccount));
        for kind in [AccountKind::Unknown, AccountKind::Real, AccountKind::Contest, AccountKind::Preliminary] {
            assert_eq!(blocked(Some(&mt5::Account { kind, ..demo.clone() })), None);
        }
        for margin_mode in [MarginMode::Unknown, MarginMode::Netting, MarginMode::Exchange] {
            assert_eq!(blocked(Some(&mt5::Account { margin_mode, ..demo.clone() })), Some(Blocked::NotHedging));
        }
        assert_eq!(blocked(Some(&mt5::Account { trading_allowed: false, ..demo })), Some(Blocked::ReadOnly));
    }

    #[test]
    fn closing_leaves_nothing_too_small() {
        let spec = Terms { lots_min: Some(0.1), ..spec() };
        let p = Position {
            ticket: 1,
            symbol: "X".into(),
            side: mt5::Side::Buy,
            lots: 0.3,
            open_price: 1.0,
            current_price: Some(1.0),
            time: 0,
            stop_loss: Stop::None,
            take_profit: Stop::None,
            profit: Some(0.0),
            commission: Some(0.0),
            swap: Some(0.0),
            magic: 0,
            comment: String::new(),
        };
        let get = |v| closing_lots(v, &p, &spec).ok();
        assert_eq!((get(None), get(Some(0.3)), get(Some(0.105))), (Some(0.3), Some(0.3), Some(0.1)));
        assert_eq!((get(Some(0.25)), get(Some(0.31)), get(Some(0.05))), (None, None, None));
    }
}
