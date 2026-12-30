//! Invented order handling, with the ways of real servers that a client must
//! cope with.
//!
//! Measured at a broker's demo server on 2026-12-29: the list and what of it stays
//! as it was at the login, the messages about positions and pending orders, the
//! sizes of the entries, and the confirmations. Marked with "Assumed":
//! everything else.
//! Each assumption has a switch in [`Trading`] for at least one other way.

use std::collections::HashMap;
use std::time::Duration;

use lv_mt5::wire::{
    AMOUNTS_SIZE, Change, ChangeBody, DealRecord, History, OrderRecord, PositionRecord, TradeRequest, TradeResult,
    command, units_to_lots, write_changes, write_result,
};

use crate::Answer;
use crate::protocol::{ListLayout, ZEROS, action, kind, units};

/// What happened to the subject of a [`Change`].
mod happened {
    pub const NEW: u32 = 0;
    pub const CHANGED: u32 = 1;
    pub const GONE: u32 = 2;
}

/// Money of the account at the start.
const BALANCE: f64 = 10_000.0;

/// How the server treats orders.
#[derive(Debug, Clone, PartialEq)]
pub struct Trading {
    /// 0 request, 1 instant, 2 market, 3 exchange. Other ways are refused.
    pub execution: u32,
    /// Bits: 1 all or nothing, 2 as much as possible.
    pub fillings: u32,
    /// Refuses everything with this code.
    pub refuse: Option<u32>,
    /// Executes orders, but answers with this code.
    pub answer: Option<u32>,
    /// Reports orders as executed that nobody executed.
    pub phantom: bool,
    /// Executes a pending order just before it would be deleted.
    pub fill_on_cancel: bool,
    /// Leaves pending orders alone when the market reaches them.
    pub never_trigger: bool,
    /// Executes only this many lots of a market order.
    pub fill_only: Option<f64>,
    /// Executes orders without saying so.
    pub silent: bool,
    /// Executes orders at once, but answers this much later.
    pub late: Duration,
    /// Executes orders and breaks the connection.
    pub drop_on_trade: bool,
    /// Breaks the connection before an order is executed.
    pub lose_orders: bool,
    /// Sends only the short answer.
    pub short_answers: bool,
    /// Reports an order of another program, without an id, before the own one.
    pub foreign_event: bool,
    /// Never answers for the details of this symbol.
    pub no_details: Option<String>,
    /// Replaces the comments of orders by its own.
    pub own_comments: bool,
    /// Lists positions and orders with this instead of their stop loss and
    /// take profit.
    pub stops_shown_as: Option<f64>,
    pub live_list: LiveList,
    /// Measured: prices come back with a last digit that nobody sent.
    pub price_noise: bool,
    /// Lists positions and orders in a way that nobody can read.
    pub list_garbled: bool,
    pub changes: Changes,
    /// Confirms that an order arrived, executes it and breaks the connection.
    pub half_answer: bool,
    /// Market orders get a price up to this much better or worse. Assumed.
    pub slippage: f64,
    /// Refuses market orders for want of money beyond so many lots in all.
    /// Assumed: the code of real servers.
    pub most_lots: Option<f64>,
    /// Measured: [`ListLayout::End`].
    pub list_layout: ListLayout,
    /// Lists positions with the extra bytes in each of them. No server is known
    /// to do it. Nobody can read a list of two then, but one of one.
    pub wide_positions: bool,
    /// Measured: the list of a new login has the stop loss and take profit that
    /// were set before. `false` needs [`LiveList::Old`] to hide those of orders.
    pub stops_at_login: bool,
    pub pending: PendingNews,
    /// Assumed: `false`, the server tells when a stop limit order becomes a
    /// limit order. If not, nobody can know it before the next login.
    pub untold_activation: bool,
    /// Measured: `false`, a position keeps its ticket when a part is closed.
    pub part_gets_new_ticket: bool,
    /// Measured: `false`, a pending order becomes the position of its ticket.
    pub fill_gets_new_ticket: bool,
    /// Whether the change comes after the confirmation. A real server does both.
    pub confirm_first: bool,
}

/// What the list of positions and orders shows while a connection lasts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LiveList {
    /// Measured: the positions of the login and the current orders.
    OldPositions,
    /// Everything as it was at the login.
    Old,
    Current,
}

