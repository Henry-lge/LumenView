//! What is known about positions and pending orders during one login.
//!
//! The list of the server shows positions as they were at the login, so it is
//! read once and every change is applied to it. The ledger also knows when it
//! cannot be trusted: a change got lost, or one that has to come is still
//! missing.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crate::model::{Holdings, PendingOrder, Position, Side, Stop};
use crate::wire::{
    Change, ChangeBody, DealRecord, History, OpenList, OrderRecord, PositionRecord, TradeRequest,
    TradeResult,
};

/// How many recent entries are kept to find the effect of a request.
const RECENT: usize = 1024;

/// More requests than this without an effect cannot be sorted out any more.
const MOST_AWAITED: usize = 256;

/// Stop loss and take profit by ticket.
type Stops = HashMap<u64, (Stop, Stop)>;

/// Stops of the login before.
#[derive(Default)]
pub(crate) struct KnownStops {
    positions: Stops,
    orders: Stops,
}

/// Actions of a trade request.
pub(crate) mod action {
    pub(crate) const INSTANT: u32 = 2;
    pub(crate) const MARKET: u32 = 3;
    pub(crate) const EXCHANGE: u32 = 4;
    pub(crate) const PLACE: u32 = 5;
    pub(crate) const STOPS: u32 = 6;
    pub(crate) const REVISE: u32 = 7;
    pub(crate) const CANCEL: u32 = 8;
}

/// A trace of an entry that arrived.
enum Trace {
    Deal {
        ticket: u64,
        order: u64,
        position: u64,
        symbol: String,
        side: u32,
        volume: u64,
    },
    Order {
        ticket: u64,
        symbol: String,
        kind: u32,
        price: f64,
    },
}

/// A request that has to be followed by a change.
struct Awaited {
    request: TradeRequest,
    /// Tickets from the result, 0 if there are none.
    deal: u64,
    order: u64,
    /// Entries before this one cannot belong to it.
    since: u64,
}

/// Something arrived that could not be read. Perhaps nothing is missing.
struct Suspicion {
    why: String,
    /// Changed stops may be missing.
    stops: bool,
}

/// Positions and pending orders of one login.
#[derive(Default)]
pub(crate) struct Ledger {
    /// What the list said at the login; `None` until it was read.
    first: Option<OpenList>,
    positions: BTreeMap<u64, Position>,
    orders: BTreeMap<u64, OrderRecord>,
    /// Pending orders whose stop loss or take profit the server left out.
    orders_without_stops: HashMap<u64, (bool, bool)>,
    /// Changes that arrived before the list.
    held: Vec<Change>,
    last_number: [Option<u32>; 3],
    recent: VecDeque<(u64, Trace)>,
    entries: u64,
    awaited: Vec<Awaited>,
    /// Deals of this login that closed something.
    closes: HashSet<u64>,
    /// Closing deals that were known before this login, so the list has them.
    earlier_closes: HashSet<u64>,
    suspicion: Option<Suspicion>,
    suspicions: u64,
    /// Why nothing here can be trusted until the next login.
    doubt: Option<String>,
}

impl Ledger {
    /// Starts with the list of the login, then applies what arrived before it.
    pub(crate) fn start(&mut self, list: OpenList, before: &KnownStops) {
        self.positions = list
            .positions
            .iter()
            .map(|record| (record.ticket, Position::from(record.clone())))
            .collect();
        self.orders = pending(&list.orders);
        self.first = Some(list);
        for change in std::mem::take(&mut self.held) {
            self.follow(change);
        }
        self.mark_missing_stops(before);
        self.settle();
    }

    /// If no stop that was known before is shown any more, the server left them out.
    fn mark_missing_stops(&mut self, before: &KnownStops) {
        let lost = left_out(&before.positions, |ticket| {
            let position = self.positions.get(&ticket)?;
            Some((position.stop_loss, position.take_profit))
        });
        for (ticket, (loss, profit)) in lost {
            if let Some(position) = self.positions.get_mut(&ticket) {
                if loss {
                    position.stop_loss = Stop::Missing;
                }
                if profit {
                    position.take_profit = Stop::Missing;
                }
            }
        }
        self.orders_without_stops = left_out(&before.orders, |ticket| {
            let order = self.order(ticket)?;
            Some((order.stop_loss, order.take_profit))
        });
    }

