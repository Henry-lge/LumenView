//! A core without a broker and with invented prices.
//!
//! It fills market orders at once, triggers pending orders, stop losses and take
//! profits, and holds one position that belongs to somebody else.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use lumenview_api::*;
use tokio::sync::broadcast;

pub const ACCOUNT: &str = "sim";
/// The ticket of the position that the AI must leave alone.
pub const FOREIGN: &str = "1000";

/// Forgets everything with the program.
#[derive(Default)]
pub struct MemoryMarks {
    pub marked: Mutex<HashSet<String>>,
    pub broken: std::sync::atomic::AtomicBool,
}

impl MemoryMarks {
    fn get(&self) -> io::Result<MutexGuard<'_, HashSet<String>>> {
        if self.broken.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(io::Error::other("broken"));
        }
        Ok(self.marked.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl crate::Marks for MemoryMarks {
    fn is_marked(&self, a: &str) -> io::Result<bool> {
        Ok(self.get()?.contains(a))
    }
    fn mark(&self, a: &str) -> io::Result<()> {
        self.get()?.insert(a.into());
        Ok(())
    }
}

/// What goes wrong with the next order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fail {
    NotSent,
    Rejected,
    /// Executed, but the answer does not name the ticket.
    NoTicket,
    /// Executed, but the answer is lost.
    Unknown,
}

/// What tells that the position of a filled pending order is its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fill {
    SameTicket,
    /// Only the deal.
    NewTicket,
    /// Nothing.
    Untraced,
}

pub struct State {
    pub account: AccountInfo,
    pub connection: ConnectionState,
    pub symbols: Vec<SymbolInfo>,
    pub quotes: Vec<Quote>,
    pub positions: Vec<Position>,
    pub orders: Vec<PendingOrder>,
    pub deals: Vec<Deal>,
    pub fail: Option<Fail>,
    /// Every answer to an order comes this much later.
    pub late: Duration,
    pub fill: Fill,
    /// The core is not certain which positions and orders exist.
    pub unconfirmed: bool,
    /// Every order that would have gone to a broker.
    pub sent: Vec<OrderRequest>,
    /// Every change that would have gone to a broker.
    pub modified: Vec<Modify>,
    next_ticket: u64,
    /// Stop loss and take profit of pending orders.
    stops: HashMap<String, (Option<f64>, Option<f64>)>,
}

pub struct SimCore {
    state: Mutex<State>,
    events: broadcast::Sender<Event>,
}

impl Default for SimCore {
    fn default() -> Self {
        let symbol = |name: &str, digits, contract_size: f64, tick_value| SymbolInfo {
            name: name.into(),
            description: Some(format!("{name} (simulated)")),
            path: None,
            digits,
            contract_size: Some(contract_size),
            tick_size: Some(10f64.powi(-(digits as i32))),
            tick_value: Some(tick_value),
            volume_min: Some(0.01),
            volume_max: Some(50.0),
            volume_step: Some(0.01),
            tradable: Some(true),
        };
        // Noon, so that the prices of a test do not reach the next day.
        let today = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64 / 86_400);
        let noon = (today * 24 + 12) * 3_600_000;
        let quote = |symbol: &str, bid, ask| Quote {
            symbol: symbol.into(),
            bid,
            ask,
            time: noon,
            received_at: noon,
            stale: false,
        };
        let foreign = Position {
            ticket: FOREIGN.into(),
            symbol: "EURUSD".into(),
            side: Side::Buy,
            volume: 0.5,
            open_price: 1.1,
            open_time: noon - 10_000_000,
            sl: None,
            tp: None,
            profit: Some(0.0),
            swap: Some(0.0),
            magic: Some("777".into()),
            comment: Some("bot".into()),
        };
        let state = State {
            account: AccountInfo {
                account_id: ACCOUNT.into(),
                server: "Simulation".into(),
                is_demo: Some(true),
                simulation: true,
                margin_mode: Some(MarginMode::Hedging),
                currency: "EUR".into(),
                leverage: 500,
                balance: Some(10_000.0),
                credit: Some(0.0),
                equity: Some(10_000.0),
                margin: Some(0.0),
                free_margin: Some(10_000.0),
                server_utc_offset_minutes: Some(120),
            },
            connection: ConnectionState::Connected,
            symbols: vec![symbol("EURUSD", 5, 100_000.0, 0.9), symbol("XAUUSD", 2, 100.0, 0.9)],
            quotes: vec![quote("EURUSD", 1.1, 1.1001), quote("XAUUSD", 2500.0, 2500.2)],
            positions: vec![foreign],
            orders: Vec::new(),
            deals: Vec::new(),
            fail: None,
            late: Duration::ZERO,
            fill: Fill::SameTicket,
            unconfirmed: false,
            sent: Vec::new(),
            modified: Vec::new(),
            next_ticket: 2000,
            stops: HashMap::new(),
        };
        Self { state: Mutex::new(state), events: broadcast::channel(256).0 }
    }
}

