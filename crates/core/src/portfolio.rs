//! What the interface shows of the account: positions, orders and the values
//! it needs to compute profits.

use std::time::Duration;

use lumenview_api::{self as api, ApiError, ErrorCode};
use serde::Serialize;
use tokio::time::{MissedTickBehavior, interval, sleep};

use crate::api::{error, from_mt5, pending, position};
use crate::app::{App, Phase, Session, now_ms};
use crate::journal::Entry;
use crate::mt5::{self, Calculation, Client, DealEntry, Holdings, Stop, Terms};
use crate::trading::{Blocked, blocked};

/// How long an executed order may take to show up as a position.
const SHOWS_UP: i64 = 10_000;
/// How often the account is compared with the server without a reason.
const EVERY: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Portfolio {
    /// Orders are for this account only.
    pub account_id: String,
    pub currency: String,
    pub balance: f64,
    pub credit: f64,
    pub kind: AccountKind,
    /// `None`: orders can be sent.
    pub blocked: Option<Blocked>,
    pub positions: Vec<Held>,
    pub orders: Vec<Waiting>,
    /// Orders whose fate is not known.
    pub unclear: Vec<Unclear>,
    /// Orders that the server reported as executed, without a position in its
    /// list so far. They are not certain, so nobody but the user sees them.
    pub checking: Vec<Checking>,
    /// Why `positions` and `orders` may be wrong or old. `None`: they are
    /// certain.
    pub problem: Option<ErrorCode>,
}

/// Whose money it is, only from what the server says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountKind {
    Demo,
    Real,
    /// Contests, and what nobody knows. To be treated as real.
    Unknown,
}