/// How the server tells what happens to pending orders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PendingNews {
    /// Measured for all that somebody orders and for a limit order that the
    /// market reached. A change comes as the changed order. A new order and one
    /// that ends come as changed once more.
    Measured,
    /// A change is the end of the old and a new order with the same ticket.
    Replaced,
    /// The end of an order is not told a second time as history.
    Bare,
    /// A change has an operation that nobody knows.
    Odd,
    /// A change is only confirmed.
    Untold,
}

/// An open position or pending order, as it really is.
#[derive(Debug, Clone, PartialEq)]
pub struct Open {
    pub ticket: u64,
    pub symbol: String,
    /// See [`crate::kind`].
    pub kind: u32,
    pub lots: f64,
    pub price: f64,
    pub limit: f64,
    /// 0 for none.
    pub sl: f64,
    pub tp: f64,
    pub comment: String,
}

/// How the server tells that positions and orders changed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Changes {
    Sent,
    /// Not at all.
    Missing,
    /// In a way that nobody can read.
    Garbled,
}

impl Default for Trading {
    fn default() -> Self {
        Self {
            execution: 2,
            fillings: 2,
            refuse: None,
            answer: None,
            phantom: false,
            fill_on_cancel: false,
            never_trigger: false,
            fill_only: None,
            silent: false,
            late: Duration::ZERO,
            drop_on_trade: false,
            lose_orders: false,
            short_answers: false,
            foreign_event: false,
            no_details: None,
            own_comments: false,
            stops_shown_as: None,
            live_list: LiveList::OldPositions,
            price_noise: true,
            list_garbled: false,
            changes: Changes::Sent,
            half_answer: false,
            slippage: 0.0,
            most_lots: None,
            list_layout: ListLayout::End,
            wide_positions: false,
            stops_at_login: true,
            pending: PendingNews::Measured,
            untold_activation: false,
            part_gets_new_ticket: false,
            fill_gets_new_ticket: false,
            confirm_first: false,
        }
    }
}

/// Stands for the end of the connection in a list of answers.
pub const HANG_UP: u16 = u16::MAX;
/// Not a command: the message arrives damaged.
pub const NOISE: u16 = u16::MAX - 1;

#[derive(Clone)]
struct Item {
    ticket: u64,
    symbol: String,
    kind: u32,
    volume: u64,
    price: f64,
    limit: f64,
    sl: f64,
    tp: f64,
    time: u32,
    expiration: u32,
    time_type: u32,
    magic: u64,
    comment: String,
}

/// An amount that the server tells wrongly: it is not a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Garbled {
    Balance,
    /// Of every position.
    Swap,
    /// The profit of every deal.
    Deals,
}

pub(crate) struct Book {
    pub rules: Trading,
    pub garbled: Option<Garbled>,
    pub received: Vec<Vec<u8>>,
    pub deals: Vec<DealRecord>,
    /// What trades earn and lose since the start is in it.
    pub balance: f64,
    positions: Vec<Item>,
    orders: Vec<Item>,
    /// The records of orders that are done.
    finished: Vec<OrderRecord>,
    /// Messages about changes that were not sent yet.
    news: Vec<Vec<Change>>,
    /// The number of the latest entry of each kind.
    numbers: [u32; 3],
    next: u64,
    /// What one lot is and the currency of its profit, by symbol.
    terms: HashMap<String, (f64, String)>,
}

/// Whether a pending order is on the right side of the market.
fn fits(kind: u32, price: f64, limit: f64, (bid, ask): (f64, f64)) -> bool {
    use kind::*;
    price > 0.0
        && match kind {
            BUY_LIMIT => price < ask,
            SELL_LIMIT => price > bid,
            BUY_STOP => price > ask,
            SELL_STOP => price < bid,
            BUY_STOP_LIMIT => price > ask && limit > 0.0 && limit < price,
            SELL_STOP_LIMIT => price < bid && limit > price,
            _ => false,
        }
}

/// Whether the stops are on the right sides of a price.
fn stops_fit(kind: u32, at: f64, sl: f64, tp: f64) -> bool {
    let way = if kind.is_multiple_of(2) { 1.0 } else { -1.0 };
    (sl == 0.0 || (at - sl) * way > 0.0) && (tp == 0.0 || (tp - at) * way > 0.0)
}

/// What came of an order.
struct Outcome {
    code: u32,
    ticket: u64,
    deal: u64,
    volume: u64,
    price: f64,
}