fn result(status: OrderStatus, ticket: Option<&str>, price: Option<f64>, volume: Option<f64>) -> OrderResult {
    let retcode = match status {
        OrderStatus::Unknown => None,
        OrderStatus::Rejected => Some(10006),
        OrderStatus::Partial => Some(10010),
        _ => Some(10009),
    };
    let ticket = ticket.map(Into::into);
    OrderResult { client_order_id: None, status, ticket, price, volume, retcode, message: format!("{status:?}") }
}

impl SimCore {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves a price, which may trigger pending orders, stop losses and take
    /// profits.
    pub fn set_price(&self, symbol: &str, bid: f64, ask: f64) {
        let mut state = self.state();
        let Some(quote) = state.quotes.iter_mut().find(|q| q.symbol == symbol) else { return };
        (quote.bid, quote.ask) = (bid, ask);
        quote.time += 1000;
        let quote = quote.clone();
        state.trigger(&quote);
        let hit: Vec<_> = state
            .positions
            .iter()
            .filter(|p| p.symbol == symbol)
            .filter(|p| match p.side {
                Side::Buy => p.sl.is_some_and(|sl| bid <= sl) || p.tp.is_some_and(|tp| bid >= tp),
                Side::Sell => p.sl.is_some_and(|sl| ask >= sl) || p.tp.is_some_and(|tp| ask <= tp),
            })
            .map(|p| p.ticket.clone())
            .collect();
        for ticket in hit {
            state.close(&ticket, None);
        }
        let _ = self.events.send(Event::Quote(quote));
    }

    fn order(&self, action: impl FnOnce(&mut State) -> Result<OrderResult>) -> Result<OrderResult> {
        let mut state = self.state();
        match state.fail.take() {
            Some(Fail::NotSent) => Err(ApiError::new(ErrorCode::NotSent, "connection lost")),
            Some(Fail::Rejected) => Ok(result(OrderStatus::Rejected, None, None, None)),
            Some(Fail::Unknown) => action(&mut state).map(|_| result(OrderStatus::Unknown, None, None, None)),
            Some(Fail::NoTicket) => action(&mut state).map(|r| OrderResult { ticket: None, ..r }),
            None => action(&mut state),
        }
    }
}

impl State {
    fn quote(&self, symbol: &str) -> Result<&Quote> {
        self.quotes.iter().find(|q| q.symbol == symbol).ok_or_else(|| ApiError::new(ErrorCode::NoQuote, "no quote yet"))
    }

    fn confirmed(&self) -> Result<()> {
        if self.unconfirmed {
            return Err(ApiError::new(ErrorCode::Unconfirmed, "the positions are not certain"));
        }
        Ok(())
    }

    fn profit(&self, p: &Position, volume: f64) -> f64 {
        let (Ok(q), Some(s)) = (self.quote(&p.symbol), self.symbols.iter().find(|s| s.name == p.symbol)) else {
            return 0.0;
        };
        let moved = if p.side == Side::Buy { q.bid - p.open_price } else { p.open_price - q.ask };
        moved / s.tick_size.unwrap_or(1.0) * s.tick_value.unwrap_or(0.0) * volume
    }

    /// Fills the pending orders that the price has reached, at the price.
    fn trigger(&mut self, q: &Quote) {
        let mut orders = std::mem::take(&mut self.orders);
        orders.retain_mut(|o| {
            if o.symbol != q.symbol {
                return true;
            }
            let up = |price| if o.side == Side::Buy { q.ask >= price } else { q.bid <= price };
            let down = |price| if o.side == Side::Buy { q.ask <= price } else { q.bid >= price };
            if o.kind == OrderKind::StopLimit && up(o.price) {
                (o.kind, o.price) = (OrderKind::Limit, o.stop_limit_price.take().unwrap_or_default());
            }
            let filled = match o.kind {
                OrderKind::Stop => up(o.price),
                OrderKind::Limit => down(o.price),
                _ => false,
            };
            if filled {
                self.fill(o, if o.side == Side::Buy { q.ask } else { q.bid }, q.time);
            }
            !filled
        });
        self.orders = orders;
    }