    /// Applies one entry, or keeps it until the list is there.
    pub(crate) fn apply(&mut self, change: Change) {
        let kind = change.body.kind() as usize;
        if self.last_number[kind].is_some_and(|last| change.number <= last) {
            self.distrust("changes arrived in the wrong order");
        }
        self.last_number[kind] = Some(change.number);
        if self.first.is_none() {
            self.held.push(change);
        } else {
            self.follow(change);
            self.settle();
        }
    }

    fn follow(&mut self, change: Change) {
        match change.body {
            ChangeBody::Order(order) => {
                self.trace_order(&order);
                self.orders_without_stops.remove(&order.ticket);
                if change.operation == 2 || order.is_market() {
                    self.orders.remove(&order.ticket);
                } else {
                    self.orders.insert(order.ticket, *order);
                }
            }
            ChangeBody::Finished(order) => {
                self.trace_order(&order);
                self.orders.remove(&order.ticket);
                self.orders_without_stops.remove(&order.ticket);
            }
            ChangeBody::Deal { deal, position, .. } => {
                if change.operation == 0 {
                    self.trace_deal(&deal);
                    if deal.closes() {
                        self.closes.insert(deal.ticket);
                    }
                    if !deal.is_trade() {
                        return;
                    }
                }
                self.follow_position(*position);
            }
        }
    }

    fn follow_position(&mut self, record: PositionRecord) {
        if record.volume == 0 {
            self.positions.remove(&record.ticket);
            return;
        }
        let mut position = Position::from(record);
        if let Some(known) = self.positions.get(&position.ticket)
            && position.comment.is_empty()
        {
            // Another program closed a part without repeating the comment.
            position.comment = known.comment.clone();
        }
        self.positions.insert(position.ticket, position);
    }

    fn trace_order(&mut self, order: &OrderRecord) {
        self.trace(Trace::Order {
            ticket: order.ticket,
            symbol: order.symbol.to_string(),
            kind: order.kind,
            price: order.price,
        });
    }

    fn trace_deal(&mut self, deal: &DealRecord) {
        self.trace(Trace::Deal {
            ticket: deal.ticket,
            order: deal.order,
            position: deal.position,
            symbol: deal.symbol.to_string(),
            side: deal.kind,
            volume: deal.volume,
        });
    }

    fn trace(&mut self, trace: Trace) {
        self.entries += 1;
        self.recent.push_back((self.entries, trace));
        if self.recent.len() > RECENT {
            self.recent.pop_front();
        }
    }

    /// Mark to pass on when a request that is sent now has to be found later.
    pub(crate) fn mark(&self) -> u64 {
        self.entries
    }

    /// A request was accepted, so its change has to come or was here already.
    pub(crate) fn expect(&mut self, request: &TradeRequest, result: &TradeResult, since: u64) {
        self.forget(request.number);
        self.awaited.push(Awaited {
            request: request.clone(),
            deal: result.deal,
            order: result.order,
            since,
        });
        self.settle();
    }

    /// Nobody knows what became of a request.
    pub(crate) fn expect_unclear(&mut self, request: &TradeRequest, since: u64) {
        self.expect(request, &TradeResult::default(), since);
    }

    /// The outcome of a request is known now, or it had none.
    pub(crate) fn forget(&mut self, number: u32) {
        self.awaited
            .retain(|awaited| awaited.request.number != number);
    }

    fn settle(&mut self) {
        if self.first.is_none() {
            return;
        }
        let mut awaited = std::mem::take(&mut self.awaited);
        awaited.retain(|awaited| !self.has_effect(awaited));
        self.awaited = awaited;
        if self.awaited.len() > MOST_AWAITED {
            self.distrust("too many changes are missing");
        }
    }