impl Outcome {
    fn refused(code: u32) -> Self {
        Self { code, ticket: 0, deal: 0, volume: 0, price: 0.0 }
    }

    fn done(ticket: u64, volume: u64, price: f64) -> Self {
        Self { code: 10_009, ticket, deal: 0, volume, price }
    }

    fn filled(ticket: u64, volume: u64, price: f64) -> Self {
        Self { deal: ticket + 100_000, ..Self::done(ticket, volume, price) }
    }
}

/// What the server says about a request. Refusals have the code alone.
fn event(op: &TradeRequest, o: &Outcome) -> Answer {
    let (code, deal, order, volume, price) = (o.code, o.deal, o.ticket, o.volume, o.price);
    let result = TradeResult { code, deal, order, volume, price, ..TradeResult::default() };
    (command::TRADE_RESULT, 0, write_result(op, &result))
}

/// The next number that is not the same.
fn noisy(price: f64) -> f64 {
    if price > 0.0 { price.next_up() } else { price }
}

/// The current bid and ask of a symbol.
type Prices<'a> = &'a dyn Fn(&str) -> Option<(f64, f64)>;

impl Book {
    pub fn new(rules: Trading, deals: Vec<DealRecord>, terms: HashMap<String, (f64, String)>) -> Self {
        Self {
            rules,
            garbled: None,
            received: vec![],
            deals,
            balance: BALANCE,
            positions: vec![],
            orders: vec![],
            finished: vec![],
            news: vec![],
            numbers: [546_000, 209_000, 423_000],
            next: 900_001,
            terms,
        }
    }

    pub fn told_balance(&self) -> f64 {
        if self.garbled == Some(Garbled::Balance) { f64::NAN } else { self.balance }
    }

    /// A position of another program.
    pub fn add_foreign(&mut self, symbol: &str, sell: bool, lots: f64, price: f64, time: u32) -> u64 {
        let ticket = self.next;
        self.next += 1;
        let item = Item {
            ticket,
            symbol: symbol.into(),
            kind: sell.into(),
            volume: units(lots),
            price,
            limit: 0.0,
            sl: 0.0,
            tp: 0.0,
            time,
            expiration: 0,
            time_type: 0,
            magic: 4711,
            comment: "bot".into(),
        };
        self.pass_through(&item, ticket);
        self.record(&item, ticket, 0, price, 0.0);
        self.positions.push(item);
        self.tell_position(ticket, symbol, true);
        ticket
    }

    fn told(&self, price: f64) -> f64 {
        if self.rules.price_noise { noisy(price) } else { price }
    }

    fn shown(&self, stop: f64) -> f64 {
        self.rules.stops_shown_as.unwrap_or(self.told(stop))
    }

    /// An order as the server repeats it.
    fn echo(&self, op: &TradeRequest) -> TradeRequest {
        TradeRequest {
            price: self.told(op.price),
            limit_price: self.told(op.limit_price),
            stop_loss: self.told(op.stop_loss),
            take_profit: self.told(op.take_profit),
            ..op.clone()
        }
    }

    fn deal_record(&self, d: &DealRecord) -> DealRecord {
        let profit = if self.garbled == Some(Garbled::Deals) { f64::NAN } else { d.profit };
        DealRecord { price: self.told(d.price), profit, ..d.clone() }
    }

    fn position_record(&self, p: &Item, current: f64) -> PositionRecord {
        PositionRecord {
            ticket: p.ticket,
            time: p.time,
            symbol: p.symbol.as_str().into(),
            side: p.kind,
            open_price: self.told(p.price),
            current_price: self.told(current),
            stop_loss: self.shown(p.sl),
            take_profit: self.shown(p.tp),
            volume: p.volume,
            swap: if self.garbled == Some(Garbled::Swap) { f64::NAN } else { 0.0 },
            magic: p.magic,
            comment: p.comment.as_str().into(),
            ..PositionRecord::default()
        }
    }

    /// `open`: how much of it is not executed yet.
    fn order_record(&self, o: &Item, open: u64, state: u32, position: u64) -> OrderRecord {
        OrderRecord {
            ticket: o.ticket,
            symbol: o.symbol.as_str().into(),
            time: o.time,
            expiry: o.expiration,
            kind: o.kind,
            validity: o.time_type,
            // Market orders have no price here.
            price: if o.kind > kind::SELL { self.told(o.price) } else { 0.0 },
            limit_price: self.told(o.limit),
            stop_loss: self.shown(o.sl),
            take_profit: self.shown(o.tp),
            volume_start: o.volume,
            volume_open: open,
            state,
            magic: o.magic,
            position,
            comment: o.comment.as_str().into(),
        }
    }