    fn fill(&mut self, o: &PendingOrder, price: f64, time: i64) {
        self.next_ticket += 1;
        let deal = self.next_ticket.to_string();
        let ticket = if self.fill == Fill::SameTicket { o.ticket.clone() } else { format!("9{}", o.ticket) };
        let told = |id: &str| if self.fill == Fill::Untraced { "0".into() } else { id.to_owned() };
        // Orders do not show their stops here, but the position has them.
        let asked = self.stops.get(&o.ticket).copied().unwrap_or_default();
        self.deals.push(Deal {
            ticket: deal,
            order: told(&o.ticket),
            position: told(&ticket),
            symbol: o.symbol.clone(),
            side: o.side,
            entry: DealEntry::In,
            volume: o.volume,
            price,
            profit: 0.0,
            commission: 0.0,
            swap: 0.0,
            time,
            magic: o.magic.clone(),
            comment: o.comment.clone(),
        });
        self.positions.push(Position {
            ticket,
            symbol: o.symbol.clone(),
            side: o.side,
            volume: o.volume,
            open_price: price,
            open_time: time,
            sl: asked.0,
            tp: asked.1,
            profit: None,
            swap: Some(0.0),
            magic: o.magic.clone(),
            comment: o.comment.clone(),
        });
    }

    fn close(&mut self, ticket: &str, volume: Option<f64>) -> Option<OrderResult> {
        let index = self.positions.iter().position(|p| p.ticket == ticket)?;
        let position = self.positions[index].clone();
        let volume = volume.unwrap_or(position.volume).min(position.volume);
        let quote = self.quote(&position.symbol).ok()?.clone();
        let price = if position.side == Side::Buy { quote.bid } else { quote.ask };
        let profit = self.profit(&position, volume);
        self.next_ticket += 1;
        self.deals.push(Deal {
            ticket: self.next_ticket.to_string(),
            order: self.next_ticket.to_string(),
            position: ticket.into(),
            symbol: position.symbol,
            side: if position.side == Side::Buy { Side::Sell } else { Side::Buy },
            entry: DealEntry::Out,
            volume,
            price,
            profit,
            commission: 0.0,
            swap: 0.0,
            time: quote.time,
            magic: position.magic,
            comment: position.comment,
        });
        self.account.balance = self.account.balance.map(|b| b + profit);
        if position.volume - volume < 1e-9 {
            self.positions.remove(index);
        } else {
            self.positions[index].volume = position.volume - volume;
        }
        Some(result(OrderStatus::Filled, Some(ticket), Some(price), Some(volume)))
    }
}

fn change(value: &mut Option<f64>, change: Change) {
    match change {
        Change::Keep => {}
        Change::Clear => *value = None,
        Change::Set(v) => *value = Some(v),
    }
}

fn not_found() -> ApiError {
    ApiError::new(ErrorCode::NotFound, "no such ticket")
}

#[async_trait]
impl Core for SimCore {
    async fn accounts(&self) -> Result<Vec<AccountInfo>> {
        Ok(vec![self.account(ACCOUNT).await?])
    }

    async fn connection(&self, _: &str) -> Result<ConnectionState> {
        Ok(self.state().connection)
    }

    async fn account(&self, a: &str) -> Result<AccountInfo> {
        if a != ACCOUNT {
            return Err(ApiError::new(ErrorCode::NotFound, "no such account"));
        }
        let state = self.state();
        let floating: f64 = state.positions.iter().map(|p| state.profit(p, p.volume)).sum();
        // Unknown stays unknown, like in the core while the positions are uncertain.
        let known = state.account.equity.filter(|_| !state.unconfirmed);
        let equity = known.and(state.account.balance).map(|b| b + floating);
        let free_margin = state.account.free_margin.filter(|_| equity.is_some());
        Ok(AccountInfo { equity, free_margin, ..state.account.clone() })
    }

    async fn symbols(&self, _: &str) -> Result<Vec<SymbolInfo>> {
        Ok(self.state().symbols.clone())
    }

    async fn quote(&self, _: &str, symbol: &str) -> Result<Quote> {
        self.state().quote(symbol).cloned()
    }

    async fn candles(&self, _: &str, symbol: &str, tf: Timeframe, to: Option<i64>, count: u32) -> Result<Vec<Candle>> {
        let minutes: i64 = match tf {
            Timeframe::M1 => 1,
            Timeframe::M5 => 5,
            Timeframe::M15 => 15,
            Timeframe::M30 => 30,
            Timeframe::H1 => 60,
            Timeframe::H4 => 240,
            Timeframe::D1 => 1440,
            Timeframe::W1 => 10_080,
            Timeframe::MN1 => 43_200,
        };
        let length = minutes * 60_000;
        let q = self.state().quote(symbol)?.clone();
        let running = q.time.div_euclid(length);
        let end = to.map_or(running + 1, |to| (to + length - 1).div_euclid(length)).min(running + 1);
        let price = |n: i64| q.bid * (1.0 + 0.002 * ((n - running) as f64 / 7.0).sin());
        let candle = |n: i64| {
            let (open, close) = (price(n - 1), price(n));
            let (high, low) = (open.max(close) * 1.0002, open.min(close) * 0.9998);
            Candle { time: n * length, open, high, low, close, tick_volume: 100, closed: n < running }
        };
        Ok((end - i64::from(count.min(MAX_CANDLES))..end).map(candle).collect())
    }