    fn has_effect(&self, awaited: &Awaited) -> bool {
        let request = &awaited.request;
        let mut recent = self
            .recent
            .iter()
            .filter(|(number, _)| *number > awaited.since)
            .map(|(_, trace)| trace);
        let near =
            |a: f64, b: f64| (a - b).abs() < 0.5 * 10f64.powi(-(request.digits.min(15) as i32));
        let same_stop =
            |stop: Stop, wanted: f64| stop.write().is_some_and(|price| near(price, wanted));
        match request.action {
            action::PLACE => recent.any(|trace| match trace {
                Trace::Order {
                    ticket,
                    symbol,
                    kind,
                    price,
                } => {
                    if awaited.order != 0 {
                        *ticket == awaited.order
                    } else {
                        *symbol == *request.symbol
                            && *kind == request.kind
                            && near(*price, request.price)
                    }
                }
                Trace::Deal { order, .. } => awaited.order != 0 && *order == awaited.order,
            }),
            action::STOPS => self
                .positions
                .get(&request.position)
                .is_none_or(|position| {
                    same_stop(position.stop_loss, request.stop_loss)
                        && same_stop(position.take_profit, request.take_profit)
                }),
            action::REVISE => self.orders.get(&request.order).is_none_or(|order| {
                near(order.price, request.price)
                    && near(order.limit_price, request.limit_price)
                    && near(order.stop_loss, request.stop_loss)
                    && near(order.take_profit, request.take_profit)
            }),
            action::CANCEL => !self.orders.contains_key(&request.order),
            // Market orders, and actions of other programs that are not known.
            _ => recent.any(|trace| match trace {
                Trace::Deal {
                    ticket,
                    order,
                    position,
                    symbol,
                    side,
                    volume,
                } => {
                    if awaited.deal != 0 {
                        *ticket == awaited.deal
                    } else if awaited.order != 0 {
                        *order == awaited.order
                    } else {
                        *symbol == *request.symbol
                            && *side == request.kind
                            && *volume <= request.volume
                            && (request.position == 0 || *position == request.position)
                    }
                }
                Trace::Order { .. } => false,
            }),
        }
    }

    /// Nothing here counts any more until the next login.
    pub(crate) fn distrust(&mut self, why: &str) {
        self.doubt.get_or_insert_with(|| why.to_string());
    }

    /// Something could not be read. A comparison has to show whether anything is
    /// missing; `stops` tells that it could have been a change of stops.
    pub(crate) fn suspect(&mut self, why: &str, stops: bool) {
        self.suspicions += 1;
        let suspicion = self.suspicion.get_or_insert_with(|| Suspicion {
            why: why.to_string(),
            stops,
        });
        suspicion.stops |= stops;
    }

    /// Whether something could not be read and was not cleared up yet.
    pub(crate) fn is_suspected(&self) -> bool {
        self.suspicion.is_some()
    }

    /// How many suspicions there were, to pass on to [`Self::clear`].
    pub(crate) fn suspicions(&self) -> u64 {
        self.suspicions
    }

    /// A comparison that began at `since` fitted. An error means that something
    /// unreadable arrived meanwhile.
    pub(crate) fn clear(&mut self, since: u64) -> Result<(), String> {
        if since == self.suspicions {
            self.suspicion = None;
        }
        self.uncertainty().map_or(Ok(()), Err)
    }

    /// Tells which closing deals happened before this login.
    pub(crate) fn set_earlier_closes(&mut self, closes: HashSet<u64>) {
        self.earlier_closes = closes;
    }

    /// Whether only a new login can help.
    pub(crate) fn is_distrusted(&self) -> bool {
        self.doubt.is_some()
    }

    /// Why positions cannot be given out right now.
    pub(crate) fn uncertainty(&self) -> Option<String> {
        let suspicion = self.suspicion.as_ref();
        self.firm_uncertainty()
            .or_else(|| suspicion.map(|suspicion| suspicion.why.clone()))
    }

    /// What no comparison can clear up.
    fn firm_uncertainty(&self) -> Option<String> {
        if let Some(doubt) = &self.doubt {
            Some(doubt.clone())
        } else if self.first.is_none() {
            Some("the list was not read yet".into())
        } else if !self.awaited.is_empty() {
            Some("the effect of a trade request is still missing".into())
        } else {
            None
        }
    }

    /// Positions and pending orders as they are known.
    pub(crate) fn holdings(&self) -> Holdings {
        Holdings {
            positions: self.positions.values().cloned().collect(),
            orders: self.pending_orders().collect(),
        }
    }

    fn pending_orders(&self) -> impl Iterator<Item = PendingOrder> {
        self.orders.values().filter_map(|record| {
            let mut order = PendingOrder::read(record)?;
            if let Some((loss, profit)) = self.orders_without_stops.get(&order.ticket) {
                if *loss {
                    order.stop_loss = Stop::Missing;
                }
                if *profit {
                    order.take_profit = Stop::Missing;
                }
            }
            Some(order)
        })
    }