    /// The positions. `login`: for the list of a new login.
    pub fn position_list(&self, prices: Prices, login: bool) -> Vec<PositionRecord> {
        let record = |p: &Item| {
            let (bid, ask) = prices(&p.symbol).unwrap_or((p.price, p.price));
            let current = if p.kind == kind::BUY { bid } else { ask };
            self.position_record(&self.listed(p, login), current)
        };
        self.positions.iter().map(record).collect()
    }

    fn listed(&self, i: &Item, login: bool) -> Item {
        let hide = login && !self.rules.stops_at_login;
        let (sl, tp) = if hide { (0.0, 0.0) } else { (i.sl, i.tp) };
        Item { sl, tp, ..i.clone() }
    }

    /// These positions, then the current pending orders.
    pub fn list(&self, positions: &[PositionRecord], login: bool) -> Vec<u8> {
        let order = |o: &Item| self.order_record(&self.listed(o, login), o.volume, 1, 0);
        let orders: Vec<_> = self.orders.iter().map(order).collect();
        if !self.rules.wide_positions {
            return self.rules.list_layout.join(positions, &orders);
        }
        let mut out = (positions.len() as u32).to_le_bytes().to_vec();
        for p in positions {
            out.extend(p.write());
            out.extend([0; ZEROS]);
        }
        // Without positions, all layouts begin with their number and then have the orders.
        out.extend(&ListLayout::Without.join(&[], &orders)[4..]);
        out
    }

    /// The truth, for tests.
    pub fn open(&self) -> (Vec<Open>, Vec<Open>) {
        let open = |i: &Item| Open {
            ticket: i.ticket,
            symbol: i.symbol.clone(),
            kind: i.kind,
            lots: units_to_lots(i.volume),
            price: i.price,
            limit: i.limit,
            sl: i.sl,
            tp: i.tp,
            comment: i.comment.clone(),
        };
        (self.positions.iter().map(open).collect(), self.orders.iter().map(open).collect())
    }

    /// Deals, then finished orders.
    pub fn history(&self, from: i64, to: i64) -> Vec<u8> {
        let asked = |time: u32| (from..=to).contains(&time.into());
        let deals = self.deals.iter().filter(|d| asked(d.time)).map(|d| self.deal_record(d)).collect();
        let orders = self.finished.iter().filter(|o| asked(o.time)).cloned().collect();
        History { deals, orders }.write()
    }

    /// The messages about what changed since the last call.
    pub fn news(&mut self) -> Vec<Answer> {
        let news = std::mem::take(&mut self.news);
        let body = |changes: Vec<Change>| {
            let mut body = write_changes(&changes);
            match self.rules.changes {
                Changes::Sent => Some(body),
                Changes::Missing => None,
                Changes::Garbled => {
                    body.pop();
                    Some(body)
                }
            }
        };
        news.into_iter().filter_map(body).map(|b| (command::CHANGES, 0, b)).collect()
    }

    fn change(&mut self, operation: u32, body: ChangeBody) -> Change {
        // The server counts the changes of all accounts together.
        let number = &mut self.numbers[body.kind() as usize];
        *number += 1 + self.next as u32 % 90;
        Change { number: *number, operation, body }
    }

    fn order_change(&mut self, operation: u32, record: &OrderRecord) -> Change {
        self.change(operation, ChangeBody::Order(Box::new(record.clone())))
    }

    /// A market order is open and done at once.
    fn pass_through(&mut self, item: &Item, position: u64) {
        let open = self.order_record(item, item.volume, 1, 0);
        let mut news = vec![self.order_change(happened::NEW, &open)];
        news.extend(self.finish(item, position));
        self.news.push(news);
    }

