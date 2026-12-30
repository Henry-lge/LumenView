//! The [`Core`] interface for everything built on top.

use async_trait::async_trait;
use lumenview_api::*;
use tokio::sync::broadcast;

use crate::app::{App, Phase, Session, Shared};
use crate::mt5::{self, StopExt};
use crate::trading::{Act, run};

type Result<T> = lumenview_api::Result<T>;

pub(crate) fn error(code: ErrorCode, message: impl Into<String>) -> ApiError {
    ApiError::new(code, message)
}

pub(crate) fn invalid(message: impl Into<String>) -> ApiError {
    error(ErrorCode::InvalidArgument, message)
}

pub(crate) fn from_mt5(e: mt5::Error) -> ApiError {
    use mt5::Error as M;
    let code = match e {
        M::NoAnswer => ErrorCode::Timeout,
        M::ConnectionFailed(_) | M::Closed | M::LoginRefused | M::LoginDropped | M::CertificateRefused(_) => {
            ErrorCode::NotConnected
        }
        M::UnknownSymbol(_) => ErrorCode::UnknownSymbol,
        M::Busy => ErrorCode::NotSent,
        M::NoPrice(_) => ErrorCode::NoQuote,
        M::NotCertain(_) | M::Stopped(_) => ErrorCode::Unconfirmed,
        M::NotTradable(_) => ErrorCode::TradingDisabled,
        M::InvalidInput(_) => ErrorCode::InvalidArgument,
        M::UnexpectedAnswer(_) => ErrorCode::Protocol,
        M::ServerNotListed | M::DirectoryUnavailable(_) => ErrorCode::Internal,
    };
    error(code, e.to_string())
}

pub(crate) fn timeframe(tf: mt5::Timeframe) -> Timeframe {
    use mt5::Timeframe as M;
    match tf {
        M::M1 => Timeframe::M1,
        M::M5 => Timeframe::M5,
        M::M15 => Timeframe::M15,
        M::M30 => Timeframe::M30,
        M::H1 => Timeframe::H1,
        M::H4 => Timeframe::H4,
        M::D1 => Timeframe::D1,
        M::W1 => Timeframe::W1,
        M::MN1 => Timeframe::MN1,
    }
}

pub(crate) fn to_mt5(tf: Timeframe) -> mt5::Timeframe {
    mt5::Timeframe::ALL.into_iter().find(|t| timeframe(*t) == tf).expect("both have the same ones")
}

fn side(s: mt5::Side) -> Side {
    if s == mt5::Side::Buy { Side::Buy } else { Side::Sell }
}

fn text(s: impl Into<String>) -> Option<String> {
    Some(s.into()).filter(|s| !s.is_empty())
}

impl Shared {
    pub(crate) fn account_ref(&self, a: &str) -> Result<&Session> {
        let missing = || error(ErrorCode::NotConnected, "not logged in to this account");
        self.session.as_ref().filter(|s| s.account_id == a).ok_or_else(missing)
    }

    pub(crate) fn account_mut(&mut self, a: &str) -> Result<&mut Session> {
        self.account_ref(a)?;
        Ok(self.session.as_mut().expect("just seen"))
    }

    pub(crate) fn connection(&self) -> ConnectionState {
        match self.state.phase {
            Phase::LoggedOut => ConnectionState::Disconnected,
            Phase::Connecting => ConnectionState::Connecting,
            Phase::Online => ConnectionState::Connected,
            Phase::Reconnecting => ConnectionState::Reconnecting,
            Phase::Failed if self.state.error == Some("auth") => ConnectionState::AuthFailed,
            Phase::Failed => ConnectionState::Disconnected,
        }
    }

