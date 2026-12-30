//! A small trading server that behaves like the measured one.
//!
//! It talks over queues in memory, so that tests can run with a paused clock.
#![allow(dead_code)]

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use lv_mt5::transport::{Dial, Dialing, Link};
use lv_mt5::wire::*;
use lv_mt5::{Access, Address, Error, Event, Observer, Place, Terminal, Zeroizing};
use tokio::sync::mpsc;
use tokio::time::Instant;

pub const ACCOUNT: u64 = 987_654_321;
pub const PASSWORD: &str = "correct horse";
pub const SERVER: &str = "Example-Demo";

/// An invented key.
pub fn connection_key() -> Key {
    Key::new([0x5a; 32])
}

/// What the server does with a trade request.
#[derive(Clone, Copy, PartialEq)]
pub enum Manners {
    /// Executes it and tells everything.
    Normal,
    /// Executes it and breaks the connection.
    HangUp,
    /// Says nothing at all.
    Silent,
    /// Only the short answer, with this code.
    Short(u32),
    /// The real result with this code, nothing executed.
    Verdict(u32),
}

pub type Hook = Box<dyn FnOnce(&Broker) + Send>;

pub struct State {
    pub positions: Vec<PositionRecord>,
    pub orders: Vec<OrderRecord>,
    pub history: History,
    pub symbols: Vec<SymbolRecord>,
    pub terms: TermsRecord,
    pub balance: f64,
    pub password: String,
    pub manners: Manners,
    /// So many of the next change messages get lost.
    pub lose_changes: usize,
    /// So many of the next change messages are cut off.
    pub cut_changes: usize,
    /// The history invents a position that nobody else knows.
    pub contradict: bool,
    /// New logins do not show stops.
    pub hide_stops: bool,
    /// Runs when the next list is asked for, before it is answered.
    pub before_list: Option<Hook>,
    /// A result of another program arrives before every own one.
    pub foreign_first: bool,
    pub answer_bars: Vec<(Duration, Vec<BarRecord>)>,
    /// Do not connect.
    pub unreachable: bool,
    /// The login ends without an answer.
    pub drop_logins: bool,
    /// The login stays without an answer, but the connection lives on.
    pub ignore_logins: bool,
    /// Code in the answer to a login.
    pub login_code: u8,
    /// The account cannot be read.
    pub hide_account: bool,
    pub margin_mode: u32,
    /// Login after which nothing is answered any more, not even heartbeats, as
    /// soon as it subscribes to depth.
    pub mute_on_depth: bool,
    /// The last question for the history.
    pub asked_history: Option<HistoryQuestion>,
    pub refuse_certificate: bool,
    /// Everything received: login number, command, body, time.
    pub log: Vec<(usize, u16, Vec<u8>, Instant)>,
    pub dials: Vec<Instant>,
    pub live: usize,
    pub most_live: usize,
    next_ticket: u64,
    number: u32,
    lines: Vec<mpsc::Sender<Vec<u8>>>,
}

#[derive(Clone)]
pub struct Broker(pub Arc<Mutex<State>>);

fn session_key(login: usize) -> Key {
    Key::new([login as u8 + 1; 32])
}

pub fn symbol(name: &str, number: u32) -> SymbolRecord {
    SymbolRecord {
        name: name.into(),
        digits: 5,
        number,
        path: "Forex".into(),
        ..Default::default()
    }
}