    /// The end of an order, executed or, without a position, deleted.
    fn finish(&mut self, item: &Item, position: u64) -> Vec<Change> {
        let (open, state) = if position == 0 { (item.volume, 2) } else { (0, 4) };
        let record = self.order_record(item, open, state, position);
        self.finished.push(record.clone());
        let mut news = vec![];
        if self.rules.pending == PendingNews::Measured && item.kind > kind::SELL {
            let before = self.order_record(item, item.volume, 1, 0);
            news.push(self.order_change(happened::CHANGED, &before));
        }
        news.push(self.order_change(happened::GONE, &record));
        if self.rules.pending != PendingNews::Bare || item.kind <= kind::SELL {
            news.push(self.change(happened::NEW, ChangeBody::Finished(Box::new(record))));
        }
        news
    }

    fn tell_order(&mut self, ticket: u64, what: u32) {
        let Some(o) = self.orders.iter().find(|o| o.ticket == ticket) else { return };
        let record = self.order_record(o, o.volume, 1, 0);
        let operations: &[u32] = match self.rules.pending {
            PendingNews::Replaced if what == happened::CHANGED => &[happened::GONE, happened::NEW],
            PendingNews::Odd if what == happened::CHANGED => &[3],
            PendingNews::Untold if what == happened::CHANGED => return,
            PendingNews::Measured if what == happened::NEW => &[happened::NEW, happened::CHANGED],
            _ => &[what],
        };
        let news = operations.iter().map(|o| self.order_change(*o, &record)).collect();
        self.news.push(news);
    }

    /// The position after a change, by the latest deal or without one.
    fn tell_position(&mut self, ticket: u64, symbol: &str, by_deal: bool) {
        let after = match self.positions.iter().find(|p| p.ticket == ticket) {
            Some(p) => self.position_record(p, p.price),
            None => PositionRecord { ticket, symbol: symbol.into(), ..PositionRecord::default() },
        };
        let deal = self.deals.last().filter(|_| by_deal).map(|d| self.deal_record(d)).unwrap_or_default();
        let mut amounts = [0; AMOUNTS_SIZE];
        if by_deal {
            amounts[..8].copy_from_slice(&self.balance.to_le_bytes());
        }
        let operation = if by_deal { happened::NEW } else { happened::CHANGED };
        let body = ChangeBody::Deal { deal: Box::new(deal), position: Box::new(after), amounts };
        let news = self.change(operation, body);
        self.news.push(vec![news]);
    }

    /// An order of another program on the same account.
    pub fn foreign(&mut self, op: &TradeRequest, prices: Prices, time: u32) -> Vec<Answer> {
        let outcome = self.execute(op, prices, time);
        self.report(op, &outcome)
    }

    /// What the server tells about an order, in the order of a real one.
    fn report(&mut self, op: &TradeRequest, outcome: &Outcome) -> Vec<Answer> {
        let op = &self.echo(op);
        let mut out = vec![event(op, &Outcome::refused(10_002))];
        let mut news = self.news().into_iter();
        if !self.rules.confirm_first {
            out.extend(news.next());
        }
        out.push(event(op, outcome));
        out.extend(news);
        out
    }

    /// `None` breaks the connection.
    pub fn trade(&mut self, body: &[u8], prices: Prices, time: u32) -> Option<Vec<Answer>> {
        self.received.push(body.to_vec());
        let short = |code: u32| (command::TRADE, 0, code.to_le_bytes().to_vec());
        let op = match TradeRequest::read(body) {
            Some(op) if body.len() == TradeRequest::SIZE => &op.clone(),
            _ => return Some(vec![short(10_013)]),
        };
        if self.rules.lose_orders {
            return None;
        }
        let mut outcome = match self.rules.refuse {
            Some(code) => Outcome::refused(code),
            None if self.rules.phantom => Outcome::filled(self.next, op.volume, 1.0),
            None => self.execute(op, prices, time),
        };
        if let Some(code) = self.rules.answer {
            outcome = Outcome::refused(code);
        }
        if self.rules.drop_on_trade {
            return None;
        }
        if self.rules.half_answer {
            return Some(vec![short(0), event(op, &Outcome::refused(10_002)), (HANG_UP, 0, vec![])]);
        }
        if self.rules.silent {
            return Some(self.news());
        }
        if self.rules.short_answers {
            let mut out = vec![short(outcome.code)];
            out.extend(self.news());
            return Some(out);
        }
        let mut out = vec![short(0)];
        let own = self.report(op, &outcome);
        if self.rules.foreign_event {
            let other = TradeRequest { number: 0, ..op.clone() };
            let ticket = self.add_foreign("EURUSD", false, 5.0, 1.0, time);
            let news = self.news();
            out.push(event(&other, &Outcome::filled(ticket, units(5.0), 1.0)));
            out.extend(own);
            out.extend(news);
        } else {
            out.extend(own);
        }
        Some(out)
    }