    pub(crate) fn account_info(&self, s: &Session) -> AccountInfo {
        let account = s.client.cached_account();
        // Known only while the positions are certain and every result is known.
        let certain = s.portfolio.as_ref().filter(|p| s.is_certain(p));
        let equity = certain.and_then(|p| {
            let results = p.positions.iter().map(|h| {
                let quote = s.quote(&h.position.symbol).filter(|q| q.bid > 0.0 && q.ask > 0.0)?;
                let (now, way) = if h.position.side == Side::Buy { (quote.bid, 1.0) } else { (quote.ask, -1.0) };
                Some((now - h.position.open_price) * way * h.unit_value? + h.position.swap?)
            });
            Some(p.balance + p.credit + results.sum::<Option<f64>>()?)
        });
        let flat = certain.is_some_and(|p| p.positions.is_empty() && p.orders.is_empty());
        AccountInfo {
            account_id: s.account_id.clone(),
            server: s.client.server(),
            is_demo: account.as_ref().and_then(|a| match a.kind {
                mt5::AccountKind::Demo => Some(true),
                mt5::AccountKind::Real => Some(false),
                _ => None,
            }),
            simulation: self.state.simulation,
            margin_mode: account.as_ref().and_then(|a| match a.margin_mode {
                mt5::MarginMode::Netting => Some(MarginMode::Netting),
                mt5::MarginMode::Exchange => Some(MarginMode::Exchange),
                mt5::MarginMode::Hedging => Some(MarginMode::Hedging),
                mt5::MarginMode::Unknown => None,
            }),
            currency: account.as_ref().map_or_else(String::new, |a| a.currency.clone()),
            leverage: account.as_ref().map_or(0, |a| a.leverage),
            balance: account.as_ref().and_then(|a| a.balance),
            credit: account.as_ref().and_then(|a| a.credit),
            equity,
            // The server does not tell it.
            margin: flat.then_some(0.0),
            free_margin: equity.filter(|_| flat),
            server_utc_offset_minutes: self.state.clock_offset.map(|o| (o / 60) as i32),
        }
    }
}

impl App {
    /// Notes an order and what became of it.
    async fn written(&self, what: String, work: impl Future<Output = Result<OrderResult>>) -> Result<OrderResult> {
        let Some(sink) = &self.0.diagnosis else { return work.await };
        sink(&what);
        let done = work.await;
        crate::diagnosis::result(sink, "  Ergebnis", &done);
        done
    }

    /// The client of a working connection. Requests would wait long for a
    /// broken one.
    pub(crate) fn online(&self, a: &str) -> Result<mt5::Client> {
        let shared = self.shared();
        let client = shared.account_ref(a)?.client.clone();
        if shared.state.phase != Phase::Online {
            return Err(error(ErrorCode::NotConnected, "no connection to the broker right now"));
        }
        Ok(client)
    }
}

fn symbol_info(session: &mut Session, s: &mt5::Symbol) -> SymbolInfo {
    let spec = session.client.cached_spec(&s.name);
    let unit_value = spec.as_ref().and_then(|spec| session.unit_value(spec));
    let told = |value: fn(&mt5::Terms) -> Option<f64>| spec.as_ref().and_then(value);
    SymbolInfo {
        name: s.name.to_string(),
        description: text(&*s.description),
        path: text(&*s.path),
        digits: s.digits,
        contract_size: told(|t| t.contract_size),
        tick_size: told(|t| t.tick_size),
        tick_value: told(|t| t.tick_size).zip(unit_value).map(|(tick, value)| tick * value),
        volume_min: told(|t| t.lots_min),
        volume_max: told(|t| t.lots_max),
        volume_step: told(|t| t.lots_step),
        tradable: spec.as_ref().and_then(|t| t.trading).map(|m| m == mt5::TradingMode::Full),
    }
}

/// The server's profit is as old as its list, so it is left out.
pub(crate) fn position(p: mt5::Position) -> Position {
    Position {
        ticket: p.ticket.to_string(),
        symbol: p.symbol,
        side: side(p.side),
        volume: p.lots,
        open_price: p.open_price,
        open_time: p.time * 1000,
        sl: p.stop_loss.price(),
        tp: p.take_profit.price(),
        profit: None,
        swap: p.swap,
        magic: Some(p.magic.to_string()),
        comment: text(p.comment),
    }
}

pub(crate) fn pending(o: mt5::PendingOrder) -> PendingOrder {
    use mt5::PendingKind as K;
    let kind = match o.kind {
        K::BuyLimit | K::SellLimit => OrderKind::Limit,
        K::BuyStop | K::SellStop => OrderKind::Stop,
        K::BuyStopLimit | K::SellStopLimit => OrderKind::StopLimit,
    };
    PendingOrder {
        ticket: o.ticket.to_string(),
        symbol: o.symbol,
        side: side(o.kind.side()),
        kind,
        volume: o.lots_open,
        price: o.price,
        stop_limit_price: o.limit_price,
        sl: o.stop_loss.price(),
        tp: o.take_profit.price(),
        magic: Some(o.magic.to_string()),
        comment: text(o.comment),
    }
}

