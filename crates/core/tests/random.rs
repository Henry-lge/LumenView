//! Many invented actions of a user, of other programs and of a bad connection
//! against the simulator. After each step the program shows what is really
//! there, or says that it is not sure. Nothing is ever sent twice.
//!
//! A failure names its seed. `SEED=7 STEPS=200 cargo test --test random`
//! repeats one; the choices are the same then, the timing nearly.
//!
//! Two ways of a server are left out, because nobody could notice them: a stop
//! limit order that becomes a limit order without a message, and a login that
//! does not list a stop which was set while there was no connection.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lumenview_api::{
    Actor, Change, ConnectionState, Core, ErrorCode, Modify, OrderKind, OrderRequest, OrderResult, OrderStatus, Side,
};
use lumenview_core::{App, Error, Options, Portfolio, Simulator, Unknown};
use mt5_sim::wire::TradeRequest;
use mt5_sim::{Changes, Config, ListLayout, LiveList, Open, PendingNews, Server, Trading, action, kind, stops, units};
use tempfile::TempDir;
use tokio::time::sleep;

const PIP: f64 = 0.0001;
const SYMBOLS: [(&str, f64); 2] = [("EURUSD", 1.1), ("GBPUSD", 1.3)];

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a, T>(&mut self, all: &'a [T]) -> Option<&'a T> {
        if all.is_empty() { None } else { Some(&all[self.below(all.len())]) }
    }

    fn pips(&mut self, from: usize, to: usize) -> f64 {
        (from + self.below(to - from)) as f64 * PIP
    }
}

fn round(v: f64) -> f64 {
    (v * 1e5).round() / 1e5
}

#[derive(Debug, Clone)]
enum Call {
    Place(OrderRequest),
    Modify(String, Modify),
    Close(String, Option<f64>),
    Cancel(String),
}

struct World {
    app: App,
    sim: Arc<Server>,
    a: String,
    shown: Arc<Mutex<Option<Portfolio>>>,
    random: Random,
    normal: Trading,
    prices: HashMap<&'static str, f64>,
    ids: usize,
    asked: Vec<OrderRequest>,
    /// The ids of the orders that the program took.
    taken: HashSet<String>,
    log: Vec<String>,
    /// The connection was cut in the last step, which may show only now.
    was_cut: bool,
    /// How long the program may take to notice.
    patience: Duration,
    /// Steps after which positions could not be read, or stops were not known.
    unsure: usize,
    /// The largest number of orders whose fate was not known.
    unclear: usize,
    /// How often a new order was refused because of an unclear one.
    locked: usize,
    _dir: TempDir,
}

/// What is shown as certain and is not true. `Ok(false)`: it is not certain.
fn compare(shown: Option<&Portfolio>, (positions, orders): &(Vec<Open>, Vec<Open>)) -> Result<bool, String> {
    let Some(p) = shown.filter(|p| p.problem.is_none()) else { return Ok(false) };
    let mut sure = p.checking.is_empty();
    let price = |v: f64| (v != 0.0).then_some(v);
    let mut stops = |u: Unknown, shown: (Option<f64>, Option<f64>), real: &Open| {
        sure &= !u.sl && !u.tp;
        (u.sl || shown.0 == price(real.sl)) && (u.tp || shown.1 == price(real.tp))
    };
    for real in positions {
        let ticket = real.ticket.to_string();
        let Some(h) = p.positions.iter().find(|h| h.position.ticket == ticket) else {
            if p.checking.iter().any(|c| c.ticket == ticket) {
                continue;
            }
            return Err(format!("position {ticket} is missing"));
        };
        let same = h.position.volume == real.lots && (h.position.side == Side::Buy) == (real.kind == kind::BUY);
        if !same || !stops(h.unknown, (h.position.sl, h.position.tp), real) {
            return Err(format!("shown {:?} {:?}, real {real:?}", h.position, h.unknown));
        }
    }
    for real in orders {
        let ticket = real.ticket.to_string();
        let Some(o) = p.orders.iter().find(|o| o.order.ticket == ticket) else {
            return Err(format!("order {ticket} is missing"));
        };
        let buy = real.kind.is_multiple_of(2);
        let expected = [OrderKind::Limit, OrderKind::Stop, OrderKind::StopLimit][real.kind as usize / 2 - 1];
        let same = (o.order.kind, o.order.price, o.order.volume) == (expected, real.price, real.lots)
            && (o.order.side == Side::Buy) == buy
            && o.order.stop_limit_price == price(real.limit);
        if !same || !stops(o.unknown, (o.order.sl, o.order.tp), real) {
            return Err(format!("shown {:?} {:?}, real {real:?}", o.order, o.unknown));
        }
    }
    let there = |all: &[Open], t: &str| all.iter().any(|o| o.ticket.to_string() == t);
    if let Some(h) = p.positions.iter().find(|h| !there(positions, &h.position.ticket)) {
        return Err(format!("position {} is gone", h.position.ticket));
    }
    if let Some(o) = p.orders.iter().find(|o| !there(orders, &o.order.ticket)) {
        return Err(format!("order {} is gone", o.order.ticket));
    }
    Ok(sure)
}