    fn execute(&mut self, op: &TradeRequest, prices: Prices, time: u32) -> Outcome {
        const INVALID: u32 = 10_013;
        const INVALID_VOLUME: u32 = 10_014;
        const INVALID_PRICE: u32 = 10_015;
        const INVALID_STOPS: u32 = 10_016;
        const INVALID_FILL: u32 = 10_030;
        const NO_CHANGE: u32 = 10_025;
        const POSITION_CLOSED: u32 = 10_036;
        const NO_MONEY: u32 = 10_019;
        let (act, kind, volume, position) = (op.action, op.kind, op.volume, op.position);
        let symbol = op.symbol.to_string();
        let Some((bid, ask)) = prices(&symbol) else { return Outcome::refused(INVALID) };
        let mut item = Item {
            ticket: self.next,
            symbol: symbol.clone(),
            kind,
            volume,
            price: op.price,
            limit: op.limit_price,
            sl: op.stop_loss,
            tp: op.take_profit,
            time,
            expiration: op.expiry,
            time_type: op.validity,
            magic: 0,
            comment: if self.rules.own_comments { "broker".into() } else { op.comment.to_string() },
        };
        match act {
            action::INSTANT | action::MARKET | action::EXCHANGE => {
                if act != self.rules.execution + 1 || item.price <= 0.0 || kind > 1 {
                    return Outcome::refused(INVALID);
                }
                if act != action::INSTANT && op.filling < 2 && self.rules.fillings & (1 << op.filling) == 0 {
                    return Outcome::refused(INVALID_FILL);
                }
                if !volume.is_multiple_of(units(0.01)) || volume == 0 {
                    return Outcome::refused(INVALID_VOLUME);
                }
                let filled = self.rules.fill_only.map_or(volume, |l| volume.min(units(l)));
                let code = if filled < volume { 10_010 } else { 10_009 };
                let slip = crate::prices::noise(self.next as i64) * self.rules.slippage;
                let at = if kind == kind::BUY { ask } else { bid } + slip;
                let at = (at * 1e5).round() / 1e5;
                let ticket = self.next;
                if position == 0 {
                    let held: u64 = self.positions.iter().map(|p| p.volume).sum();
                    if self.rules.most_lots.is_some_and(|most| held + volume > units(most)) {
                        return Outcome::refused(NO_MONEY);
                    }
                    if !stops_fit(kind, if kind == 0 { bid } else { ask }, item.sl, item.tp) {
                        return Outcome::refused(INVALID_STOPS);
                    }
                    (item.price, item.volume) = (at, filled);
                    self.pass_through(&item, ticket);
                    self.record(&item, ticket, 0, at, 0.0);
                    self.positions.push(item);
                    self.tell_position(ticket, &symbol, true);
                } else {
                    let Some(i) = self.positions.iter().position(|p| p.ticket == position && p.symbol == symbol) else {
                        return Outcome::refused(POSITION_CLOSED);
                    };
                    let p = &mut self.positions[i];
                    if volume > p.volume || p.kind == kind {
                        return Outcome::refused(INVALID_VOLUME);
                    }
                    p.volume -= filled;
                    // Measured for an empty comment, assumed for others.
                    p.comment.clone_from(&item.comment);
                    let way = if p.kind == kind::BUY { 1.0 } else { -1.0 };
                    let gain = (at - p.price) * way * units_to_lots(filled);
                    if p.volume == 0 {
                        self.positions.remove(i);
                    }
                    item.volume = filled;
                    self.pass_through(&item, position);
                    let profit = self.in_euros(&symbol, gain, prices);
                    self.record(&item, position, 1, at, profit);
                    let rest = self.positions.iter_mut().find(|p| p.ticket == position);
                    if let Some(p) = rest.filter(|_| self.rules.part_gets_new_ticket) {
                        let new = ticket + 50_000;
                        p.ticket = new;
                        self.tell_position(position, &symbol, true);
                        self.tell_position(new, &symbol, false);
                    } else {
                        self.tell_position(position, &symbol, true);
                    }
                }
                self.next += 1;
                Outcome { code, ..Outcome::filled(ticket, filled, at) }
            }
            action::PLACE => {
                if !fits(kind, item.price, item.limit, (bid, ask)) {
                    return Outcome::refused(INVALID_PRICE);
                }
                if !stops_fit(kind, if kind > 5 { item.limit } else { item.price }, item.sl, item.tp) {
                    return Outcome::refused(INVALID_STOPS);
                }
                self.next += 1;
                let ticket = item.ticket;
                self.orders.push(item);
                self.tell_order(ticket, happened::NEW);
                Outcome::done(ticket, volume, 0.0)
            }
            action::SET_STOPS => match self.positions.iter_mut().find(|p| p.ticket == position) {
                Some(p) if (p.sl, p.tp) == (item.sl, item.tp) => Outcome::refused(NO_CHANGE),
                Some(p) if !stops_fit(p.kind, if p.kind == 0 { bid } else { ask }, item.sl, item.tp) => {
                    Outcome::refused(INVALID_STOPS)
                }
                Some(p) => {
                    (p.sl, p.tp) = (item.sl, item.tp);
                    self.tell_position(position, &symbol, false);
                    Outcome::done(0, 0, 0.0)
                }
                None => Outcome::refused(POSITION_CLOSED),
            },
            action::REVISE => match self.orders.iter_mut().find(|o| o.ticket == op.order) {
                Some(o) if (o.price, o.limit, o.sl, o.tp) == (item.price, item.limit, item.sl, item.tp) => {
                    Outcome::refused(NO_CHANGE)
                }
                Some(o) if !fits(o.kind, item.price, item.limit, (bid, ask)) => Outcome::refused(INVALID_PRICE),
                Some(o) if !stops_fit(o.kind, if o.kind > 5 { item.limit } else { item.price }, item.sl, item.tp) => {
                    Outcome::refused(INVALID_STOPS)
                }
                Some(o) => {
                    // Only a stop limit order has a second price.
                    let limit = if o.kind > 5 { item.limit } else { 0.0 };
                    (o.price, o.limit, o.sl, o.tp) = (item.price, limit, item.sl, item.tp);
                    self.tell_order(op.order, happened::CHANGED);
                    Outcome::done(op.order, 0, 0.0)
                }
                None => Outcome::refused(INVALID),
            },
            action::CANCEL => {
                if self.rules.fill_on_cancel {
                    self.fill(op.order, time);
                }
                let Some(i) = self.orders.iter().position(|o| o.ticket == op.order) else {
                    return Outcome::refused(INVALID);
                };
                let gone = self.orders.remove(i);
                let news = self.finish(&gone, 0);
                self.news.push(news);
                Outcome::done(op.order, 0, 0.0)
            }
            _ => Outcome::refused(INVALID),
        }
    }