    /// One pending order.
    pub(crate) fn order(&self, ticket: u64) -> Option<PendingOrder> {
        self.pending_orders().find(|order| order.ticket == ticket)
    }

    /// One position.
    pub(crate) fn position(&self, ticket: u64) -> Option<&Position> {
        self.positions.get(&ticket)
    }

    /// Symbols of open positions.
    pub(crate) fn symbols(&self) -> impl Iterator<Item = &str> {
        self.positions
            .values()
            .map(|position| position.symbol.as_str())
    }

    /// Stops to compare with after the next login.
    pub(crate) fn stops(&self) -> KnownStops {
        let positions = self.positions.iter();
        let orders = self.pending_orders();
        KnownStops {
            positions: positions
                .map(|(ticket, p)| (*ticket, (p.stop_loss, p.take_profit)))
                .collect(),
            orders: orders
                .map(|o| (o.ticket, (o.stop_loss, o.take_profit)))
                .collect(),
        }
    }

    /// Whether the list was read, so that [`Self::stops`] says something.
    pub(crate) fn has_started(&self) -> bool {
        self.first.is_some()
    }

    /// Opening time of the oldest position that is or was open during this login.
    pub(crate) fn oldest(&self) -> Option<i64> {
        let first = self.first.iter().flat_map(|list| &list.positions);
        let first = first.map(|position| i64::from(position.time));
        first
            .chain(self.positions.values().map(|position| position.time))
            .min()
    }

    /// Compares with what the server says now. An error names the difference.
    ///
    /// `history` has to reach back before the oldest position.
    pub(crate) fn compare(
        &self,
        hedging: bool,
        history: &History,
        list: &OpenList,
    ) -> Result<(), String> {
        if let Some(why) = self.firm_uncertainty() {
            return Err(why);
        }
        let first = self.first.as_ref().ok_or("the list was not read yet")?;
        if hedging {
            self.compare_volumes(first, history)?;
        }
        if history
            .orders
            .iter()
            .any(|order| self.orders.contains_key(&order.ticket))
        {
            return Err("a pending order is finished already".into());
        }
        let positions: BTreeMap<_, _> =
            list.positions.iter().map(|p| (p.ticket, seen(p))).collect();
        let at_login: BTreeMap<_, _> = first
            .positions
            .iter()
            .map(|p| (p.ticket, seen(p)))
            .collect();
        let now: BTreeMap<_, _> = self.positions.iter().map(|(t, p)| (*t, kept(p))).collect();
        if positions != at_login && !same_positions(&positions, &now) {
            return Err("the positions differ from the list".into());
        }
        let (listed, orders_at_login) = (pending(&list.orders), pending(&first.orders));
        let orders = order_keys(&listed);
        if orders != order_keys(&self.orders) && orders != order_keys(&orders_at_login) {
            return Err("the pending orders differ from the list".into());
        }
        if let Some(suspicion) = &self.suspicion {
            // Without the deals a lost change of a position would go unnoticed.
            if !hedging {
                return Err(suspicion.why.clone());
            }
            if orders != order_keys(&self.orders) {
                return Err("the pending orders differ from the list".into());
            }
            // A list that still shows the login says nothing about stops.
            if suspicion.stops && !self.positions.is_empty() && positions == at_login {
                return Err(suspicion.why.clone());
            }
        }
        Ok(())
    }

    /// The volume of a position is what its deals opened minus what they closed.
    fn compare_volumes(&self, first: &OpenList, history: &History) -> Result<(), String> {
        let mut deals: HashMap<u64, Vec<&DealRecord>> = HashMap::new();
        for deal in history.deals.iter().filter(|deal| deal.is_trade()) {
            deals.entry(deal.position).or_default().push(deal);
        }
        for position in self.positions.values() {
            let deals = deals.remove(&position.ticket).unwrap_or_default();
            if !self.fits_deals(position, &deals, first) {
                return Err("a position does not match its deals".into());
            }
        }
        // Below zero: opened before the time that was asked for, and closed by now.
        let missing = |deals: &Vec<&DealRecord>| !turned(deals) && balance(deals) > 0;
        if deals.values().any(missing) {
            return Err("a position is missing".into());
        }
        Ok(())
    }