impl Broker {
    pub fn new() -> Self {
        let terms = TermsRecord {
            symbol: "EURUSD".into(),
            profit_currency: "USD".into(),
            point: 0.00001,
            contract_size: 100_000.0,
            trading: 4,
            execution: 2,
            fillings: 2,
            volume_min: 1_000_000,
            volume_max: 10_000_000_000,
            volume_step: 1_000_000,
            ..Default::default()
        };
        Self(Arc::new(Mutex::new(State {
            positions: vec![],
            orders: vec![],
            history: History::default(),
            symbols: vec![symbol("EURUSD", 1), symbol("GBPUSD", 2)],
            terms,
            balance: 1000.0,
            password: PASSWORD.into(),
            manners: Manners::Normal,
            lose_changes: 0,
            cut_changes: 0,
            contradict: false,
            hide_stops: false,
            before_list: None,
            foreign_first: false,
            answer_bars: vec![],
            unreachable: false,
            drop_logins: false,
            ignore_logins: false,
            login_code: 0,
            hide_account: false,
            margin_mode: 2,
            mute_on_depth: false,
            asked_history: None,
            refuse_certificate: false,
            log: vec![],
            dials: vec![],
            live: 0,
            most_live: 0,
            next_ticket: 100,
            number: 1000,
            lines: vec![],
        })))
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    pub fn logins(&self) -> usize {
        self.count(command::LOGIN)
    }

    pub fn count(&self, command: u16) -> usize {
        self.state()
            .log
            .iter()
            .filter(|entry| entry.1 == command)
            .count()
    }

    pub fn requests(&self) -> Vec<TradeRequest> {
        let state = self.state();
        let trades = state.log.iter().filter(|entry| entry.1 == command::TRADE);
        trades
            .map(|entry| TradeRequest::read(&entry.2).unwrap())
            .collect()
    }

    pub fn push(&self, command: u16, body: Vec<u8>) {
        let state = self.state();
        let login = state.lines.len() - 1;
        let frame = ServerFrame {
            command,
            code: 0,
            body,
        };
        let _ = state.lines[login].try_send(frame.seal(&session_key(login)));
    }

    pub fn push_raw(&self, packet: Vec<u8>) {
        let _ = self.state().lines.last().unwrap().try_send(packet);
    }

    pub fn hang_up(&self) {
        let mut state = self.state();
        let login = state.lines.len() - 1;
        // Closing the channel is what the client sees as a break.
        state.lines[login] = mpsc::channel(1).0;
    }

    pub fn quote(&self, number: u32, bid: f64, ask: f64) {
        let fields = 0xc0 | u32::from(bid > 0.0) | u32::from(ask > 0.0) << 1;
        let quote = QuoteRecord {
            symbol: number,
            time: 1_700_000_312,
            fields,
            bid,
            ask,
            flags: 1024,
            ..Default::default()
        };
        self.push(command::QUOTES, write_quotes(&[quote]));
    }

    fn changes(&self, entries: Vec<(u32, ChangeBody)>) {
        let mut state = self.state();
        let changes: Vec<Change> = entries
            .into_iter()
            .map(|(operation, body)| {
                state.number += 3;
                Change {
                    number: state.number,
                    operation,
                    body,
                }
            })
            .collect();
        if state.lose_changes > 0 {
            state.lose_changes -= 1;
            return;
        }
        let mut body = write_changes(&changes);
        if state.cut_changes > 0 {
            state.cut_changes -= 1;
            body.pop();
        }
        drop(state);
        self.push(command::CHANGES, body);
    }

    fn ticket(&self) -> u64 {
        let mut state = self.state();
        state.next_ticket += 1;
        state.next_ticket
    }

    /// Executes a request as another program or the client would.
    pub fn execute(&self, request: &TradeRequest) -> TradeResult {
        match request.action {
            2..=4 => self.deal(request),
            5 => {
                let order = OrderRecord {
                    ticket: self.ticket(),
                    symbol: request.symbol.clone(),
                    time: 1_700_000_000,
                    kind: request.kind,
                    price: request.price,
                    limit_price: request.limit_price,
                    stop_loss: request.stop_loss,
                    take_profit: request.take_profit,
                    volume_start: request.volume,
                    volume_open: request.volume,
                    comment: request.comment.clone(),
                    ..Default::default()
                };
                self.state().orders.push(order.clone());
                let body = ChangeBody::Order(Box::new(order.clone()));
                self.changes(vec![(0, body.clone()), (1, body)]);
                TradeResult {
                    code: 10009,
                    order: order.ticket,
                    ..Default::default()
                }
            }
            6 => {
                let position = {
                    let mut state = self.state();
                    let position = state
                        .positions
                        .iter_mut()
                        .find(|p| p.ticket == request.position)
                        .unwrap();
                    position.stop_loss = request.stop_loss;
                    position.take_profit = request.take_profit;
                    position.clone()
                };
                self.changes(vec![(1, dealt(DealRecord::default(), position, 0.0))]);
                TradeResult {
                    code: 10009,
                    ..Default::default()
                }
            }
            7 => {
                let order = {
                    let mut state = self.state();
                    let order = state
                        .orders
                        .iter_mut()
                        .find(|o| o.ticket == request.order)
                        .unwrap();
                    order.price = request.price;
                    order.limit_price = request.limit_price;
                    order.stop_loss = request.stop_loss;
                    order.take_profit = request.take_profit;
                    order.clone()
                };
                self.changes(vec![(1, ChangeBody::Order(Box::new(order)))]);
                TradeResult {
                    code: 10009,
                    order: request.order,
                    ..Default::default()
                }
            }
            8 => {
                let order = self.finish_order(request.order);
                let body = ChangeBody::Order(Box::new(order.clone()));
                self.changes(vec![
                    (1, body.clone()),
                    (2, body),
                    (0, ChangeBody::Finished(Box::new(order))),
                ]);
                TradeResult {
                    code: 10009,
                    order: request.order,
                    ..Default::default()
                }
            }
            other => panic!("unknown action {other}"),
        }
    }

    fn finish_order(&self, ticket: u64) -> OrderRecord {
        let mut state = self.state();
        let at = state
            .orders
            .iter()
            .position(|o| o.ticket == ticket)
            .unwrap();
        let order = state.orders.remove(at);
        state.history.orders.push(order.clone());
        order
    }

    /// A pending limit order is reached, as recorded once.
    pub fn trigger(&self, ticket: u64) {
        let order = self.finish_order(ticket);
        let body = ChangeBody::Order(Box::new(order.clone()));
        self.changes(vec![(1, body.clone())]);
        self.changes(vec![
            (2, body),
            (0, ChangeBody::Finished(Box::new(order.clone()))),
        ]);
        let entry = self.open(
            &TradeRequest {
                symbol: order.symbol.clone(),
                kind: order.kind % 2,
                volume: order.volume_start,
                price: order.price,
                stop_loss: order.stop_loss,
                take_profit: order.take_profit,
                comment: order.comment.clone(),
                ..Default::default()
            },
            ticket,
        );
        self.changes(vec![(0, entry.1)]);
    }

    fn deal(&self, request: &TradeRequest) -> TradeResult {
        let order_ticket = self.ticket();
        let order = OrderRecord {
            ticket: order_ticket,
            symbol: request.symbol.clone(),
            kind: request.kind,
            volume_start: request.volume,
            ..Default::default()
        };
        self.state().history.orders.push(order.clone());
        let body = ChangeBody::Order(Box::new(order.clone()));
        self.changes(vec![
            (0, body.clone()),
            (2, body),
            (0, ChangeBody::Finished(Box::new(order))),
        ]);
        let (deal, entry) = if request.position == 0 {
            self.open(request, order_ticket)
        } else {
            self.close(request, order_ticket)
        };
        let result = TradeResult {
            code: 10009,
            deal,
            order: order_ticket,
            volume: request.volume,
            price: request.price,
            comment: "done".into(),
        };
        // The change follows after the confirmation.
        let broker = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            broker.changes(vec![(0, entry)]);
        });
        result
    }

    fn deal_record(
        &self,
        request: &TradeRequest,
        order: u64,
        position: u64,
        entry: u32,
    ) -> DealRecord {
        DealRecord {
            ticket: self.ticket(),
            order,
            position,
            time: now(),
            symbol: request.symbol.clone(),
            kind: request.kind,
            entry,
            price: request.price,
            volume: request.volume,
            ..Default::default()
        }
    }

    fn open(&self, request: &TradeRequest, ticket: u64) -> (u64, ChangeBody) {
        let deal = self.deal_record(request, ticket, ticket, 0);
        let position = PositionRecord {
            ticket,
            time: now(),
            symbol: request.symbol.clone(),
            side: request.kind,
            open_price: request.price,
            current_price: request.price,
            stop_loss: request.stop_loss,
            take_profit: request.take_profit,
            volume: request.volume,
            comment: request.comment.clone(),
            ..Default::default()
        };
        let mut state = self.state();
        state.positions.push(position.clone());
        state.history.deals.push(deal.clone());
        (deal.ticket, dealt(deal, position, state.balance))
    }

    fn close(&self, request: &TradeRequest, order: u64) -> (u64, ChangeBody) {
        let deal = self.deal_record(request, order, request.position, 1);
        let mut state = self.state();
        state.balance += 1.5;
        state.history.deals.push(deal.clone());
        let at = state
            .positions
            .iter()
            .position(|p| p.ticket == request.position)
            .unwrap();
        state.positions[at].volume -= request.volume;
        state.positions[at].comment = request.comment.clone();
        let mut position = state.positions[at].clone();
        if position.volume == 0 {
            state.positions.remove(at);
            // Nothing but ticket and symbol is filled then.
            position = PositionRecord {
                ticket: position.ticket,
                symbol: position.symbol,
                ..Default::default()
            };
        }
        (deal.ticket, dealt(deal, position, state.balance))
    }

    async fn serve(
        self,
        login: usize,
        answers: mpsc::WeakSender<Vec<u8>>,
        mut packets: mpsc::UnboundedReceiver<Vec<u8>>,
    ) {
        let mut at_login = OpenList::default();
        let mut first = true;
        let mut mute = false;
        while let Some(packet) = packets.recv().await {
            let key = if first {
                connection_key()
            } else {
                session_key(login)
            };
            let frame = ClientFrame::open(&key, &packet).unwrap();
            let send = |command, body: Vec<u8>, key: &Key| {
                if let Some(answers) = answers.upgrade() {
                    let _ = answers.try_send(
                        ServerFrame {
                            command,
                            code: 0,
                            body,
                        }
                        .seal(key),
                    );
                }
            };
            self.state()
                .log
                .push((login, frame.command, frame.body.clone(), Instant::now()));
            mute |= frame.command == command::SUBSCRIBE_DEPTH && self.state().mute_on_depth;
            if mute {
                continue;
            }
            let answer = match frame.command {
                command::KEY_EXCHANGE => {
                    send(frame.command, key_answer(&session_key(login)), &key);
                    first = false;
                    continue;
                }
                command::LOGIN => {
                    let form = LoginForm::read(&frame.body).unwrap();
                    assert_eq!((form.account, form.server.as_str()), (ACCOUNT, SERVER));
                    let mut state = self.state();
                    if state.ignore_logins {
                        continue;
                    }
                    if state.drop_logins {
                        state.lines[login] = mpsc::channel(1).0;
                        break;
                    }
                    if form.password.as_str() != state.password {
                        drop(state);
                        send(99, vec![], &key);
                        continue;
                    }
                    at_login = OpenList {
                        positions: state.positions.clone(),
                        orders: vec![],
                    };
                    if state.hide_stops {
                        for position in &mut at_login.positions {
                            (position.stop_loss, position.take_profit) = (0.0, 0.0);
                        }
                    }
                    let code = state.login_code;
                    drop(state);
                    if let Some(answers) = answers.upgrade() {
                        let frame = ServerFrame {
                            command: command::LOGIN,
                            code,
                            body: vec![],
                        };
                        let _ = answers.try_send(frame.seal(&key));
                    }
                    continue;
                }
                command::ACCOUNT if self.state().hide_account => vec![],
                command::ACCOUNT => {
                    let state = self.state();
                    AccountRecord {
                        kind: 1,
                        balance: state.balance,
                        currency: "EUR".into(),
                        leverage: 30,
                        margin_mode: state.margin_mode,
                        ..Default::default()
                    }
                    .write()
                }
                command::SYMBOLS => Symbols::write(&self.state().symbols),
                command::OPEN_LIST => {
                    let hook = self.state().before_list.take();
                    if let Some(hook) = hook {
                        hook(&self);
                    }
                    let mut orders = self.state().orders.clone();
                    if self.state().hide_stops {
                        for order in &mut orders {
                            (order.stop_loss, order.take_profit) = (0.0, 0.0);
                        }
                    }
                    OpenList {
                        orders,
                        ..at_login.clone()
                    }
                    .write()
                }
                command::HISTORY => {
                    let mut state = self.state();
                    state.asked_history = HistoryQuestion::read(&frame.body);
                    let mut history = state.history.clone();
                    if state.contradict {
                        history.deals.push(DealRecord {
                            ticket: 1,
                            position: 1,
                            symbol: "EURUSD".into(),
                            volume: 1,
                            price: 1.0,
                            ..Default::default()
                        });
                    }
                    history.write()
                }
                command::HEARTBEAT => vec![],
                command::TERMS => {
                    let state = self.state();
                    let number = read_terms_question(&frame.body).unwrap()[0];
                    let symbol = state.symbols.iter().find(|s| s.number == number).unwrap();
                    write_terms(&[TermsRecord {
                        symbol: symbol.name.clone(),
                        ..state.terms.clone()
                    }])
                }
                command::BARS => {
                    let (wait, bars) = self.state().answer_bars.remove(0);
                    let (answers, key) = (answers.clone(), key.clone());
                    tokio::spawn(async move {
                        tokio::time::sleep(wait).await;
                        if let Some(answers) = answers.upgrade() {
                            let body = write_bars(&bars);
                            let frame = ServerFrame {
                                command: command::BARS,
                                code: 0,
                                body,
                            };
                            let _ = answers.try_send(frame.seal(&key));
                        }
                    });
                    continue;
                }
                command::TRADE => {
                    let request = TradeRequest::read(&frame.body).unwrap();
                    self.trade(login, &request);
                    continue;
                }
                _ => continue,
            };
            send(frame.command, answer, &key);
        }
        self.state().live -= 1;
    }

    fn trade(&self, login: usize, request: &TradeRequest) {
        let (manners, foreign) = {
            let state = self.state();
            (state.manners, state.foreign_first)
        };
        if foreign {
            let other = TradeRequest {
                number: request.number ^ 1,
                ..request.clone()
            };
            let result = TradeResult {
                code: 10013,
                order: 7,
                ..Default::default()
            };
            self.push(command::TRADE_RESULT, write_result(&other, &result));
        }
        let tell = |code| {
            let result = TradeResult {
                code,
                ..Default::default()
            };
            self.push(command::TRADE_RESULT, write_result(request, &result));
        };
        match manners {
            Manners::Normal => {
                self.push(command::TRADE, vec![0; 4]);
                tell(10002);
                let result = self.execute(request);
                self.push(command::TRADE_RESULT, write_result(request, &result));
            }
            Manners::HangUp => {
                self.state().lines[login] = mpsc::channel(1).0;
                self.execute(request);
            }
            Manners::Silent => {}
            Manners::Short(code) => self.push(command::TRADE, code.to_le_bytes().to_vec()),
            Manners::Verdict(code) => {
                self.push(command::TRADE, vec![]);
                tell(code);
            }
        }
    }
}