    /// What happens by itself when the market gets there. Assumed, except that
    /// a position closes by a deal: how the server tells it, that a stop limit
    /// order turns into a limit order, and the comments.
    pub fn trigger(&mut self, prices: Prices, time: u32) -> Vec<Answer> {
        if self.rules.never_trigger {
            return vec![];
        }
        for ticket in self.orders.iter().map(|o| o.ticket).collect::<Vec<_>>() {
            let Some(o) = self.orders.iter_mut().find(|o| o.ticket == ticket) else { continue };
            let Some((bid, ask)) = prices(&o.symbol) else { continue };
            let placed = match o.kind {
                kind::BUY_STOP_LIMIT if ask >= o.price => kind::BUY_LIMIT,
                kind::SELL_STOP_LIMIT if bid <= o.price => kind::SELL_LIMIT,
                _ => o.kind,
            };
            if placed != o.kind {
                (o.kind, o.price, o.limit) = (placed, o.limit, 0.0);
                if !self.rules.untold_activation {
                    // Another matter than changes that somebody ordered.
                    let rule = self.rules.pending;
                    if rule == PendingNews::Untold {
                        self.rules.pending = PendingNews::Measured;
                    }
                    self.tell_order(ticket, happened::CHANGED);
                    self.rules.pending = rule;
                }
                continue;
            }
            let reached = match o.kind {
                kind::BUY_LIMIT => ask <= o.price,
                kind::SELL_LIMIT => bid >= o.price,
                kind::BUY_STOP => ask >= o.price,
                kind::SELL_STOP => bid <= o.price,
                _ => false,
            };
            if reached {
                self.fill(ticket, time);
            }
        }
        for i in (0..self.positions.len()).rev() {
            let p = &self.positions[i];
            let Some((bid, ask)) = prices(&p.symbol) else { continue };
            let (at, way) = if p.kind == kind::BUY { (bid, 1.0) } else { (ask, -1.0) };
            let why = if p.sl > 0.0 && (at - p.sl) * way <= 0.0 {
                format!("[sl {}]", p.sl)
            } else if p.tp > 0.0 && (at - p.tp) * way >= 0.0 {
                format!("[tp {}]", p.tp)
            } else {
                continue;
            };
            let p = self.positions.remove(i);
            let ticket = self.next;
            self.next += 1;
            let profit = self.in_euros(&p.symbol, (at - p.price) * way * units_to_lots(p.volume), prices);
            let out = Item { ticket, kind: 1 - p.kind, sl: 0.0, tp: 0.0, time, comment: why, ..p.clone() };
            self.pass_through(&out, p.ticket);
            self.record(&out, p.ticket, 1, at, profit);
            self.tell_position(p.ticket, &p.symbol, true);
        }
        self.news()
    }