    fn fits_deals(&self, position: &Position, deals: &[&DealRecord], first: &OpenList) -> bool {
        if turned(deals) {
            // The volume of such a deal closes one side and opens the other.
            return true;
        }
        let side = position.side.number();
        let volume = crate::wire::lots_to_units(position.lots).map_or(0, i128::from);
        if deals.iter().any(|deal| deal.entry == 0) {
            let mut opening = deals.iter().filter(|deal| deal.entry == 0);
            return opening.all(|deal| deal.kind == side) && balance(deals) == volume;
        }
        // The server does not give out the opening deal any more. Then the list
        // of the login counts, minus what was closed since.
        let Some(listed) = first.positions.iter().find(|p| p.ticket == position.ticket) else {
            return false;
        };
        let (since, before): (Vec<&DealRecord>, Vec<_>) = deals
            .iter()
            .partition(|deal| self.closes.contains(&deal.ticket));
        // A closing deal that nobody told about could have come after the login.
        before
            .iter()
            .all(|deal| self.earlier_closes.contains(&deal.ticket))
            && listed.side == side
            && i128::from(listed.volume) + balance(&since) == volume
    }
}

fn turned(deals: &[&DealRecord]) -> bool {
    deals.iter().any(|deal| deal.entry == 2)
}

/// Opened minus closed volume.
fn balance(deals: &[&DealRecord]) -> i128 {
    let signed = |deal: &&DealRecord| {
        let volume = i128::from(deal.volume);
        if deal.closes() { -volume } else { volume }
    };
    deals.iter().map(signed).sum()
}

/// Which stops were left out, stop loss and take profit by ticket. Nothing, if at
/// least one of those known before is still shown.
fn left_out(
    before: &Stops,
    now: impl Fn(u64) -> Option<(Stop, Stop)>,
) -> HashMap<u64, (bool, bool)> {
    let was_set = |stop: Stop| matches!(stop, Stop::At(_) | Stop::Missing);
    let mut lost = HashMap::new();
    for (ticket, (loss, profit)) in before {
        let Some((loss_now, profit_now)) = now(*ticket) else {
            continue;
        };
        let (loss, profit) = (was_set(*loss), was_set(*profit));
        if loss && loss_now != Stop::None || profit && profit_now != Stop::None {
            return HashMap::new();
        }
        if loss || profit {
            lost.insert(*ticket, (loss, profit));
        }
    }
    lost
}

fn pending(orders: &[OrderRecord]) -> BTreeMap<u64, OrderRecord> {
    let pending = orders.iter().filter(|order| !order.is_market());
    pending.map(|order| (order.ticket, order.clone())).collect()
}

/// The parts of a position that only a trade changes.
#[derive(PartialEq)]
struct PositionKey {
    symbol: String,
    side: Side,
    volume: Option<u64>,
    open_price: f64,
    stop_loss: Stop,
    take_profit: Stop,
}

fn seen(record: &PositionRecord) -> PositionKey {
    kept(&Position::from(record.clone()))
}

fn kept(position: &Position) -> PositionKey {
    PositionKey {
        symbol: position.symbol.clone(),
        side: position.side,
        volume: crate::wire::lots_to_units(position.lots),
        open_price: position.open_price,
        stop_loss: position.stop_loss,
        take_profit: position.take_profit,
    }
}

/// `now` can hold stops that the list left out.
fn same_positions(list: &BTreeMap<u64, PositionKey>, now: &BTreeMap<u64, PositionKey>) -> bool {
    let same_stop =
        |list: Stop, now: Stop| list == now || now == Stop::Missing && list == Stop::None;
    list.len() == now.len()
        && list.iter().zip(now).all(|((a_ticket, a), (b_ticket, b))| {
            a_ticket == b_ticket
                && (&a.symbol, a.side, a.volume) == (&b.symbol, b.side, b.volume)
                && a.open_price == b.open_price
                && same_stop(a.stop_loss, b.stop_loss)
                && same_stop(a.take_profit, b.take_profit)
        })
}

type OrderKey<'a> = (u64, &'a str, u32, u64, [u64; 4]);