fn now() -> u32 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    since.as_secs() as u32
}

fn dealt(deal: DealRecord, position: PositionRecord, balance: f64) -> ChangeBody {
    let mut amounts = [0; AMOUNTS_SIZE];
    amounts[..8].copy_from_slice(&balance.to_le_bytes());
    ChangeBody::Deal {
        deal: Box::new(deal),
        position: Box::new(position),
        amounts,
    }
}

impl Dial for Broker {
    fn dial<'a>(&'a self, address: &'a Address) -> Dialing<'a> {
        Box::pin(async move {
            let mut state = self.state();
            state.dials.push(Instant::now());
            if state.unreachable {
                return Err(Error::ConnectionFailed("unreachable".into()));
            }
            if state.refuse_certificate {
                return Err(Error::CertificateRefused(Box::new(
                    lv_mt5::CertificateFacts {
                        address: address.to_string(),
                        fingerprint: String::new(),
                        subject: String::new(),
                        issuer: String::new(),
                        valid_until: String::new(),
                        trusted: false,
                        other_names: vec![],
                    },
                )));
            }
            let (outgoing, packets) = mpsc::unbounded_channel();
            let (answers, incoming) = mpsc::channel(4096);
            let login = state.lines.len();
            state.live += 1;
            state.most_live = state.most_live.max(state.live);
            tokio::spawn(self.clone().serve(login, answers.downgrade(), packets));
            // The only strong sender: replacing it breaks the connection.
            state.lines.push(answers);
            Ok(Link { outgoing, incoming })
        })
    }
}