/// `None`: a deposit, a correction or the like. Every amount of a deal counts in
/// statistics, so one that is not a number is an error.
fn deal(d: mt5::Deal) -> Result<Option<Deal>> {
    let mt5::DealKind::Trade(way) = d.kind else { return Ok(None) };
    let sure = |what: &str, value: Option<f64>| {
        value.ok_or_else(|| {
            let (ticket, symbol) = (d.ticket, &d.symbol);
            let why = format!(
                "the server tells no valid {what} for deal {ticket} in {symbol}, so the history is not certain"
            );
            error(ErrorCode::Protocol, why)
        })
    };
    let (price, profit) = (sure("price", d.price)?, sure("profit", d.profit)?);
    let (commission, swap) = (sure("commission", d.commission)?, sure("swap", d.swap)?);
    Ok(Some(Deal {
        ticket: d.ticket.to_string(),
        order: d.order.to_string(),
        position: d.position.to_string(),
        symbol: d.symbol,
        side: side(way),
        entry: match d.entry {
            mt5::DealEntry::Opens => DealEntry::In,
            mt5::DealEntry::Closes | mt5::DealEntry::ClosesBy => DealEntry::Out,
            mt5::DealEntry::TurnsAround | mt5::DealEntry::Unknown => DealEntry::Other,
        },
        volume: d.lots,
        price,
        profit,
        commission,
        swap,
        time: d.time * 1000,
        magic: Some(d.magic.to_string()),
        comment: text(d.comment),
    }))
}

#[async_trait]
impl Core for App {
    async fn accounts(&self) -> Result<Vec<AccountInfo>> {
        let shared = self.shared();
        Ok(shared.session.iter().map(|s| shared.account_info(s)).collect())
    }

    async fn connection(&self, a: &str) -> Result<ConnectionState> {
        let shared = self.shared();
        Ok(shared.account_ref(a).map_or(ConnectionState::Disconnected, |_| shared.connection()))
    }

    async fn account(&self, a: &str) -> Result<AccountInfo> {
        self.online(a)?.account().await.map_err(from_mt5)?;
        let shared = self.shared();
        Ok(shared.account_info(shared.account_ref(a)?))
    }

    async fn symbols(&self, a: &str) -> Result<Vec<SymbolInfo>> {
        let mut shared = self.shared();
        let session = shared.account_mut(a)?;
        let symbols = session.client.symbols();
        let mut out: Vec<_> = symbols.iter().map(|s| symbol_info(session, s)).collect();
        self.resubscribe(&shared);
        out.sort_by(|x, y| x.name.cmp(&y.name));
        Ok(out)
    }

    async fn quote(&self, a: &str, symbol: &str) -> Result<Quote> {
        let shared = self.shared();
        let s = shared.account_ref(a)?;
        crate::app::known(&s.client, symbol)?;
        let quote = s.quote(symbol).and_then(|q| shared.state.api_quote(q));
        quote.ok_or_else(|| error(ErrorCode::NoQuote, format!("no price for {symbol:?} yet")))
    }

    async fn candles(&self, a: &str, symbol: &str, tf: Timeframe, to: Option<i64>, count: u32) -> Result<Vec<Candle>> {
        if count == 0 || count > MAX_CANDLES {
            return Err(error(ErrorCode::InvalidArgument, format!("count must be 1 to {MAX_CANDLES}")));
        }
        let client = self.online(a)?;
        crate::app::known(&client, symbol)?;
        // The first second that no longer counts.
        let before = to.map_or(0, |ms| ms.div_euclid(1000) + i64::from(ms.rem_euclid(1000) != 0));
        if to.is_some() && before <= 0 {
            return Ok(vec![]);
        }
        let tf = to_mt5(tf);
        let bars = self.bars(&client, symbol, tf, before, count.into()).await.map_err(from_mt5)?;
        Ok(self.shared().state.api_candles(tf, &bars))
    }