impl World {
    async fn new(seed: u64, config: Config, patience: Duration) -> Self {
        let normal = config.trading.clone();
        let sim = Arc::new(Server::start(config).await.unwrap());
        for (name, at) in SYMBOLS {
            sim.set_price(name, at, round(at + 0.1 * PIP));
        }
        let dir = tempfile::tempdir().unwrap();
        let simulator = Some(Simulator { server: "Sim-Demo".into(), address: sim.addr() });
        let options = Options { config_dir: Some(dir.path().into()), simulator, ..Options::default() };
        let app = App::new(options).unwrap();
        let login = || app.login("Sim-Demo", 1000, String::from("simulation").into());
        if let Err(Error::Certificate(c)) = login().await {
            app.trust("Sim-Demo", &c.sha256).unwrap();
            login().await.unwrap();
        }
        let a = app.accounts().await.unwrap()[0].account_id.clone();
        let shown = Arc::new(Mutex::new(None));
        let (stream, sink) = (app.open_stream(), shown.clone());
        tokio::spawn(async move {
            loop {
                if let Some(p) = stream.next().await.portfolio {
                    *sink.lock().unwrap() = Some(p);
                }
            }
        });
        Self {
            app,
            sim,
            a,
            shown,
            random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            normal,
            prices: SYMBOLS.into(),
            ids: 0,
            asked: vec![],
            taken: HashSet::new(),
            log: vec![],
            was_cut: false,
            patience,
            unsure: 0,
            unclear: 0,
            locked: 0,
            _dir: dir,
        }
    }

    fn move_price(&mut self) {
        let (name, start) = SYMBOLS[self.random.below(2)];
        let step = self.random.pips(0, 41) - 20.0 * PIP;
        let bid = round((self.prices[name] + step).clamp(start - 0.01, start + 0.01));
        self.prices.insert(name, bid);
        self.log.push(format!("  {name} at {bid}"));
        self.sim.set_price(name, bid, round(bid + 0.1 * PIP));
    }

    fn order(&mut self) -> OrderRequest {
        // Sometimes the same once more, as if a button was hit twice.
        if self.random.chance(12)
            && let Some(old) = self.random.pick(&self.asked).cloned()
        {
            return old;
        }
        self.ids += 1;
        let r = &mut self.random;
        let symbol = SYMBOLS[r.below(2)].0;
        let side = if r.chance(50) { Side::Buy } else { Side::Sell };
        let kind =
            [OrderKind::Market, OrderKind::Market, OrderKind::Limit, OrderKind::Stop, OrderKind::StopLimit][r.below(5)];
        let way = if side == Side::Buy { 1.0 } else { -1.0 };
        let now = self.prices[symbol];
        let price = match kind {
            OrderKind::Market => None,
            OrderKind::Limit => Some(round(now - way * r.pips(2, 30))),
            _ => Some(round(now + way * r.pips(2, 30))),
        };
        let limit = (kind == OrderKind::StopLimit).then(|| round(price.unwrap() - way * r.pips(1, 10)));
        let entry = limit.or(price).unwrap_or(now);
        let stop = |r: &mut Random, way: f64| r.chance(60).then(|| round(entry + way * r.pips(5, 40)));
        let new = OrderRequest {
            client_order_id: format!("id-{}", self.ids),
            symbol: symbol.into(),
            side,
            kind,
            volume: 0.01 * (1 + r.below(5)) as f64,
            price,
            stop_limit_price: limit,
            sl: stop(r, -way),
            tp: stop(r, way),
            max_deviation_points: None,
            comment: None,
        };
        self.asked.push(new.clone());
        new
    }