    /// The market reached a pending order.
    fn fill(&mut self, ticket: u64, time: u32) {
        let Some(i) = self.orders.iter().position(|o| o.ticket == ticket) else { return };
        let mut item = self.orders.remove(i);
        let position = if self.rules.fill_gets_new_ticket { ticket + 50_000 } else { ticket };
        let news = self.finish(&item, position);
        self.news.push(news);
        (item.kind, item.limit, item.time) = (item.kind % 2, 0.0, time);
        self.record(&item, position, 0, item.price, 0.0);
        let symbol = item.symbol.clone();
        item.ticket = position;
        self.positions.push(item);
        self.tell_position(position, &symbol, true);
    }

    /// What a change of the price times lots is in the money of the account.
    /// Without a price for its currency it stays in that. Assumed: the middle
    /// of the price, and whole cents.
    fn in_euros(&self, symbol: &str, gain: f64, prices: Prices) -> f64 {
        let (contract, currency) = self.terms.get(symbol).map_or((1.0, "EUR"), |(c, m)| (*c, m));
        let rate = |pair: &str| prices(pair).map(|(bid, ask)| f64::midpoint(bid, ask));
        let one_euro = if currency == "EUR" {
            Some(1.0)
        } else {
            rate(&format!("EUR{currency}")).or_else(|| Some(rate("EURUSD")? * rate(&format!("USD{currency}"))?))
        };
        (gain * contract / one_euro.unwrap_or(1.0) * 100.0).round() / 100.0
    }

    fn record(&mut self, item: &Item, position: u64, entry: u32, price: f64, profit: f64) {
        self.balance += profit;
        self.deals.push(DealRecord {
            ticket: item.ticket + 100_000,
            order: item.ticket,
            time: item.time,
            symbol: item.symbol.as_str().into(),
            kind: item.kind,
            entry,
            price,
            volume: item.volume,
            profit,
            magic: item.magic,
            position,
            comment: item.comment.as_str().into(),
            ..DealRecord::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profits_are_in_the_money_of_the_account() {
        let terms = [
            ("EURUSD", 100_000.0, "USD"),
            ("USDJPY", 100_000.0, "JPY"),
            ("EURGBP", 100_000.0, "GBP"),
            ("US500", 1.0, "USD"),
            ("GER40", 1.0, "EUR"),
        ];
        let terms = terms.map(|(name, contract, currency)| (name.into(), (contract, currency.into())));
        let book = Book::new(Trading::default(), vec![], terms.into());
        let prices = |name: &str| match name {
            "EURUSD" => Some((1.2499, 1.2501)),
            "USDJPY" => Some((160.0, 160.0)),
            "EURGBP" => Some((0.8, 0.8)),
            _ => None,
        };
        let euros = |symbol, gain| book.in_euros(symbol, gain, &prices);
        assert_eq!(euros("EURUSD", 0.001 * 0.1), 8.0);
        assert_eq!(euros("USDJPY", -0.2), -100.0);
        assert_eq!(euros("EURGBP", 0.0001), 12.5);
        assert_eq!(euros("US500", 10.0), 8.0);
        assert_eq!(euros("GER40", 10.0), 10.0);
    }
}