fn order_keys(orders: &BTreeMap<u64, OrderRecord>) -> Vec<OrderKey<'_>> {
    orders
        .values()
        .map(|o| {
            let prices = [o.price, o.limit_price, o.stop_loss, o.take_profit];
            (
                o.ticket,
                o.symbol.as_str(),
                o.kind,
                o.volume_open,
                prices.map(f64::to_bits),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::AMOUNTS_SIZE;

    fn position(ticket: u64, volume: u64) -> PositionRecord {
        PositionRecord {
            ticket,
            symbol: "EURUSD".into(),
            open_price: 1.1,
            volume,
            time: 100,
            ..Default::default()
        }
    }

    fn deal(ticket: u64, position: u64, entry: u32, volume: u64) -> DealRecord {
        DealRecord {
            ticket,
            position,
            entry,
            volume,
            symbol: "EURUSD".into(),
            price: 1.1,
            ..Default::default()
        }
    }

    fn order(ticket: u64, price: f64) -> OrderRecord {
        OrderRecord {
            ticket,
            kind: 2,
            price,
            symbol: "EURUSD".into(),
            volume_start: 5,
            volume_open: 5,
            ..Default::default()
        }
    }

    fn dealt(number: u32, deal: DealRecord, position: PositionRecord) -> Change {
        let operation = u32::from(deal.ticket == 0);
        let body = ChangeBody::Deal {
            deal: Box::new(deal),
            position: Box::new(position),
            amounts: [0; AMOUNTS_SIZE],
        };
        Change {
            number,
            operation,
            body,
        }
    }

    fn started(positions: Vec<PositionRecord>, orders: Vec<OrderRecord>) -> Ledger {
        let mut ledger = Ledger::default();
        ledger.start(OpenList { positions, orders }, &KnownStops::default());
        ledger
    }

    #[test]
    fn changes_before_the_list_are_applied_afterwards() {
        let mut ledger = Ledger::default();
        ledger.apply(dealt(5, deal(9, 1, 1, 3), position(1, 0)));
        assert!(ledger.uncertainty().is_some());
        ledger.start(
            OpenList {
                positions: vec![position(1, 3), position(2, 4)],
                orders: vec![],
            },
            &KnownStops::default(),
        );
        assert_eq!(ledger.uncertainty(), None);
        assert_eq!(ledger.holdings().positions.len(), 1);
    }

    #[test]
    fn numbers_have_to_rise_within_a_kind() {
        let mut ledger = started(vec![], vec![]);
        let new = |number| Change {
            number,
            operation: 0,
            body: ChangeBody::Order(Box::new(order(1, 1.0))),
        };
        ledger.apply(new(7));
        ledger.apply(dealt(3, deal(9, 1, 0, 3), position(1, 3)));
        ledger.apply(new(20));
        assert_eq!(ledger.uncertainty(), None);
        ledger.apply(new(20));
        assert!(ledger.is_distrusted());
    }

    #[test]
    fn comment_stays_when_another_program_closes_a_part() {
        let with_comment = PositionRecord {
            comment: "note".into(),
            ..position(1, 3)
        };
        let mut ledger = started(vec![with_comment], vec![]);
        ledger.apply(dealt(1, deal(9, 1, 1, 1), position(1, 2)));
        assert_eq!(ledger.position(1).unwrap().comment, "note");
    }

    #[test]
    fn a_deposit_changes_no_position() {
        let mut ledger = started(vec![position(1, 3)], vec![]);
        let deposit = DealRecord {
            kind: 2,
            ticket: 9,
            ..Default::default()
        };
        ledger.apply(dealt(1, deposit, position(1, 0)));
        assert_eq!(ledger.holdings().positions.len(), 1);
    }

    #[test]
    fn missing_stops_are_not_none() {
        let before = KnownStops {
            positions: HashMap::from([
                (1, (Stop::At(1.0), Stop::None)),
                (2, (Stop::None, Stop::At(1.2))),
            ]),
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let list = OpenList {
            positions: vec![position(1, 3), position(2, 3)],
            orders: vec![],
        };
        ledger.start(list.clone(), &before);
        assert_eq!(ledger.position(1).unwrap().stop_loss, Stop::Missing);
        assert_eq!(ledger.position(1).unwrap().take_profit, Stop::None);
        assert_eq!(ledger.position(2).unwrap().take_profit, Stop::Missing);
        // They stay missing at the login after that, too.
        let mut third = Ledger::default();
        third.start(list.clone(), &ledger.stops());
        assert_eq!(third.position(1).unwrap().stop_loss, Stop::Missing);
        // If one is shown, the others were really taken away.
        let mut some = list;
        some.positions[0].stop_loss = 1.0;
        let mut ledger = Ledger::default();
        ledger.start(some, &before);
        assert_eq!(ledger.position(2).unwrap().take_profit, Stop::None);
    }

    #[test]
    fn a_confirmed_request_waits_for_its_change() {
        let mut ledger = started(vec![], vec![]);
        let request = TradeRequest {
            number: 5,
            action: action::MARKET,
            ..Default::default()
        };
        let result = TradeResult {
            deal: 9,
            order: 8,
            ..Default::default()
        };
        ledger.expect(&request, &result, 0);
        assert!(ledger.uncertainty().is_some());
        ledger.apply(dealt(1, deal(7, 2, 0, 3), position(2, 3)));
        assert!(ledger.uncertainty().is_some());
        ledger.apply(dealt(2, deal(9, 1, 0, 3), position(1, 3)));
        assert_eq!(ledger.uncertainty(), None);
        // The same if the change came first.
        ledger.expect(&request, &result, 0);
        assert_eq!(ledger.uncertainty(), None);
    }

    #[test]
    fn stops_and_pending_orders_wait_for_their_values() {
        let mut ledger = started(vec![position(1, 3)], vec![order(4, 1.05)]);
        let stops = TradeRequest {
            number: 1,
            action: action::STOPS,
            position: 1,
            digits: 5,
            stop_loss: 1.07,
            ..Default::default()
        };
        ledger.expect(&stops, &TradeResult::default(), 0);
        assert!(ledger.uncertainty().is_some());
        let with_stop = PositionRecord {
            stop_loss: 1.07,
            ..position(1, 3)
        };
        ledger.apply(dealt(1, DealRecord::default(), with_stop));
        assert_eq!(ledger.uncertainty(), None);

        let cancel = TradeRequest {
            number: 2,
            action: action::CANCEL,
            order: 4,
            ..Default::default()
        };
        ledger.expect(&cancel, &TradeResult::default(), 0);
        assert!(ledger.uncertainty().is_some());
        ledger.apply(Change {
            number: 1,
            operation: 2,
            body: ChangeBody::Order(Box::new(order(4, 1.05))),
        });
        assert_eq!(ledger.uncertainty(), None);
    }

    #[test]
    fn comparing_with_the_server() {
        let first = OpenList {
            positions: vec![position(1, 3)],
            orders: vec![order(4, 1.05)],
        };
        let mut ledger = started(first.positions.clone(), first.orders.clone());
        let opened = History {
            deals: vec![deal(1, 1, 0, 3)],
            orders: vec![],
        };
        assert_eq!(ledger.compare(true, &opened, &first), Ok(()));

        // A part is closed: the list still shows the login.
        ledger.apply(dealt(1, deal(2, 1, 1, 1), position(1, 2)));
        assert!(ledger.compare(true, &opened, &first).is_err());
        let mut history = opened.clone();
        history.deals.push(deal(2, 1, 1, 1));
        assert_eq!(ledger.compare(true, &history, &first), Ok(()));
        // The list may also be current.
        let current = OpenList {
            positions: vec![position(1, 2)],
            ..first.clone()
        };
        assert_eq!(ledger.compare(true, &history, &current), Ok(()));
        // Anything else is a contradiction.
        let odd = OpenList {
            positions: vec![position(1, 1)],
            ..first.clone()
        };
        assert!(ledger.compare(true, &history, &odd).is_err());

        // The side of the opening deal has to fit, too.
        let mut wrong = history.clone();
        wrong.deals[0].kind = 1;
        assert!(ledger.compare(true, &wrong, &first).is_err());

        // A position nobody told us about.
        let mut more = history.clone();
        more.deals.push(deal(3, 7, 0, 1));
        assert!(ledger.compare(true, &more, &first).is_err());
        assert_eq!(ledger.compare(false, &more, &first), Ok(()));
        // Closed, but opened before the time that was asked for.
        let mut older = history.clone();
        older.deals.push(deal(3, 7, 1, 1));
        assert_eq!(ledger.compare(true, &older, &first), Ok(()));

        history.orders.push(order(4, 1.05));
        assert!(ledger.compare(true, &history, &first).is_err());
    }
}