    fn call(&mut self) -> Call {
        // A user acts on what is shown, right or wrong.
        let shown = self.shown.lock().unwrap().clone();
        let (positions, orders) = shown.map(|p| (p.positions, p.orders)).unwrap_or_default();
        let full = positions.len() + orders.len() > 12;
        let what = self.random.below(10) + if full { 4 } else { 0 };
        let near = |r: &mut Random, at: f64| match r.below(4) {
            0 => Change::Keep,
            1 => Change::Clear,
            _ => Change::Set(round(at + r.pips(0, 61) - 30.0 * PIP)),
        };
        if what >= 4
            && what.is_multiple_of(2)
            && let Some(o) = self.random.pick(&orders).map(|o| o.order.clone())
        {
            if self.random.chance(40) {
                return Call::Cancel(o.ticket);
            }
            let price = self.random.chance(60).then(|| round(o.price + self.random.pips(0, 11) - 5.0 * PIP));
            let (sl, tp) = (near(&mut self.random, o.price), near(&mut self.random, o.price));
            return Call::Modify(o.ticket, Modify { price, sl, tp, only_tighter: false });
        }
        if what >= 4
            && let Some(p) = self.random.pick(&positions).map(|p| p.position.clone())
        {
            if self.random.chance(45) {
                let part = self.random.chance(40).then(|| 0.01 * (1 + self.random.below(3)) as f64);
                return Call::Close(p.ticket, part);
            }
            let at = self.prices[p.symbol.as_str()];
            let (sl, tp) = (near(&mut self.random, at), near(&mut self.random, at));
            return Call::Modify(p.ticket, Modify { price: None, sl, tp, only_tighter: false });
        }
        Call::Place(self.order())
    }

    /// Another program, or the user's phone.
    fn foreign(&mut self) -> TradeRequest {
        let (positions, orders) = self.sim.open();
        let r = &mut self.random;
        let at = |p: &Open| self.prices[p.symbol.as_str()];
        match r.below(6) {
            0 | 1 => {
                let symbol = SYMBOLS[r.below(2)].0.into();
                let (volume, kind) = (units(0.02), r.below(2) as u32);
                TradeRequest {
                    action: action::MARKET,
                    symbol,
                    volume,
                    kind,
                    filling: 1,
                    price: 1.0,
                    ..Default::default()
                }
            }
            2 if !orders.is_empty() => {
                let o = r.pick(&orders).unwrap();
                TradeRequest {
                    action: action::CANCEL,
                    symbol: o.symbol.as_str().into(),
                    order: o.ticket,
                    ..Default::default()
                }
            }
            3 if !orders.is_empty() => {
                let o = r.pick(&orders).unwrap();
                let price = round(o.price + r.pips(1, 5));
                TradeRequest {
                    action: action::REVISE,
                    symbol: o.symbol.as_str().into(),
                    order: o.ticket,
                    kind: o.kind,
                    volume: units(o.lots),
                    price,
                    limit_price: if o.limit == 0.0 { 0.0 } else { round(o.limit + price - o.price) },
                    ..Default::default()
                }
            }
            4 if !positions.is_empty() => {
                let p = r.pick(&positions).unwrap();
                let way = if p.kind == kind::BUY { 1.0 } else { -1.0 };
                stops(&p.symbol, p.ticket, round(at(p) - way * r.pips(5, 40)), 0.0)
            }
            _ => {
                let Some(p) = r.pick(&positions) else { return TradeRequest::default() };
                let lots = if r.chance(50) { 0.01 } else { p.lots };
                TradeRequest {
                    action: action::MARKET,
                    symbol: p.symbol.as_str().into(),
                    volume: units(lots),
                    kind: 1 - p.kind,
                    filling: 1,
                    price: 1.0,
                    position: p.ticket,
                    ..Default::default()
                }
            }
        }
    }