    async fn positions(&self, _: &str) -> Result<Vec<Position>> {
        let state = self.state();
        state.confirmed()?;
        let with_profit = |p: &Position| Position { profit: Some(state.profit(p, p.volume)), ..p.clone() };
        Ok(state.positions.iter().map(with_profit).collect())
    }

    async fn pending_orders(&self, _: &str) -> Result<Vec<PendingOrder>> {
        let state = self.state();
        state.confirmed()?;
        Ok(state.orders.clone())
    }

    async fn deals(&self, _: &str, from: i64, to: i64) -> Result<Vec<Deal>> {
        Ok(self.state().deals.iter().filter(|d| (from..to).contains(&d.time)).cloned().collect())
    }

    fn events(&self, _: &str) -> Result<broadcast::Receiver<Event>> {
        Ok(self.events.subscribe())
    }

    async fn watch(&self, _: &str, _: &[String]) -> Result<Watch> {
        Ok(Watch::new(()))
    }

    async fn watch_candles(&self, _: &str, _: &str, _: Timeframe) -> Result<Watch> {
        Ok(Watch::new(()))
    }

    async fn place_order(&self, _: &str, by: &Actor, r: OrderRequest) -> Result<OrderResult> {
        let late = self.state().late;
        let done = self.order(|state| {
            let quote = state.quote(&r.symbol)?.clone();
            state.sent.push(r.clone());
            state.next_ticket += 1;
            let ticket = state.next_ticket.to_string();
            let magic = Some(if *by == Actor::User { "0" } else { "20260" }.to_owned());
            if r.kind == OrderKind::Market {
                let price = if r.side == Side::Buy { quote.ask } else { quote.bid };
                state.positions.push(Position {
                    ticket: ticket.clone(),
                    symbol: r.symbol,
                    side: r.side,
                    volume: r.volume,
                    open_price: price,
                    open_time: quote.time,
                    sl: r.sl,
                    tp: r.tp,
                    profit: None,
                    swap: Some(0.0),
                    magic,
                    comment: r.comment,
                });
                return Ok(result(OrderStatus::Filled, Some(&ticket), Some(price), Some(r.volume)));
            }
            state.stops.insert(ticket.clone(), (r.sl, r.tp));
            state.orders.push(PendingOrder {
                ticket: ticket.clone(),
                symbol: r.symbol,
                side: r.side,
                kind: r.kind,
                volume: r.volume,
                price: r.price.unwrap_or_default(),
                stop_limit_price: r.stop_limit_price,
                // As on a real server, which does not tell them.
                sl: None,
                tp: None,
                magic,
                comment: r.comment,
            });
            Ok(result(OrderStatus::Placed, Some(&ticket), r.price, Some(r.volume)))
        });
        tokio::time::sleep(late).await;
        done
    }

    async fn modify(&self, _: &str, _: &Actor, ticket: &str, m: Modify) -> Result<OrderResult> {
        self.order(|state| {
            state.modified.push(m.clone());
            if let Some(p) = state.positions.iter_mut().find(|p| p.ticket == ticket) {
                if let (true, Some(old), Change::Set(new)) = (m.only_tighter, p.sl, m.sl)
                    && if p.side == Side::Buy { new <= old } else { new >= old }
                {
                    return Err(ApiError::new(ErrorCode::NotTighter, "the stop loss is already as tight or tighter"));
                }
                change(&mut p.sl, m.sl);
                change(&mut p.tp, m.tp);
            } else {
                let o = state.orders.iter_mut().find(|o| o.ticket == ticket).ok_or_else(not_found)?;
                o.price = m.price.unwrap_or(o.price);
                let stops = state.stops.entry(ticket.into()).or_default();
                change(&mut stops.0, m.sl);
                change(&mut stops.1, m.tp);
            }
            Ok(result(OrderStatus::Placed, Some(ticket), None, None))
        })
    }

    async fn cancel(&self, _: &str, _: &Actor, ticket: &str) -> Result<OrderResult> {
        self.order(|state| {
            let index = state.orders.iter().position(|o| o.ticket == ticket).ok_or_else(not_found)?;
            state.orders.remove(index);
            Ok(result(OrderStatus::Placed, Some(ticket), None, None))
        })
    }

    async fn close(&self, _: &str, _: &Actor, ticket: &str, volume: Option<f64>) -> Result<OrderResult> {
        self.order(|state| state.close(ticket, volume).ok_or_else(not_found))
    }
}