    async fn ticks(&self, a: &str, symbol: &str, from: i64, to: i64, most: usize) -> Result<Recording> {
        let source = {
            let shared = self.shared();
            let s = shared.account_ref(a)?;
            crate::app::known(&s.client, symbol)?;
            s.source.clone()
        };
        let (archive, symbol) = (self.0.archive.clone(), symbol.to_owned());
        let read = tokio::task::spawn_blocking(move || archive.ticks(&source, &symbol, from, to, most)).await;
        let lost = || error(ErrorCode::Internal, "the recorded ticks cannot be read");
        read.map_err(|_| lost())?.map_err(|_| lost())
    }

    async fn positions(&self, a: &str) -> Result<Vec<Position>> {
        let mt5::Holdings { mut positions, .. } = self.online(a)?.positions().await.map_err(from_mt5)?;
        let mut shared = self.shared();
        let s = shared.account_mut(a)?;
        s.settle_stops(&mut positions, []);
        let mut out = Vec::new();
        for p in positions {
            let way = if p.side == mt5::Side::Buy { 1.0 } else { -1.0 };
            let moved = p.current_price.map(|now| (now - p.open_price) * way * p.lots);
            let unit_value = s.client.cached_spec(&p.symbol).and_then(|spec| s.unit_value(&spec));
            out.push(Position { profit: unit_value.zip(moved).map(|(v, moved)| v * moved), ..position(p) });
        }
        Ok(out)
    }

    async fn pending_orders(&self, a: &str) -> Result<Vec<PendingOrder>> {
        let mt5::Holdings { mut orders, .. } = self.online(a)?.positions().await.map_err(from_mt5)?;
        self.shared().account_ref(a)?.settle_stops([], &mut orders);
        Ok(orders.into_iter().map(pending).collect())
    }

    async fn deals(&self, a: &str, from: i64, to: i64) -> Result<Vec<Deal>> {
        if from >= to {
            return Ok(vec![]);
        }
        let deals = self.online(a)?.deals(from.div_euclid(1000), to.div_euclid(1000)).await.map_err(from_mt5)?;
        let asked = deals.into_iter().filter(|d| (from..to).contains(&(d.time * 1000)));
        let mut out = asked.filter_map(|d| deal(d).transpose()).collect::<Result<Vec<_>>>()?;
        out.sort_by_key(|d| d.time);
        Ok(out)
    }

    fn events(&self, a: &str) -> Result<broadcast::Receiver<Event>> {
        Ok(self.shared().account_ref(a)?.events.subscribe())
    }

    async fn watch(&self, a: &str, symbols: &[String]) -> Result<Watch> {
        self.watch_symbols(a, symbols)
    }

    async fn watch_candles(&self, a: &str, symbol: &str, tf: Timeframe) -> Result<Watch> {
        self.watch_chart(a, symbol, to_mt5(tf))
    }

    async fn watch_depth(&self, a: &str, symbols: &[String]) -> Result<Watch> {
        self.watch_books(a, symbols)
    }

    async fn depth(&self, a: &str, symbol: &str) -> Result<Depth> {
        self.read_depth(a, symbol)
    }

    async fn depth_history(&self, a: &str, symbol: &str, from: i64) -> Result<DepthHistory> {
        self.read_depth_history(a, symbol, from)
    }

    async fn place_order(&self, a: &str, by: &Actor, order: OrderRequest) -> Result<OrderResult> {
        let what = format!(
            "New order {:?} {:?} {} {} lots, price {:?}, SL {:?}, TP {:?}",
            order.kind, order.side, order.symbol, order.volume, order.price, order.sl, order.tp
        );
        self.written(what, run(self.clone().place(a.into(), by.clone(), order))).await
    }

    async fn modify(&self, a: &str, _: &Actor, ticket: &str, change: Modify) -> Result<OrderResult> {
        let what = format!("Change {ticket}, price {:?}, SL {:?}, TP {:?}", change.price, change.sl, change.tp);
        self.written(what, run(self.clone().act(a.into(), ticket.into(), Act::Modify(change)))).await
    }

    async fn cancel(&self, a: &str, _: &Actor, ticket: &str) -> Result<OrderResult> {
        let what = format!("Cancel {ticket}");
        self.written(what, run(self.clone().act(a.into(), ticket.into(), Act::Cancel))).await
    }

    async fn close(&self, a: &str, _: &Actor, ticket: &str, volume: Option<f64>) -> Result<OrderResult> {
        let what = format!("Close {ticket}, lots {volume:?}");
        self.written(what, run(self.clone().act(a.into(), ticket.into(), Act::Close(volume)))).await
    }
}