    fn fault(&mut self) -> Trading {
        let t = self.normal.clone();
        match self.random.below(16) {
            0 => Trading { drop_on_trade: true, ..t },
            1 => Trading { lose_orders: true, ..t },
            2 => Trading { half_answer: true, ..t },
            3 => Trading { silent: true, ..t },
            4 => Trading { short_answers: true, ..t },
            5 => Trading { fill_only: Some(0.01), ..t },
            6 => Trading { fill_on_cancel: true, ..t },
            7 => Trading { most_lots: Some(0.02), ..t },
            8 => Trading { changes: Changes::Garbled, ..t },
            9 => Trading { changes: Changes::Missing, ..t },
            10 => Trading { foreign_event: true, ..t },
            11 => Trading { list_garbled: true, ..t },
            12 => Trading { short_answers: true, changes: Changes::Missing, ..t },
            13 => Trading { silent: true, changes: Changes::Missing, ..t },
            _ => {
                let codes = [10_004, 10_006, 10_018, 10_019, 10_020, 10_021];
                Trading { refuse: Some(codes[self.random.below(codes.len())]), ..t }
            }
        }
    }

    /// The tags of all orders that would open something.
    fn opened(&self) -> Vec<String> {
        let trades = self.sim.trades();
        let requests = trades.iter().map(|op| TradeRequest::read(op).expect("a whole request"));
        let opening = requests.filter(|op| (2..=5).contains(&op.action) && op.position == 0);
        opening.map(|op| op.comment.chars().take(12).collect()).collect()
    }

    fn fail(&self, seed: u64, step: usize, why: &str) -> ! {
        let recent = self.log.iter().rev().take(40).rev().cloned().collect::<Vec<_>>().join("\n");
        panic!("SEED={seed}, step {step}: {why}\n{recent}\nreal: {:?}", self.sim.open());
    }

    /// Waits until everything shown is true.
    async fn settle(&mut self, seed: u64, step: usize) {
        let start = Instant::now();
        let mut unsure = 0;
        loop {
            let up = self.app.connection(&self.a).await.unwrap() == ConnectionState::Connected;
            let shown = self.shown.lock().unwrap().clone();
            let real = self.sim.open();
            match compare(shown.as_ref(), &real) {
                _ if !up => {}
                Ok(true) => break,
                // It may stay so for long, which is fine.
                Ok(false) if unsure > 10 => {
                    self.unsure += 1;
                    self.log.push("  not sure".into());
                    break;
                }
                Ok(false) => unsure += 1,
                Err(why) if start.elapsed() > self.patience => {
                    self.fail(seed, step, &format!("{why}\nshown: {shown:?}"))
                }
                Err(_) => {}
            }
            if start.elapsed() > Duration::from_secs(40) {
                self.fail(seed, step, "no connection");
            }
            sleep(Duration::from_millis(50)).await;
        }
        let unclear = self.shown.lock().unwrap().as_ref().map_or(0, |p| p.unclear.len());
        self.unclear = self.unclear.max(unclear);
    }

    /// Without disturbances a new login tells everything. Stops that somebody
    /// removed meanwhile may stay in doubt.
    async fn all_clear(&mut self, seed: u64, step: usize) {
        let start = Instant::now();
        while !self.is_readable() {
            if start.elapsed() > Duration::from_secs(30) {
                let shown = self.shown.lock().unwrap().clone();
                self.fail(seed, step, &format!("still not sure\nshown: {shown:?}"));
            }
            sleep(Duration::from_millis(100)).await;
        }
    }

    /// Orders whose fate is not known, as the user sees it.
    fn doubts(&self) -> Vec<String> {
        let shown = self.shown.lock().unwrap();
        let Some(p) = shown.as_ref() else { return vec![] };
        let missing = p.checking.iter().filter(|c| c.missing).map(|c| &c.request.client_order_id);
        p.unclear.iter().map(|u| &u.request.client_order_id).chain(missing).cloned().collect()
    }

    /// With an unclear order nothing new goes out. Mostly the user then looks.
    async fn look_after_unclear(&mut self, seed: u64, step: usize) {
        let before = self.doubts();
        if before.is_empty() {
            return;
        }
        let (order, sent) = (self.order(), self.sim.trades().len());
        let id = order.client_order_id.clone();
        let known = self.taken.contains(&id);
        let done = self.app.place_order(&self.a, &Actor::User, order).await;
        self.log.push(format!("  unclear {before:?}, a new order {id}: {done:?}"));
        if done.is_ok() {
            self.taken.insert(id);
        }
        // Some may have been found meanwhile, but not if they still are unclear.
        sleep(Duration::from_millis(300)).await;
        let still = self.doubts().iter().any(|d| before.contains(d));
        if still && !known {
            if !matches!(&done, Err(e) if e.code == ErrorCode::UnclearOrder) || self.sim.trades().len() > sent {
                self.fail(seed, step, "a new order went out although another one is unclear");
            }
            self.locked += 1;
        }
        if self.random.chance(70) {
            for id in self.doubts() {
                let _ = self.app.dismiss(&self.a, &id);
            }
        }
    }