/// Collects what the client reports.
#[derive(Clone, Default)]
pub struct Events(pub Arc<Mutex<Vec<Event>>>);

impl Events {
    pub fn all(&self) -> Vec<Event> {
        self.0.lock().unwrap().clone()
    }
    pub fn count(&self, wanted: impl Fn(&Event) -> bool) -> usize {
        self.all().iter().filter(|event| wanted(event)).count()
    }
    pub fn lost(&self) -> usize {
        self.count(|event| matches!(event, Event::Lost { .. }))
    }
}

#[derive(Default)]
pub struct Notes(pub Mutex<Vec<String>>);

impl Observer for Notes {
    fn login_answer(&self, command: u16, code: u8) {
        self.0
            .lock()
            .unwrap()
            .push(format!("login {command} {code}"));
    }
    fn unrequested(&self, command: u16, _: u8, body: &[u8]) {
        self.0
            .lock()
            .unwrap()
            .push(format!("unrequested {command} {}", body.len()));
    }
    fn first_list(&self, body: &[u8]) {
        self.0.lock().unwrap().push(format!("list {}", body.len()));
    }
    fn not_certain(&self, reason: &str) {
        self.0
            .lock()
            .unwrap()
            .push(format!("not certain: {reason}"));
    }
}

pub fn access(broker: &Broker, password: &str) -> Access {
    let place = Place::Fixed(Address::parse("192.0.2.1").unwrap());
    let password = Zeroizing::new(password.to_string());
    let decide = Arc::new(|_: &lv_mt5::CertificateFacts| true);
    let mut access = Access::new(SERVER, ACCOUNT, password, place, decide);
    access.connection_key = connection_key();
    access.dialer = Some(Arc::new(broker.clone()));
    access
}

pub async fn open(broker: &Broker) -> (Terminal, Events) {
    let events = Events::default();
    let sink = events.clone();
    let listener = Arc::new(move |event| sink.0.lock().unwrap().push(event));
    let terminal = Terminal::open(access(broker, PASSWORD), listener)
        .await
        .unwrap();
    (terminal, events)
}

/// Opens and brings a first price of EURUSD.
pub async fn open_with_price(broker: &Broker) -> (Terminal, Events) {
    let (terminal, events) = open(broker).await;
    terminal.follow(["EURUSD"]);
    settle().await;
    broker.quote(1, 120_010.0, 120_012.0);
    terminal.await_price("EURUSD").await.unwrap();
    (terminal, events)
}

/// Lets everything that is under way arrive.
pub async fn settle() {
    tokio::time::sleep(Duration::from_millis(20)).await;
}