fn kind(account: &mt5::Account) -> AccountKind {
    match account.kind {
        mt5::AccountKind::Demo => AccountKind::Demo,
        mt5::AccountKind::Real => AccountKind::Real,
        mt5::AccountKind::Contest | mt5::AccountKind::Preliminary | mt5::AccountKind::Unknown => AccountKind::Unknown,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checking {
    pub ticket: String,
    #[serde(flatten)]
    pub request: api::OrderRequest,
    /// What was executed of it.
    pub filled: f64,
    pub filled_price: Option<f64>,
    /// Unix milliseconds.
    pub at: i64,
    /// It should have shown up by now.
    pub missing: bool,
}

impl Checking {
    /// As the journal remembers it from an earlier session. The first look at
    /// the account tells whether it is missing.
    pub(crate) fn awaited(e: Entry) -> Option<Self> {
        let r = e.result?;
        Some(Self {
            ticket: r.ticket?,
            filled: r.volume.unwrap_or(e.lots),
            filled_price: r.price,
            at: e.at,
            missing: false,
            request: e.request,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    #[serde(flatten)]
    pub position: api::Position,
    /// What the position earns if the price rises by 1 (or falls, for a short
    /// one), in the account's currency. `None` also if the server tells no valid
    /// swap, as then nobody knows what the position earns.
    pub unit_value: Option<f64>,
    pub unknown: Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    #[serde(flatten)]
    pub order: api::PendingOrder,
    pub unknown: Unknown,
}

/// Whether the server leaves open if there is a stop loss or take profit, or
/// contradicts what it confirmed. `sl` and `tp` are `None` then.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Unknown {
    pub sl: bool,
    pub tp: bool,
}

fn unknown(sl: Stop, tp: Stop) -> Unknown {
    Unknown { sl: sl == Stop::Unknown, tp: tp == Stop::Unknown }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unclear {
    #[serde(flatten)]
    pub request: api::OrderRequest,
    /// Unix milliseconds.
    pub at: i64,
}

/// The account as it is at this moment, all of it from one look.
#[derive(Debug, Clone, PartialEq)]
pub struct Standing {
    pub portfolio: Portfolio,
    /// With credit. `None`: not every position can be valued.
    pub equity: Option<f64>,
    /// Every price in `equity` came over the present connection.
    pub fresh: bool,
}

/// What an order form needs to know about a symbol.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contract {
    pub tick_size: Option<f64>,
    pub volume_min: Option<f64>,
    pub volume_max: Option<f64>,
    pub volume_step: Option<f64>,
    /// What one lot earns if the price moves by 1, in the account's currency.
    pub unit_value: Option<f64>,
    /// How many units one lot is.
    pub contract_size: Option<f64>,
    /// Of the account. The broker may ask for more margin with some symbols.
    pub leverage: Option<u32>,
    /// How far prices of orders and stops must be from the market at least. 0
    /// also if the broker does not tell; it checks every order anyway.
    pub stops_distance: f64,
    pub can_buy: bool,
    pub can_sell: bool,
}

impl Session {
    /// Whether this is what the server says right now.
    pub(crate) fn is_certain(&self, p: &Portfolio) -> bool {
        let Ok(Holdings { positions, orders }) = self.client.positions_now() else { return false };
        let held = |now: &mt5::Position| {
            p.positions.iter().any(|h| h.position.ticket == now.ticket.to_string() && h.position.volume == now.lots)
        };
        let same = positions.len() == p.positions.len() && positions.iter().all(held);
        p.problem.is_none() && p.checking.is_empty() && same && orders.len() == p.orders.len()
    }

    /// Shows a new position before the server lists it.
    pub(crate) fn expect(&mut self, new: Checking) {
        self.expected.push(new);
        self.show_expected();
    }

    /// Whether the server reported an order as executed and still does not list
    /// its position. Before the first look at the account only the time counts.
    pub(crate) fn misses_a_position(&self) -> bool {
        match &self.portfolio {
            None => self.expected.iter().any(|c| now_ms() - c.at > SHOWS_UP),
            Some(p) => p.checking.iter().any(|c| c.missing),
        }
    }

    pub(crate) fn show_expected(&mut self) {
        let Some(p) = &mut self.portfolio else { return };
        let listed = |c: &&Checking| !p.positions.iter().any(|h| h.position.ticket == c.ticket);
        p.checking = self.expected.iter().filter(listed).cloned().collect();
    }

    /// How much one unit of `from` is worth in `to`. Subscribes to the needed
    /// symbols, so asking again a moment later can help.
    fn rate(&mut self, from: &str, to: &str) -> Option<f64> {
        if from.is_empty() || to.is_empty() {
            return None;
        }
        if from == to {
            return Some(1.0);
        }
        self.direct_rate(from, to).or_else(|| {
            // Both at once, so that both are subscribed to by the first question.
            let (first, second) = (self.direct_rate(from, "USD"), self.direct_rate("USD", to));
            Some(first? * second?)
        })
    }

    fn direct_rate(&mut self, from: &str, to: &str) -> Option<f64> {
        if from == to {
            return Some(1.0);
        }
        for (pair, turned) in [(format!("{from}{to}"), false), (format!("{to}{from}"), true)] {
            // Some brokers add letters to all names.
            let symbols = self.client.symbols();
            let fits = |s: &&mt5::Symbol| s.name.starts_with(&pair) && s.name.len() <= pair.len() + 4;
            let Some(symbol) = symbols.iter().filter(fits).min_by_key(|s| s.name.len()) else { continue };
            self.converters.insert(symbol.name.clone());
            let quote = self.quote(&symbol.name)?;
            if quote.bid <= 0.0 || quote.ask <= 0.0 {
                return None;
            }
            let mid = f64::midpoint(quote.bid, quote.ask);
            return Some(if turned { 1.0 / mid } else { mid });
        }
        None
    }

    /// See [`Contract::unit_value`].
    pub(crate) fn unit_value(&mut self, spec: &Terms) -> Option<f64> {
        let own = match spec.calculation {
            Calculation::Difference => spec.contract_size?,
            Calculation::Futures => spec.tick_value? / spec.tick_size?,
            Calculation::Unknown => return None,
        };
        let currency = self.client.cached_account()?.currency;
        Some(own * self.rate(&spec.profit_currency, &currency)?)
    }

    /// Fills in what positions earn if only a price was missing for it. Asks
    /// the server nothing. Tells whether anything is new.
    pub(crate) fn fill_values(&mut self) -> bool {
        let Some(mut p) = self.portfolio.take() else { return false };
        let mut new = false;
        for h in p.positions.iter_mut().filter(|h| h.unit_value.is_none() && h.position.swap.is_some()) {
            let value = self.client.cached_spec(&h.position.symbol).and_then(|spec| self.unit_value(&spec));
            h.unit_value = value.map(|v| v * h.position.volume);
            new |= value.is_some();
        }
        self.portfolio = Some(p);
        new
    }
}

/// Asks for another look at the account after a while.
fn look_again(s: &Session, after: Duration) {
    let refresh = s.refresh.clone();
    tokio::spawn(async move {
        sleep(after).await;
        refresh.notify_one();
    });
}

impl App {
    /// Follows the account until the session ends.
    pub(crate) async fn follow_account(self, id: u64, client: Client) {
        let mut tick = interval(EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let refresh = {
                let shared = self.shared();
                let Some(s) = shared.session.as_ref().filter(|s| s.id == id) else { return };
                s.refresh.clone()
            };
            let asked = tokio::select! {
                _ = tick.tick() => false,
                () = refresh.notified() => {
                    // Several changes often come together.
                    sleep(Duration::from_millis(50)).await;
                    true
                }
            };
            // The client only clears up doubts when somebody asks, so this asks
            // also without a window as long as there is one.
            let certain = client.positions_now().is_ok();
            if !asked && certain && !self.shared().is_watched() {
                continue;
            }
            // What is confirmed while the list loads is missing in it.
            let confirmed: Vec<u64> = match &self.shared().session {
                Some(s) if s.id == id => s.stops.keys().copied().collect(),
                _ => return,
            };
            let loaded = async {
                let account = client.account().await?;
                let Holdings { positions, orders } = client.positions().await?;
                let mut specs = Vec::new();
                for p in &positions {
                    specs.push(client.spec(&p.symbol).await.ok().flatten());
                }
                Ok::<_, mt5::Error>((account, positions, orders, specs))
            };
            let (account, mut positions, mut orders, specs) = match loaded.await {
                Ok(loaded) => loaded,
                Err(e) => {
                    self.cannot_read(id, &client, from_mt5(e).code);
                    continue;
                }
            };
            let (Some(balance), Some(credit)) = (account.balance, account.credit) else {
                self.cannot_read(id, &client, ErrorCode::Protocol);
                continue;
            };
            let closed = self.closed_already(id, &client, &positions).await;
            let mut shared = self.shared();
            let Some(s) = shared.session.as_mut().filter(|s| s.id == id) else { return };
            for c in s.expected.extract_if(.., |c| closed.contains(&c.ticket)) {
                self.0.journal.not_awaited(&s.account_id, &c.request.client_order_id);
            }
            s.expected.iter_mut().for_each(|c| c.missing |= now_ms() - c.at > SHOWS_UP);
            let listed: Vec<u64> = positions.iter().map(|p| p.ticket).chain(orders.iter().map(|o| o.ticket)).collect();
            s.stops.retain(|t, _| listed.contains(t) || !confirmed.contains(t));
            // Once the server lists what it confirmed, its list can be trusted:
            // what is missing later was removed.
            let stops = positions.iter().map(|p| (p.ticket, (p.stop_loss, p.take_profit)));
            for (ticket, listed) in stops.chain(orders.iter().map(|o| (o.ticket, (o.stop_loss, o.take_profit)))) {
                if s.stops.get(&ticket) == Some(&listed) && listed.0 != Stop::Unknown && listed.1 != Stop::Unknown {
                    s.stops.remove(&ticket);
                }
            }
            s.settle_stops(&mut positions, &mut orders);
            s.held = positions.iter().map(|p| p.symbol.as_str().into()).collect();
            let held = positions.into_iter().zip(specs).map(|(p, spec)| Held {
                unit_value: spec.and_then(|spec| Some(s.unit_value(&spec)? * p.lots)).filter(|_| p.swap.is_some()),
                unknown: unknown(p.stop_loss, p.take_profit),
                position: position(p),
            });
            let portfolio = Portfolio {
                positions: held.collect(),
                account_id: s.account_id.clone(),
                kind: kind(&account),
                blocked: blocked(Some(&account)),
                currency: account.currency,
                balance,
                credit,
                orders: orders
                    .into_iter()
                    .map(|o| Waiting { unknown: unknown(o.stop_loss, o.take_profit), order: pending(o) })
                    .collect(),
                unclear: self.unclear(&s.account_id),
                checking: s.expected.clone(),
                problem: None,
            };
            if !s.expected.is_empty() {
                look_again(s, Duration::from_secs(3));
            }
            let changed = s.portfolio.as_ref() != Some(&portfolio);
            s.portfolio = Some(portfolio);
            self.resubscribe(&shared);
            if changed {
                shared.push_portfolio();
            }
            if asked && let Some(s) = &shared.session {
                let _ = s.events.send(api::Event::PositionsChanged);
                let _ = s.events.send(api::Event::OrdersChanged);
                let _ = s.events.send(api::Event::Account(shared.account_info(s)));
            }
        }
    }

    /// `None` while it is not certain what is open.
    pub fn standing(&self, a: &str) -> Option<Standing> {
        let shared = self.shared();
        let s = shared.account_ref(a).ok().filter(|_| shared.state.phase == Phase::Online)?;
        let portfolio = s.portfolio.clone().filter(|p| s.is_certain(p) && p.unclear.is_empty())?;
        let since = shared.state.since;
        let fresh =
            portfolio.positions.iter().all(|h| s.quote(&h.position.symbol).is_some_and(|q| q.received >= since));
        Some(Standing { portfolio, equity: shared.account_info(s).equity, fresh })
    }

    fn unclear(&self, a: &str) -> Vec<Unclear> {
        self.0.journal.unclear(a).into_iter().map(|e| Unclear { request: e.request, at: e.at }).collect()
    }

    /// Tells that the positions could not be read. The last ones stay, marked.
    fn cannot_read(&self, id: u64, client: &Client, code: ErrorCode) {
        let mut shared = self.shared();
        let Some(s) = shared.session.as_mut().filter(|s| s.id == id) else { return };
        let Some(account) = client.cached_account() else { return };
        s.expected.iter_mut().for_each(|c| c.missing |= now_ms() - c.at > SHOWS_UP);
        // Without an earlier look nothing is shown, rather than a 0 that looks real.
        let amounts = account.balance.zip(account.credit).or(s.portfolio.as_ref().map(|p| (p.balance, p.credit)));
        let Some((balance, credit)) = amounts else { return };
        let mut new = s.portfolio.clone().unwrap_or_else(|| Portfolio {
            account_id: s.account_id.clone(),
            kind: kind(&account),
            blocked: blocked(Some(&account)),
            currency: account.currency.clone(),
            balance,
            credit,
            positions: vec![],
            orders: vec![],
            unclear: vec![],
            checking: vec![],
            problem: None,
        });
        // What is not a number stays as it was, and the problem marks it as old.
        (new.balance, new.credit) = (balance, credit);
        new.problem = Some(code);
        (new.kind, new.blocked) = (kind(&account), blocked(Some(&account)));
        new.unclear = self.unclear(&s.account_id);
        let old = s.portfolio.replace(new);
        s.show_expected();
        if s.portfolio != old {
            shared.push_portfolio();
            if let Some(s) = &shared.session {
                let _ = s.events.send(api::Event::Account(shared.account_info(s)));
            }
        }
    }

    /// Which of the expected positions need no more looking for: they are
    /// listed, or their deals show that they were closed.
    async fn closed_already(&self, id: u64, client: &Client, positions: &[mt5::Position]) -> Vec<String> {
        const DAY: i64 = 86_400;
        let expected = match &self.shared().session {
            Some(s) if s.id == id => s.expected.clone(),
            _ => return vec![],
        };
        let listed = |c: &Checking| positions.iter().any(|p| p.ticket.to_string() == c.ticket);
        let (mut done, open): (Vec<_>, Vec<_>) = expected.into_iter().partition(listed);
        if let Some(first) = open.iter().map(|c| c.at / 1000).min() {
            let deals = client.deals(first - DAY, now_ms() / 1000 + DAY).await.unwrap_or_default();
            done.extend(open.into_iter().filter(|c| {
                let of = deals.iter().filter(|d| d.position.to_string() == c.ticket);
                let (opened, closed) = of.fold((0.0, 0.0), |(opened, closed), d| match d.entry {
                    DealEntry::Opens => (opened + d.lots, closed),
                    _ => (opened, closed + d.lots),
                });
                opened > 0.0 && closed > opened - 1e-7
            }));
        }
        done.into_iter().map(|c| c.ticket).collect()
    }

    /// What an order form needs. Waits a moment for exchange rates.
    pub async fn contract(&self, symbol: &str) -> api::Result<Contract> {
        let client = {
            let shared = self.shared();
            let s = shared.session.as_ref().filter(|_| shared.state.phase == Phase::Online);
            s.map(|s| s.client.clone()).ok_or_else(|| error(ErrorCode::NotConnected, "no connection right now"))?
        };
        crate::app::known(&client, symbol)?;
        let spec = client.spec(symbol).await.map_err(from_mt5)?;
        let spec = spec.ok_or_else(|| ApiError::new(ErrorCode::Protocol, "the broker does not tell the details"))?;
        let mut unit_value = None;
        for _ in 0..20 {
            {
                let mut shared = self.shared();
                let Some(s) = shared.session.as_mut() else { break };
                unit_value = s.unit_value(&spec);
                self.resubscribe(&shared);
            }
            if unit_value.is_some() || spec.calculation == Calculation::Unknown {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
        let leverage = client.cached_account().map(|a| a.leverage).filter(|x| *x > 0);
        use mt5::TradingMode as M;
        Ok(Contract {
            contract_size: spec.contract_size,
            leverage,
            tick_size: spec.tick_size,
            volume_min: spec.lots_min,
            volume_max: spec.lots_max,
            volume_step: spec.lots_step,
            unit_value,
            stops_distance: spec.stops_distance.unwrap_or(0.0),
            can_buy: matches!(spec.trading, Some(M::Full | M::LongOnly)),
            can_sell: matches!(spec.trading, Some(M::Full | M::ShortOnly)),
        })
    }
}