    fn is_readable(&self) -> bool {
        let shown = self.shown.lock().unwrap().clone();
        shown.as_ref().is_some_and(|p| p.problem.is_none() && p.checking.is_empty())
            && compare(shown.as_ref(), &self.sim.open()).is_ok()
    }

    async fn step(&mut self, seed: u64, step: usize) {
        self.log.push(format!("step {step}"));
        self.look_after_unclear(seed, step).await;
        if self.random.chance(60) {
            self.move_price();
        }
        let bad = self.random.chance(35);
        if bad {
            let fault = self.fault();
            self.log.push(format!("  fault {}", changed(&self.normal, &fault)));
            self.sim.set_trading(fault);
        }
        let count = 1 + self.random.below(5) / 4;
        let calls: Vec<Call> = (0..count).map(|_| self.call()).collect();
        let foreign = self.random.chance(30).then(|| self.foreign()).filter(|op| op.action != 0);
        let (after, cut) = (self.random.below(120) as u64, self.random.chance(10));
        calls.iter().for_each(|c| self.log.push(format!("  {c:?}")));
        if let Some(op) = &foreign {
            self.log.push(format!("  foreign after {after} ms: {op:?}"));
        }
        if cut {
            self.log.push(format!("  connection cut after {after} ms"));
        }

        let before = self.sim.trades().len();
        let sim = self.sim.clone();
        let meanwhile = tokio::spawn(async move {
            sleep(Duration::from_millis(after)).await;
            if let Some(op) = foreign {
                sim.foreign_order(&op);
            }
            if cut {
                sim.drop_connections();
            }
        });
        // Ids of orders that were sent before or are sent twice at once.
        let mut taken = self.taken.clone();
        if let [Call::Place(one), Call::Place(two)] = &calls[..]
            && one.client_order_id == two.client_order_id
        {
            taken.insert(one.client_order_id.clone());
        }
        let mut running = vec![];
        for c in calls.clone() {
            let (app, a) = (self.app.clone(), self.a.clone());
            running.push(tokio::spawn(async move {
                match c {
                    Call::Place(o) => app.place_order(&a, &Actor::User, o).await,
                    Call::Modify(t, m) => app.modify(&a, &Actor::User, &t, m).await,
                    Call::Close(t, v) => app.close(&a, &Actor::User, &t, v).await,
                    Call::Cancel(t) => app.cancel(&a, &Actor::User, &t).await,
                }
            }));
        }
        let mut done = vec![];
        for r in running {
            let r = r.await.unwrap();
            self.log.push(match &r {
                Ok(r) => format!("  -> {:?} {:?} {:?} {}", r.status, r.ticket, r.retcode, r.message),
                Err(e) => format!("  -> {:?} {}", e.code, e.message),
            });
            done.push(r);
        }
        meanwhile.await.unwrap();

        // Never more than was asked for, and nothing behind an error.
        let sent = self.sim.trades().len() - before;
        let may = done.iter().filter(|r| r.is_ok()).count();
        if sent > may {
            self.fail(seed, step, &format!("{sent} orders were sent for {may} answers"));
        }
        for (c, r) in calls.iter().zip(&done) {
            if let (Call::Place(o), Ok(_)) = (c, r) {
                self.taken.insert(o.client_order_id.clone());
            }
        }
        let opened = self.opened();
        if opened.iter().collect::<HashSet<_>>().len() != opened.len() || opened.len() > self.taken.len() {
            self.fail(seed, step, "an order was sent twice");
        }
        let was_cut = std::mem::replace(&mut self.was_cut, cut);
        if !bad && !cut && !was_cut {
            for (c, r) in calls.iter().zip(&done) {
                self.believable((seed, step), &taken, c, r);
            }
        }
        self.sim.set_trading(self.normal.clone());
        self.settle(seed, step).await;
    }

    /// Without any trouble every answer is a clear one.
    fn believable(
        &self,
        (seed, step): (u64, usize),
        before: &HashSet<String>,
        c: &Call,
        r: &lumenview_api::Result<OrderResult>,
    ) {
        let vague = match r {
            Ok(r) => r.status == OrderStatus::Unknown,
            Err(e) => matches!(e.code, ErrorCode::Protocol | ErrorCode::Internal | ErrorCode::Timeout),
        };
        // One that is asked about again may be unclear or still on its way.
        let again = matches!(c, Call::Place(o) if before.contains(&o.client_order_id));
        if vague && !again && self.normal == self.plain() {
            self.fail(seed, step, "an unclear answer without a reason");
        }
    }

    fn plain(&self) -> Trading {
        Trading { slippage: self.normal.slippage, ..Trading::default() }
    }
}

/// The names of the switches that differ.
fn changed(a: &Trading, b: &Trading) -> String {
    let (a, b) = (format!("{a:#?}"), format!("{b:#?}"));
    b.lines().filter(|l| !a.contains(*l)).map(str::trim).collect::<Vec<_>>().join(" ")
}

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

async fn run(name: &str, seed: u64, config: Config, patience: Duration) {
    let (seed, steps) = (number("SEED").unwrap_or(seed), number("STEPS").unwrap_or(20) as usize);
    let mut w = World::new(seed, config, patience).await;
    for step in 0..steps {
        w.step(seed, step).await;
        if step % 10 == 9 {
            // A new login clears everything up, unless the server is one of those that are not understood.
            w.app.reconnect().unwrap();
            w.log.push("  new login".into());
            sleep(Duration::from_millis(300)).await;
            w.settle(seed, step).await;
            // These two ways are not understood, so the program stays unsure.
            if !w.normal.wide_positions && !w.normal.part_gets_new_ticket {
                w.all_clear(seed, step).await;
            }
        }
    }
    let orders = w.sim.trades().len();
    println!(
        "{name}: seed {seed}, {steps} steps, {} not sure, {} unclear, {} locked, {orders} orders",
        w.unsure, w.unclear, w.locked
    );
}

fn quick(trading: Trading) -> Config {
    Config { tick_every: Duration::from_millis(50), trading, ..Config::demo(1000, "simulation") }
}

/// A change that nobody reports is noticed with the next look.
const LATER: Duration = Duration::from_secs(25);

#[tokio::test]
async fn as_measured_and_assumed() {
    run("assumed", 1, quick(Trading::default()), LATER).await;
}

#[tokio::test]
async fn like_the_broker() {
    let config = Config { tick_every: Duration::from_millis(50), ..Config::like_broker(1000, "simulation") };
    run("broker", 2, config, LATER).await;
}

#[tokio::test]
async fn with_every_layout_of_the_list() {
    let one = async |list_layout| {
        let trading = Trading { list_layout, ..Trading::default() };
        run(&format!("{list_layout:?}"), 30 + list_layout as u64, quick(trading), LATER).await;
    };
    let [a, b, c, d, e] = ListLayout::ALL.map(one);
    let wide = quick(Trading { wide_positions: true, ..Trading::default() });
    tokio::join!(a, b, c, d, e, run("wide positions", 13, wide, LATER));
}

#[tokio::test]
async fn with_other_lists_on_a_connection() {
    let one = async |name, seed, live_list| {
        run(name, seed, quick(Trading { live_list, ..Trading::default() }), LATER).await;
    };
    tokio::join!(one("current list", 4, LiveList::Current), one("old list", 14, LiveList::Old));
}

#[tokio::test]
async fn with_other_news_of_pending_orders() {
    for (i, pending) in
        [PendingNews::Replaced, PendingNews::Bare, PendingNews::Odd, PendingNews::Untold].into_iter().enumerate()
    {
        let name = format!("{pending:?}");
        run(&name, 5 + i as u64, quick(Trading { pending, ..Trading::default() }), LATER).await;
    }
}

#[tokio::test]
async fn with_new_tickets_for_parts() {
    run("new ticket for a part", 9, quick(Trading { part_gets_new_ticket: true, ..Trading::default() }), LATER).await;
}

#[tokio::test]
async fn with_new_tickets_for_fills() {
    run("new ticket for a fill", 10, quick(Trading { fill_gets_new_ticket: true, ..Trading::default() }), LATER).await;
}

#[tokio::test]
async fn with_confirmations_first() {
    run("confirmation first", 11, quick(Trading { confirm_first: true, ..Trading::default() }), LATER).await;
}
