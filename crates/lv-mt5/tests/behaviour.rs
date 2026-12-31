//! Sequences against a small server in memory, with a paused clock.

mod support;

use std::sync::Arc;
use std::time::Duration;

use lv_mt5::model::*;
use lv_mt5::wire::{
    BarRecord, Change, ChangeBody, DealRecord, OrderRecord, PositionRecord, TradeRequest,
    TradeResult, command, write_changes, write_result,
};
use lv_mt5::{Error, Event, Terminal};
use support::*;
use tokio::time::{Instant, sleep, timeout};

fn market(side: Side, lots: f64) -> NewOrder {
    NewOrder {
        symbol: "EURUSD".into(),
        side,
        lots,
        price: OrderPrice::Market { deviation: None },
        stop_loss: None,
        take_profit: None,
        comment: "mine".into(),
    }
}

fn limit(price: f64) -> NewOrder {
    NewOrder {
        price: OrderPrice::Limit(price),
        stop_loss: Some(1.0),
        ..market(Side::Buy, 0.02)
    }
}

fn verdict(outcome: Outcome) -> Verdict {
    match outcome {
        Outcome::Verdict(verdict) => verdict,
        Outcome::Unknown { reason } => panic!("unknown: {reason}"),
    }
}

async fn only_position(terminal: &Terminal) -> Position {
    let mut positions = terminal.holdings().await.unwrap().positions;
    assert_eq!(positions.len(), 1);
    positions.remove(0)
}

#[tokio::test(start_paused = true)]
async fn loads_everything_in_order() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    let order: Vec<u16> = broker.state().log.iter().map(|entry| entry.1).collect();
    let loaded: Vec<u16> = order
        .into_iter()
        .filter(|c| *c != command::HEARTBEAT)
        .collect();
    assert_eq!(loaded, [0, 28, 3, 34, 4]);
    let account = terminal.account().unwrap();
    assert_eq!(
        (account.kind, account.margin_mode),
        (AccountKind::Demo, MarginMode::Hedging)
    );
    assert!(account.trading_allowed);
    assert_eq!(terminal.instruments().len(), 2);
    assert_eq!(terminal.instrument("GBPUSD").unwrap().number, 2);
    assert!(terminal.online());
    assert_eq!(terminal.server_name(), SERVER);
    assert!(terminal.same_login(&terminal.clone()));
}

#[tokio::test(start_paused = true)]
async fn own_trades_need_no_new_login() {
    let broker = Broker::new();
    let (terminal, events) = open_with_price(&broker).await;
    let bought = verdict(terminal.submit(&market(Side::Buy, 0.03)).await.unwrap());
    assert!(bought.is_success());
    assert_eq!((bought.lots, bought.price), (Some(0.03), Some(1.20012)));
    let position = only_position(&terminal).await;
    assert_eq!(Some(position.ticket), bought.ticket);
    // The bid is the current price of a buy.
    assert_eq!(
        (position.lots, position.current_price),
        (0.03, Some(1.2001))
    );

    assert!(
        verdict(
            terminal
                .close_out(&position, Some(0.01), None)
                .await
                .unwrap()
        )
        .is_success()
    );
    let position = only_position(&terminal).await;
    assert_eq!((position.lots, position.comment.as_str()), (0.02, "mine"));
    assert_eq!(terminal.account().unwrap().balance, Some(1001.5));

    let done = terminal
        .set_stops(&position, Some(1.05), Some(1.07), None)
        .await
        .unwrap();
    assert!(verdict(done).is_success());
    let position = only_position(&terminal).await;
    assert_eq!(
        (position.stop_loss, position.take_profit),
        (Stop::At(1.05), Stop::At(1.07))
    );

    assert!(verdict(terminal.close_out(&position, None, None).await.unwrap()).is_success());
    assert_eq!(terminal.holdings().await.unwrap(), Holdings::default());
    assert_eq!((broker.logins(), events.lost()), (1, 0));

    let deals = terminal.deals(0, i64::from(u32::MAX)).await.unwrap();
    assert_eq!(deals.len(), 3);
    assert_eq!((deals[2].entry, deals[2].lots), (DealEntry::Closes, 0.02));

    let sent = broker.requests();
    assert_eq!(
        sent.iter().map(|r| r.action).collect::<Vec<_>>(),
        [3, 3, 6, 3]
    );
    assert_eq!(
        sent.iter().map(|r| r.purpose).collect::<Vec<_>>(),
        [2, 3, 0, 3]
    );
    assert_eq!(
        (sent[1].kind, sent[1].price, sent[1].comment.as_str()),
        (1, 1.2001, "mine")
    );
    assert_eq!(
        (sent[0].filling, sent[0].deviation, sent[0].digits),
        (1, 30, 5)
    );
    assert!(sent.iter().all(|r| r.number != 0));
}

/// Requests as another program sends them.
fn foreign(broker: &Broker, request: TradeRequest) -> TradeResult {
    let request = TradeRequest {
        number: 77,
        symbol: "EURUSD".into(),
        digits: 5,
        ..request
    };
    let result = broker.execute(&request);
    broker.push(command::TRADE_RESULT, write_result(&request, &result));
    result
}

#[tokio::test(start_paused = true)]
async fn trades_of_another_program() {
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    let open = TradeRequest {
        action: 3,
        volume: 3_000_000,
        price: 1.1,
        comment: "theirs".into(),
        ..Default::default()
    };
    let ticket = foreign(&broker, open.clone()).order;
    assert_eq!(only_position(&terminal).await.lots, 0.03);

    // It closes a part without repeating the comment.
    let part = TradeRequest {
        kind: 1,
        position: ticket,
        volume: 1_000_000,
        comment: "".into(),
        ..open
    };
    foreign(&broker, part.clone());
    let position = only_position(&terminal).await;
    assert_eq!((position.lots, position.comment.as_str()), (0.02, "theirs"));

    foreign(
        &broker,
        TradeRequest {
            action: 6,
            position: ticket,
            stop_loss: 1.05,
            ..part.clone()
        },
    );
    assert_eq!(only_position(&terminal).await.stop_loss, Stop::At(1.05));

    foreign(
        &broker,
        TradeRequest {
            volume: 2_000_000,
            ..part
        },
    );
    assert_eq!(terminal.holdings().await.unwrap().positions, []);
    assert_eq!((broker.logins(), events.lost()), (1, 0));
    assert!(events.count(|event| *event == Event::AccountChanged) > 0);
}

#[tokio::test(start_paused = true)]
async fn life_of_a_pending_order() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    // No price is needed for a pending order.
    let placed = verdict(terminal.submit(&limit(1.05)).await.unwrap());
    assert!(placed.is_success() && placed.deal.is_none() && placed.price.is_none());
    let mut order = terminal.holdings().await.unwrap().orders.remove(0);
    assert_eq!(
        (order.price, order.stop_loss, order.lots_start),
        (1.05, Stop::At(1.0), 0.02)
    );
    assert_eq!(
        (broker.requests()[0].action, broker.requests()[0].filling),
        (5, 2)
    );

    order.price = 1.04;
    assert!(verdict(terminal.revise(&order).await.unwrap()).is_success());
    let order = terminal.holdings().await.unwrap().orders.remove(0);
    assert_eq!((order.price, order.stop_loss), (1.04, Stop::At(1.0)));
    let sent = broker.requests().pop().unwrap();
    assert_eq!(
        (sent.action, sent.order, sent.volume, sent.stop_loss),
        (7, order.ticket, 2_000_000, 1.0)
    );

    assert!(verdict(terminal.withdraw(&order).await.unwrap()).is_success());
    assert_eq!(terminal.holdings().await.unwrap().orders, []);
    assert_eq!(broker.requests().pop().unwrap().action, 8);
    let gone = terminal.withdraw(&order).await;
    assert!(matches!(gone, Err(Error::InvalidInput(_))));

    let ticket = verdict(terminal.submit(&limit(1.03)).await.unwrap())
        .ticket
        .unwrap();
    settle().await;
    broker.trigger(ticket);
    let holdings = terminal.holdings().await.unwrap();
    assert_eq!(holdings.orders, []);
    assert_eq!(
        (
            holdings.positions[0].ticket,
            holdings.positions[0].stop_loss
        ),
        (ticket, Stop::At(1.0))
    );
    assert_eq!(broker.logins(), 1);
}

#[tokio::test(start_paused = true)]
async fn lost_change_is_cleared_up_by_a_new_login() {
    let broker = Broker::new();
    let (terminal, events) = open_with_price(&broker).await;
    // The first message is about the order, the second one about the deal.
    broker.state().lose_changes = 2;
    assert!(verdict(terminal.submit(&market(Side::Buy, 0.03)).await.unwrap()).is_success());
    assert!(matches!(terminal.holdings_now(), Err(Error::NotCertain(_))));

    let many: Vec<_> = (0..20)
        .map(|_| {
            let terminal = terminal.clone();
            tokio::spawn(async move { terminal.holdings().await })
        })
        .collect();
    for one in many {
        assert_eq!(one.await.unwrap().unwrap().positions.len(), 1);
    }
    assert_eq!((broker.logins(), events.lost()), (2, 0));
    assert_eq!(broker.state().most_live, 1);
    assert_eq!(events.count(|event| *event == Event::Back), 0);
    // Quotes and candles of the gap have to be loaded again.
    assert_eq!(events.count(|event| *event == Event::Replaced), 1);
}

#[tokio::test(start_paused = true)]
async fn cut_change_is_cleared_up_by_a_new_login() {
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    broker.state().cut_changes = 1;
    foreign(
        &broker,
        TradeRequest {
            action: 5,
            kind: 2,
            volume: 5,
            price: 1.05,
            ..Default::default()
        },
    );
    settle().await;
    assert!(matches!(terminal.holdings_now(), Err(Error::NotCertain(_))));
    assert_eq!(terminal.holdings().await.unwrap().orders.len(), 1);
    assert_eq!((broker.logins(), events.lost()), (2, 0));
}

#[tokio::test(start_paused = true)]
async fn silent_trade_of_another_program_is_noticed() {
    // Neither a change nor a result tells about it.
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    broker.state().lose_changes = 2;
    broker.execute(&TradeRequest {
        action: 3,
        symbol: "EURUSD".into(),
        volume: 5,
        price: 1.1,
        ..Default::default()
    });
    settle().await;
    assert_eq!(terminal.holdings_now().unwrap().positions, []);
    assert_eq!(only_position(&terminal).await.open_price, 1.1);
    assert_eq!(broker.logins(), 2);
}

#[tokio::test(start_paused = true)]
async fn lasting_contradiction_is_never_certain() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    broker.state().contradict = true;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20 * 60) {
        assert!(matches!(
            terminal.holdings().await,
            Err(Error::NotCertain(_))
        ));
        sleep(Duration::from_secs(1)).await;
    }
    let logins: Vec<u64> = {
        let state = broker.state();
        let logins = state.log.iter().filter(|entry| entry.1 == command::LOGIN);
        logins
            .map(|entry| (entry.3 - start).as_secs())
            .skip(1)
            .collect()
    };
    // At once, then after 1, 2, 4 and 8 minutes.
    let pauses: Vec<u64> = logins.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!((60..70).contains(&pauses[0]), "{pauses:?}");
    assert!((120..130).contains(&pauses[1]), "{pauses:?}");
    assert!((240..250).contains(&pauses[2]), "{pauses:?}");
    assert!((480..490).contains(&pauses[3]), "{pauses:?}");
    broker.state().contradict = false;
    assert!(terminal.holdings().await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn change_between_login_and_list() {
    let broker = Broker::new();
    broker.state().before_list = Some(Box::new(|broker: &Broker| {
        broker.execute(&TradeRequest {
            action: 5,
            kind: 2,
            symbol: "EURUSD".into(),
            volume: 5,
            price: 1.05,
            ..Default::default()
        });
        let order = broker.state().orders[0].ticket;
        broker.trigger(order);
    }));
    let (terminal, _) = open(&broker).await;
    assert_eq!(terminal.holdings_now().unwrap().positions.len(), 1);
    assert_eq!(terminal.holdings_now().unwrap().orders, []);
    assert_eq!(terminal.holdings().await.unwrap().positions.len(), 1);
    assert_eq!(broker.logins(), 1);
}

#[tokio::test(start_paused = true)]
async fn break_right_after_sending() {
    let broker = Broker::new();
    let (terminal, events) = open_with_price(&broker).await;
    broker.state().manners = Manners::HangUp;
    let outcome = terminal.submit(&market(Side::Buy, 0.03)).await.unwrap();
    assert!(matches!(outcome, Outcome::Unknown { .. }));
    broker.state().manners = Manners::Normal;
    assert_eq!(only_position(&terminal).await.lots, 0.03);
    assert_eq!((broker.requests().len(), broker.logins()), (1, 2));
    assert_eq!((events.lost(), events.count(|e| *e == Event::Back)), (1, 1));
    // All prices are unknown again after a new login.
    assert_eq!(terminal.price("EURUSD"), None);
}

#[tokio::test(start_paused = true)]
async fn no_result_at_all() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    broker.state().manners = Manners::Silent;
    let start = Instant::now();
    let outcome = terminal.submit(&market(Side::Buy, 0.03)).await.unwrap();
    assert!(matches!(outcome, Outcome::Unknown { .. }));
    assert_eq!(start.elapsed().as_secs(), 15);
    assert!(matches!(terminal.holdings_now(), Err(Error::NotCertain(_))));
    assert_eq!(terminal.holdings().await.unwrap().positions, []);
    assert_eq!(broker.requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn only_the_short_answer() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    broker.state().manners = Manners::Short(10009);
    let start = Instant::now();
    let result = verdict(terminal.submit(&market(Side::Buy, 0.03)).await.unwrap());
    assert_eq!(
        (result.code, result.ticket, result.price),
        (10009, None, None)
    );
    assert_eq!(start.elapsed().as_secs(), 3);

    broker.state().manners = Manners::Short(10019);
    broker.quote(1, 120_010.0, 120_012.0);
    let start = Instant::now();
    let result = verdict(terminal.submit(&market(Side::Buy, 0.03)).await.unwrap());
    assert!(result.is_refusal() && start.elapsed() < Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn refusals_and_unclear_codes() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    broker.state().manners = Manners::Verdict(10004);
    assert!(verdict(terminal.submit(&market(Side::Buy, 0.03)).await.unwrap()).is_refusal());
    assert_eq!(terminal.holdings_now().unwrap().positions, []);
    // A new price is not a reason to try again.
    assert_eq!(broker.requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn answers_that_say_neither_yes_nor_no() {
    for code in [0, 10011, 10012, 10031, 12345] {
        let broker = Broker::new();
        let (terminal, _) = open_with_price(&broker).await;
        broker.state().manners = Manners::Verdict(code);
        let outcome = terminal.submit(&market(Side::Buy, 0.03)).await.unwrap();
        let Outcome::Unknown { reason } = outcome else {
            panic!("{outcome:?}")
        };
        assert!(reason.contains(&format!("code {code},")), "{reason}");
        assert!(matches!(terminal.holdings_now(), Err(Error::NotCertain(_))));
        assert_eq!(terminal.holdings().await.unwrap().positions, []);
        assert_eq!(broker.requests().len(), 1);
    }
    // The same if only the short answer comes.
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    broker.state().manners = Manners::Short(10031);
    let outcome = terminal.submit(&market(Side::Buy, 0.03)).await.unwrap();
    assert!(matches!(outcome, Outcome::Unknown { reason } if reason.contains("10031")));
}

#[tokio::test(start_paused = true)]
async fn result_of_another_program_comes_first() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    broker.state().foreign_first = true;
    let result = verdict(terminal.submit(&market(Side::Buy, 0.03)).await.unwrap());
    assert_eq!(result.code, 10009);
}

fn bar(time: i32) -> BarRecord {
    BarRecord {
        time,
        open: 1.0,
        high: 1.0,
        low: 1.0,
        close: 1.0,
        volume: 1,
    }
}

#[tokio::test(start_paused = true)]
async fn giving_up_does_not_mix_up_answers() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    let short = Duration::from_secs(5);
    broker.state().answer_bars = vec![
        (short, vec![bar(60)]),
        (Duration::ZERO, vec![bar(120), bar(60), bar(120), bar(999)]),
    ];
    let gave_up = timeout(
        Duration::from_secs(1),
        terminal.bars("EURUSD", Timeframe::M1, 0, 200),
    );
    assert!(gave_up.await.is_err());
    let bars = terminal
        .bars("EURUSD", Timeframe::M1, 100, 200)
        .await
        .unwrap();
    assert_eq!(bars.iter().map(|bar| bar.time).collect::<Vec<_>>(), [120]);
    // The second question waited for the answer to the first one.
    let state = broker.state();
    let asked: Vec<_> = state.log.iter().filter(|e| e.1 == command::BARS).collect();
    assert!(asked[1].3 - asked[0].3 >= short);
}

#[tokio::test(start_paused = true)]
async fn late_answer_is_not_the_next_one() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    broker.state().answer_bars = vec![
        (Duration::from_secs(47), vec![bar(60)]),
        (Duration::ZERO, vec![bar(120)]),
    ];
    let first = terminal.bars("EURUSD", Timeframe::M1, 0, 200).await;
    assert_eq!(first, Err(Error::NoAnswer));
    let second = terminal
        .bars("EURUSD", Timeframe::M1, 0, 200)
        .await
        .unwrap();
    assert_eq!(second[0].time, 120);
}

#[tokio::test(start_paused = true)]
async fn giving_up_an_order() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    terminal.terms("EURUSD").await.unwrap();
    broker.state().manners = Manners::Silent;
    // It is sent and then nobody waits for it any more.
    assert!(
        timeout(
            Duration::from_secs(1),
            terminal.submit(&market(Side::Buy, 0.03))
        )
        .await
        .is_err()
    );
    assert_eq!(broker.requests().len(), 1);
    // The next one has to wait too long.
    let start = Instant::now();
    assert_eq!(
        terminal.submit(&market(Side::Buy, 0.03)).await,
        Err(Error::Busy)
    );
    assert_eq!(start.elapsed().as_secs(), 3);
    // Given up while waiting for its turn: never sent.
    assert!(
        timeout(
            Duration::from_secs(1),
            terminal.submit(&market(Side::Buy, 0.03))
        )
        .await
        .is_err()
    );
    sleep(Duration::from_secs(30)).await;
    assert_eq!(broker.requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn closing_waits_for_its_turn() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    terminal.submit(&market(Side::Buy, 0.03)).await.unwrap();
    let position = only_position(&terminal).await;
    broker.state().manners = Manners::Silent;
    let slow = terminal.clone();
    let slow = tokio::spawn(async move { slow.submit(&limit(1.0)).await });
    settle().await;
    let closing = terminal.clone();
    let closing = tokio::spawn(async move { closing.close_out(&position, None, None).await });
    sleep(Duration::from_secs(5)).await;
    broker.state().manners = Manners::Normal;
    assert!(matches!(slow.await.unwrap(), Ok(Outcome::Unknown { .. })));
    broker.quote(1, 120_010.0, 120_012.0);
    assert!(verdict(closing.await.unwrap().unwrap()).is_success());
}

#[tokio::test(start_paused = true)]
async fn wrong_password_is_final() {
    let broker = Broker::new();
    let result = Terminal::open(access(&broker, "wrong password"), Arc::new(|_| {})).await;
    let error = result.err().unwrap();
    assert_eq!(error, Error::LoginRefused);
    for text in [
        error.to_string(),
        format!("{error:?}"),
        format!("{:?}", access(&broker, "secret")),
    ] {
        assert!(!text.contains("wrong password") && !text.contains("secret"));
        assert!(!text.contains(&ACCOUNT.to_string()));
    }
    sleep(Duration::from_secs(300)).await;
    assert_eq!(broker.logins(), 1);
}

#[tokio::test(start_paused = true)]
async fn password_changed_during_a_break() {
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    broker.state().password = "new".into();
    broker.hang_up();
    assert_eq!(terminal.holdings().await, Err(Error::LoginRefused));
    sleep(Duration::from_secs(300)).await;
    assert_eq!(broker.logins(), 2);
    assert_eq!(
        events.all().pop(),
        Some(Event::GaveUp {
            reason: Error::LoginRefused
        })
    );
}

#[tokio::test(start_paused = true)]
async fn history_reaches_back_before_the_login() {
    const DAY: u32 = 86_400;
    let unix = || {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        since.unwrap().as_secs() as u32
    };
    let broker = Broker::new();
    let before = unix();
    let (terminal, _) = open(&broker).await;
    let after = unix();
    // Time goes on, but the start of the question stays at the login.
    std::thread::sleep(Duration::from_millis(2100));
    terminal.holdings().await.unwrap();
    let asked = broker.state().asked_history.clone().unwrap();
    assert!((before - 2 * DAY..=after - 2 * DAY).contains(&asked.from));
    assert!(asked.to >= after + DAY);
}

#[tokio::test(start_paused = true)]
async fn changed_certificate_ends_the_client() {
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    broker.state().refuse_certificate = true;
    broker.hang_up();
    sleep(Duration::from_secs(60)).await;
    assert!(matches!(
        terminal.holdings_now(),
        Err(Error::CertificateRefused(_))
    ));
    assert!(matches!(events.all().pop(), Some(Event::GaveUp { .. })));
    assert_eq!((broker.logins(), broker.state().dials.len()), (1, 2));
}

#[tokio::test(start_paused = true)]
async fn half_a_quote() {
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    terminal.follow(["EURUSD", "NOTHING"]);
    settle().await;
    let list = broker
        .state()
        .log
        .iter()
        .rfind(|e| e.1 == command::SUBSCRIBE_QUOTES)
        .unwrap()
        .2
        .clone();
    assert_eq!(list, [1, 0, 0, 0, 1, 0, 0, 0]);

    broker.quote(1, 120_010.0, 0.0);
    settle().await;
    let quote = terminal.price("EURUSD").unwrap();
    assert_eq!((quote.bid, quote.ask), (Some(1.2001), None));
    // An order without a price is not sent.
    let start = Instant::now();
    let result = terminal.submit(&market(Side::Buy, 0.03)).await;
    assert_eq!(result, Err(Error::NoPrice("EURUSD".into())));
    assert_eq!(start.elapsed().as_secs(), 2);
    assert_eq!(broker.requests(), []);

    broker.quote(1, 0.0, 120_013.0);
    settle().await;
    let quote = terminal.price("EURUSD").unwrap();
    assert_eq!((quote.bid, quote.ask), (Some(1.2001), Some(1.20013)));
    assert_eq!(events.count(|event| matches!(event, Event::Quote(_))), 2);

    // An old price does not count either.
    sleep(Duration::from_secs(61)).await;
    let result = terminal.submit(&market(Side::Buy, 0.03)).await;
    assert_eq!(result, Err(Error::NoPrice("EURUSD".into())));
}

#[tokio::test(start_paused = true)]
async fn quotes_of_positions_come_without_reports() {
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    foreign(
        &broker,
        TradeRequest {
            action: 3,
            volume: 5,
            price: 1.1,
            ..Default::default()
        },
    );
    settle().await;
    broker.quote(1, 111_000.0, 111_001.0);
    settle().await;
    assert_eq!(
        terminal.holdings_now().unwrap().positions[0].current_price,
        Some(1.11)
    );
    let quotes = || events.count(|event| matches!(event, Event::Quote(_)));
    assert_eq!(quotes(), 0);
    // The latest one is reported as soon as somebody wants it, and only once.
    terminal.follow(["GBPUSD", "EURUSD"]);
    terminal.follow(["EURUSD"]);
    settle().await;
    assert_eq!(quotes(), 1);
    // Not if it is old.
    terminal.follow([""; 0]);
    sleep(Duration::from_secs(61)).await;
    terminal.follow(["EURUSD"]);
    settle().await;
    assert_eq!(quotes(), 1);
}

#[tokio::test(start_paused = true)]
async fn execution_decides_about_action_and_filling() {
    // execution, allowed fillings, wanted action and filling
    let cases = [
        (2, 3, Some((3, 1))),
        (2, 1, Some((3, 0))),
        (2, 0, Some((3, 2))),
        (3, 2, Some((4, 1))),
        (1, 2, Some((2, 0))),
        (0, 3, None),
        (9, 3, None),
    ];
    for (execution, fillings, want) in cases {
        let broker = Broker::new();
        {
            let mut state = broker.state();
            state.terms.execution = execution;
            state.terms.fillings = fillings;
            state.terms.instant_volume = 5_000_000;
        }
        let (terminal, _) = open_with_price(&broker).await;
        let result = terminal.submit(&market(Side::Buy, 0.05)).await;
        let sent = broker.requests().first().map(|r| (r.action, r.filling));
        assert_eq!(sent, want);
        assert_eq!(result.is_ok(), want.is_some());
        if want.is_none() || execution == 1 {
            let larger = terminal.submit(&market(Side::Buy, 0.06)).await;
            assert!(matches!(larger, Err(Error::NotTradable(_))), "{larger:?}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn invalid_orders_are_not_sent() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    let good = market(Side::Buy, 0.03);
    let bad = [
        NewOrder {
            lots: 0.0,
            ..good.clone()
        },
        NewOrder {
            lots: f64::NAN,
            ..good.clone()
        },
        NewOrder {
            stop_loss: Some(-1.0),
            ..good.clone()
        },
        NewOrder {
            take_profit: Some(f64::INFINITY),
            ..good.clone()
        },
        NewOrder {
            price: OrderPrice::Limit(0.0),
            ..good.clone()
        },
        NewOrder {
            price: OrderPrice::StopLimit {
                stop: 1.0,
                limit: 0.0,
            },
            ..good.clone()
        },
    ];
    for order in bad {
        let result = terminal.submit(&order).await;
        assert!(matches!(result, Err(Error::InvalidInput(_))), "{order:?}");
    }
    let result = terminal
        .submit(&NewOrder {
            symbol: "NOTHING".into(),
            ..good.clone()
        })
        .await;
    assert_eq!(result, Err(Error::UnknownSymbol("NOTHING".into())));

    terminal.submit(&good).await.unwrap();
    let position = only_position(&terminal).await;
    let too_much = terminal.close_out(&position, Some(0.04), None).await;
    assert!(matches!(too_much, Err(Error::InvalidInput(_))));
    terminal.close_out(&position, None, None).await.unwrap();
    terminal.holdings().await.unwrap();
    let again = terminal.close_out(&position, None, None).await;
    assert!(matches!(again, Err(Error::InvalidInput(_))));
    assert_eq!(broker.requests().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn unknown_values_of_a_pending_order_stop_a_change() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    terminal.submit(&limit(1.05)).await.unwrap();
    let order = terminal.holdings().await.unwrap().orders.remove(0);
    for bad in [
        PendingOrder {
            stop_loss: Stop::Unknown,
            ..order.clone()
        },
        PendingOrder {
            take_profit: Stop::Missing,
            ..order.clone()
        },
        PendingOrder {
            validity: Validity::Unknown,
            ..order.clone()
        },
        PendingOrder {
            kind: PendingKind::BuyStopLimit,
            limit_price: None,
            ..order.clone()
        },
    ] {
        assert!(matches!(
            terminal.revise(&bad).await,
            Err(Error::InvalidInput(_))
        ));
    }
    assert_eq!(broker.requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn last_check_sees_the_positions_and_can_stop() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    terminal.submit(&market(Side::Buy, 0.03)).await.unwrap();
    let position = only_position(&terminal).await;
    let stop = |holdings: &Holdings| Err(format!("{} open", holdings.positions.len()));
    let result = terminal
        .set_stops(&position, Some(1.0), None, Some(Box::new(stop)))
        .await;
    assert_eq!(result, Err(Error::Stopped("1 open".into())));
    let result = terminal
        .submit_checked(&market(Side::Buy, 0.01), Some(Box::new(|_| panic!())))
        .await;
    assert!(matches!(result, Err(Error::Stopped(_))));
    assert_eq!(broker.requests().len(), 1);
    let result = terminal
        .set_stops(&position, Some(1.0), None, Some(Box::new(|_| Ok(()))))
        .await;
    assert!(verdict(result.unwrap()).is_success());
}

#[tokio::test(start_paused = true)]
async fn orders_do_not_wait_for_a_broken_connection() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    broker.state().unreachable = true;
    broker.hang_up();
    settle().await;
    let start = Instant::now();
    let result = terminal.submit(&market(Side::Buy, 0.03)).await;
    assert!(matches!(result, Err(Error::ConnectionFailed(_))));
    assert_eq!(start.elapsed(), Duration::ZERO);
    assert!(!terminal.online());
    // Reading waits.
    let reading = terminal.clone();
    let reading = tokio::spawn(async move { reading.refresh_account().await });
    sleep(Duration::from_secs(10)).await;
    broker.state().unreachable = false;
    assert_eq!(reading.await.unwrap().unwrap().balance, Some(1000.0));
    assert_eq!(broker.requests(), []);
}

#[tokio::test(start_paused = true)]
async fn reconnects_with_growing_pauses() {
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    terminal.follow(["EURUSD"]);
    sleep(Duration::from_secs(40)).await;
    broker.state().unreachable = true;
    broker.state().dials.clear();
    broker.hang_up();
    sleep(Duration::from_secs(150)).await;
    let pauses: Vec<u64> = {
        let state = broker.state();
        state
            .dials
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).as_secs())
            .collect()
    };
    assert_eq!(pauses[..7], [1, 2, 4, 8, 16, 30, 30]);
    // A subscription that is changed meanwhile counts afterwards.
    terminal.follow(["GBPUSD"]);
    broker.state().unreachable = false;
    sleep(Duration::from_secs(31)).await;
    let last = broker
        .state()
        .log
        .iter()
        .rfind(|e| e.1 == command::SUBSCRIBE_QUOTES)
        .unwrap()
        .2
        .clone();
    assert_eq!(last, [1, 0, 0, 0, 2, 0, 0, 0]);
    assert_eq!((events.lost(), events.count(|e| *e == Event::Back)), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn heartbeat_and_silence() {
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    sleep(Duration::from_secs(60)).await;
    assert!((20..=22).contains(&broker.count(command::HEARTBEAT)));
    assert_eq!(terminal.response_time(), Some(Duration::ZERO));
    assert_eq!(events.lost(), 0);
}

#[tokio::test(start_paused = true)]
async fn closing_ends_everything() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    broker.state().manners = Manners::Silent;
    broker.state().answer_bars = vec![(Duration::from_secs(40), vec![])];
    let (a, b, c) = (terminal.clone(), terminal.clone(), terminal.clone());
    let order = tokio::spawn(async move { a.submit(&market(Side::Buy, 0.03)).await });
    let bars = tokio::spawn(async move { b.bars("EURUSD", Timeframe::M1, 0, 1).await });
    let price = tokio::spawn(async move { c.await_price("GBPUSD").await });
    settle().await;
    terminal.close();
    assert!(matches!(order.await.unwrap(), Ok(Outcome::Unknown { .. })));
    assert_eq!(bars.await.unwrap(), Err(Error::Closed));
    assert_eq!(price.await.unwrap(), Err(Error::Closed));
    assert_eq!(
        terminal.submit(&market(Side::Buy, 0.03)).await,
        Err(Error::Closed)
    );
    sleep(Duration::from_secs(60)).await;
    assert_eq!((broker.logins(), broker.state().live), (1, 0));

    let (terminal, _) = open(&broker).await;
    drop(terminal);
    sleep(Duration::from_secs(60)).await;
    assert_eq!((broker.logins(), broker.state().live), (2, 0));
}

#[tokio::test(start_paused = true)]
async fn deliberate_break() {
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    terminal.reconnect();
    settle().await;
    assert!(terminal.online());
    assert_eq!((broker.logins(), broker.state().most_live), (2, 1));
    assert_eq!(events.count(|event| *event == Event::Back), 1);
}

#[tokio::test(start_paused = true)]
async fn hidden_stops_are_missing_after_a_break() {
    let broker = Broker::new();
    let (terminal, _) = open_with_price(&broker).await;
    let order = NewOrder {
        stop_loss: Some(1.05),
        ..market(Side::Buy, 0.03)
    };
    terminal.submit(&order).await.unwrap();
    assert_eq!(only_position(&terminal).await.stop_loss, Stop::At(1.05));
    broker.state().hide_stops = true;
    terminal.reconnect();
    settle().await;
    assert_eq!(only_position(&terminal).await.stop_loss, Stop::Missing);
}

#[tokio::test(start_paused = true)]
async fn hidden_stops_of_a_pending_order() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    terminal.submit(&limit(1.05)).await.unwrap();
    terminal.holdings().await.unwrap();
    broker.state().hide_stops = true;
    // They stay missing at the login after the next one, too.
    for _ in 0..2 {
        terminal.reconnect();
        settle().await;
        let order = terminal.holdings().await.unwrap().orders.remove(0);
        assert_eq!(
            (order.stop_loss, order.take_profit),
            (Stop::Missing, Stop::None)
        );
    }
    let order = terminal.holdings_now().unwrap().orders.remove(0);
    // Neither the unknown stop nor "none" can be sent.
    for stop_loss in [Stop::Missing, Stop::None] {
        let change = PendingOrder {
            stop_loss,
            price: 1.04,
            ..order.clone()
        };
        let result = terminal.revise(&change).await;
        assert!(matches!(result, Err(Error::InvalidInput(_))));
    }
    assert_eq!(broker.requests().len(), 1);
    // A named price can.
    let change = PendingOrder {
        stop_loss: Stop::At(0.99),
        price: 1.04,
        ..order
    };
    assert!(verdict(terminal.revise(&change).await.unwrap()).is_success());
    assert_eq!(broker.requests()[1].stop_loss, 0.99);
    let order = terminal.holdings_now().unwrap().orders.remove(0);
    assert_eq!((order.price, order.stop_loss), (1.04, Stop::At(0.99)));
}

#[tokio::test(start_paused = true)]
async fn no_stop_on_purpose() {
    for hidden in [f64::NAN, -1.0] {
        let broker = Broker::new();
        let (terminal, _) = open(&broker).await;
        terminal.submit(&limit(1.05)).await.unwrap();
        settle().await;
        {
            // The server shows both stops unreadable from now on.
            let mut state = broker.state();
            (state.orders[0].stop_loss, state.orders[0].take_profit) = (hidden, hidden);
        }
        terminal.reconnect();
        settle().await;
        let order = terminal.holdings_now().unwrap().orders.remove(0);
        assert_eq!(
            (order.stop_loss, order.take_profit),
            (Stop::Unknown, Stop::Unknown)
        );
        let named = PendingOrder {
            price: 1.04,
            stop_loss: Stop::At(1.0),
            ..order.clone()
        };
        // Not named: refused either way.
        for result in [
            terminal.revise(&named).await,
            terminal.revise_exactly(&named).await,
        ] {
            assert!(matches!(result, Err(Error::InvalidInput(_))));
        }
        let none = PendingOrder {
            take_profit: Stop::None,
            ..named
        };
        let result = terminal.revise(&none).await;
        assert!(matches!(result, Err(Error::InvalidInput(_))));
        // Also while something unreadable makes everything uncertain.
        broker.push_raw(vec![1]);
        settle().await;
        assert!(matches!(terminal.holdings_now(), Err(Error::NotCertain(_))));
        let result = terminal.revise(&none).await;
        assert!(matches!(result, Err(Error::InvalidInput(_))));
        assert!(terminal.holdings().await.is_ok());
        assert_eq!(broker.requests().len(), 1);

        assert!(verdict(terminal.revise_exactly(&none).await.unwrap()).is_success());
        let sent = broker.requests().pop().unwrap();
        assert_eq!(
            (sent.action, sent.price, sent.stop_loss, sent.take_profit),
            (7, 1.04, 1.0, 0.0)
        );
        let order = terminal.holdings_now().unwrap().orders.remove(0);
        assert_eq!(
            (order.price, order.stop_loss, order.take_profit),
            (1.04, Stop::At(1.0), Stop::None)
        );
        // An existing stop loss can be taken away the same way.
        let bare = PendingOrder {
            stop_loss: Stop::None,
            ..order
        };
        assert!(verdict(terminal.revise_exactly(&bare).await.unwrap()).is_success());
        assert_eq!(broker.requests().pop().unwrap().stop_loss, 0.0);
    }
}

#[tokio::test(start_paused = true)]
async fn unknown_operations_are_no_changes() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    terminal.submit(&limit(1.05)).await.unwrap();
    let before = terminal.holdings().await.unwrap();
    let record = OrderRecord {
        price: 1.01,
        ..broker.state().orders[0].clone()
    };
    for operation in [3, 4, u32::MAX] {
        let change = Change {
            number: 1_000_000,
            operation,
            body: ChangeBody::Order(Box::new(record.clone())),
        };
        broker.push(command::CHANGES, write_changes(&[change]));
        settle().await;
        assert!(matches!(terminal.holdings_now(), Err(Error::NotCertain(_))));
        assert_eq!(terminal.holdings().await.unwrap(), before);
    }
    assert_eq!(broker.logins(), 1);
}

#[tokio::test(start_paused = true)]
async fn longest_pause_can_be_set() {
    let broker = Broker::new();
    let mut access = access(&broker, PASSWORD);
    assert_eq!(access.longest_pause, Duration::from_secs(30));
    access.longest_pause = Duration::from_millis(20);
    let _terminal = Terminal::open(access, Arc::new(|_| {})).await.unwrap();
    broker.state().unreachable = true;
    broker.hang_up();
    sleep(Duration::from_secs(1)).await;
    let dials = broker.state().dials.clone();
    let pauses: Vec<_> = dials.windows(2).skip(1).map(|p| p[1] - p[0]).collect();
    assert!(pauses.len() > 30);
    let short = Duration::from_millis(20)..Duration::from_millis(25);
    assert!(pauses.iter().all(|pause| short.contains(pause)));
}

#[tokio::test(start_paused = true)]
async fn deposit_asks_for_the_account() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    broker.state().balance = 1500.0;
    let deposit = Change {
        number: 1,
        operation: 0,
        body: ChangeBody::Deal {
            deal: Box::new(DealRecord {
                ticket: 5,
                kind: 2,
                ..Default::default()
            }),
            position: Box::new(PositionRecord::default()),
            amounts: [0; 48],
        },
    };
    broker.push(command::CHANGES, write_changes(&[deposit]));
    settle().await;
    assert_eq!(terminal.account().unwrap().balance, Some(1500.0));
    assert!(terminal.holdings_now().is_ok());
}

#[tokio::test(start_paused = true)]
async fn contract_details_are_asked_once() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    assert_eq!(terminal.known_terms("EURUSD"), None);
    let terms = terminal.terms("EURUSD").await.unwrap();
    assert_eq!(
        (terms.lots_step, terms.profit_currency.as_str()),
        (Some(0.01), "USD")
    );
    terminal.terms("EURUSD").await.unwrap();
    assert_eq!(terminal.known_terms("EURUSD"), Some(terms));
    assert_eq!(broker.count(command::TERMS), 1);
    assert!(matches!(
        terminal.terms("NOTHING").await,
        Err(Error::UnknownSymbol(_))
    ));
}

#[tokio::test(start_paused = true)]
async fn observer_sees_the_raw_traffic() {
    let broker = Broker::new();
    let notes = Arc::new(Notes::default());
    let mut access = access(&broker, PASSWORD);
    access.observer = Some(notes.clone());
    let terminal = Terminal::open(access, Arc::new(|_| panic!("in the listener")))
        .await
        .unwrap();
    broker.push(command::CHANGES, vec![1]);
    settle().await;
    let notes = notes.0.lock().unwrap().clone();
    assert_eq!(notes[..3], ["login 28 0", "list 8", "unrequested 10 1"]);
    assert!(notes[3].starts_with("not certain"));
    // A listener that panics does no harm.
    assert!(terminal.online());
}

#[tokio::test(start_paused = true)]
async fn market_depth() {
    use lv_mt5::DepthState;
    use lv_mt5::wire::{DepthLevel, DepthRecord};
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    assert_eq!(terminal.depth("EURUSD"), None);
    terminal.follow_depth(["EURUSD"]);
    settle().await;
    assert_eq!(terminal.depth("EURUSD").unwrap().state, DepthState::Waiting);
    let level = |side, price, amount| DepthLevel {
        side,
        price,
        amount,
    };
    let first = DepthRecord {
        symbol: 1,
        time: 5,
        milliseconds: 7,
        state: 1,
        flags: 0,
        levels: vec![
            level(0, 0, 0),
            level(1, 120_011, 5),
            level(2, 120_010, 6),
            level(2, 120_009, 7),
        ],
    };
    broker.push(command::DEPTH, DepthRecord::write_all(&[first]));
    settle().await;
    let depth = terminal.depth("EURUSD").unwrap();
    assert_eq!((depth.state, depth.time), (DepthState::Live, Some(5007)));
    assert_eq!(
        (depth.bids[0].price, depth.bids[1].amount, depth.asks.len()),
        (1.2001, 7, 1)
    );
    assert_eq!(
        events.count(|event| matches!(event, Event::Depth { .. })),
        1
    );

    // A break soon after subscribing is blamed on it, and it is not repeated.
    // The older subscription is not to blame.
    sleep(Duration::from_secs(36)).await;
    terminal.follow_depth(["EURUSD", "GBPUSD"]);
    sleep(Duration::from_secs(34)).await;
    broker.hang_up();
    sleep(Duration::from_secs(5)).await;
    assert!(terminal.online());
    assert_eq!(terminal.depth("GBPUSD").unwrap().state, DepthState::Refused);
    assert_eq!(terminal.depth("EURUSD").unwrap().state, DepthState::Waiting);
    let state = broker.state();
    let mut asked = state.log.iter().filter(|e| e.1 == command::SUBSCRIBE_DEPTH);
    assert_eq!(asked.next_back().unwrap().2, [1, 0, 0, 0, 1, 0, 0, 0]);
    assert_eq!(asked.count(), 2);
}

#[tokio::test(start_paused = true)]
async fn depth_at_a_full_second() {
    use lv_mt5::DepthState;
    use lv_mt5::wire::{DepthLevel, DepthRecord};
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    terminal.follow_depth(["EURUSD"]);
    settle().await;
    // Type, time, levels, then the wanted amounts of sellers and buyers.
    type Step<'a> = (u32, (u32, u32), &'a [(u8, i64, i64)], &'a [i64], &'a [i64]);
    let steps: [Step; 5] = [
        (1, (5, 0), &[(0, 0, 0), (1, 11, 5), (2, 10, 6)], &[5], &[6]),
        (2, (5, 900), &[(1, 11, 2)], &[7], &[6]),
        (0, (6, 0), &[(1, 11, -3), (2, 10, 0), (2, 9, 8)], &[4], &[8]),
        (2, (6, 40), &[(2, 9, 1)], &[4], &[9]),
        (1, (7, 0), &[(1, 11, 4), (2, 9, 9)], &[4], &[9]),
    ];
    for (state, (time, milliseconds), levels, asks, bids) in steps {
        let levels = levels.iter().map(|(side, price, amount)| DepthLevel {
            side: *side,
            price: *price,
            amount: *amount,
        });
        let record = DepthRecord {
            symbol: 1,
            time,
            milliseconds,
            state,
            flags: 0,
            levels: levels.collect(),
        };
        broker.push(command::DEPTH, DepthRecord::write_all(&[record]));
        settle().await;
        let depth = terminal.depth("EURUSD").unwrap();
        let amounts = |side: &[lv_mt5::Level]| side.iter().map(|l| l.amount).collect::<Vec<_>>();
        assert_eq!((depth.state, depth.corrected), (DepthState::Live, 0));
        assert_eq!(
            depth.time,
            Some(i64::from(time) * 1000 + i64::from(milliseconds))
        );
        assert_eq!(
            (amounts(&depth.asks), amounts(&depth.bids)),
            (asks.to_vec(), bids.to_vec())
        );
    }
    let reports = events.count(|event| matches!(event, Event::Depth { .. }));
    assert_eq!(reports, steps.len());
}

#[tokio::test(start_paused = true)]
async fn books_can_outlive_a_new_list() {
    use lv_mt5::DepthState::{Live, Unknown, Waiting};
    use lv_mt5::wire::{DepthLevel, DepthRecord};
    let push = |broker: &Broker, symbol, state, levels: &[(u8, i64, i64)]| {
        let levels = levels.iter().map(|(side, price, amount)| DepthLevel {
            side: *side,
            price: *price,
            amount: *amount,
        });
        let record = DepthRecord {
            symbol,
            time: 5,
            milliseconds: 0,
            state,
            flags: 0,
            levels: levels.collect(),
        };
        broker.push(command::DEPTH, DepthRecord::write_all(&[record]));
    };
    let full = [(0, 0, 0), (1, 120_011, 5)];
    for keep in [false, true] {
        let broker = Broker::new();
        let mut access = access(&broker, PASSWORD);
        assert!(!access.keep_depth);
        access.keep_depth = keep;
        let terminal = Terminal::open(access, Arc::new(|_| {})).await.unwrap();
        let state = |name| terminal.depth(name).unwrap().state;
        terminal.follow_depth(["EURUSD"]);
        settle().await;
        push(&broker, 1, 1, &full);
        settle().await;

        // One more symbol: only the new one has to wait.
        terminal.follow_depth(["EURUSD", "GBPUSD"]);
        settle().await;
        assert_eq!(broker.count(command::SUBSCRIBE_DEPTH), 2);
        assert_eq!(state("EURUSD"), if keep { Live } else { Waiting });
        assert_eq!(state("GBPUSD"), Waiting);
        // The stream simply goes on.
        push(&broker, 1, 2, &[(1, 120_011, 3)]);
        settle().await;
        let depth = terminal.depth("EURUSD").unwrap();
        assert_eq!(depth.state, if keep { Live } else { Unknown });
        assert_eq!(depth.asks.first().map(|l| l.amount), keep.then_some(8));

        // Who leaves the list starts anew after coming back.
        push(&broker, 1, 1, &full);
        settle().await;
        assert_eq!(state("EURUSD"), Live);
        terminal.follow_depth(["GBPUSD"]);
        settle().await;
        terminal.follow_depth(["EURUSD", "GBPUSD"]);
        settle().await;
        assert_eq!(state("EURUSD"), Waiting);

        // Nothing outlives the connection.
        push(&broker, 1, 1, &full);
        settle().await;
        assert_eq!(state("EURUSD"), Live);
        sleep(Duration::from_secs(36)).await;
        broker.hang_up();
        sleep(Duration::from_secs(5)).await;
        assert!(terminal.online());
        assert_eq!(state("EURUSD"), Waiting);
    }
}

#[tokio::test(start_paused = true)]
async fn time_to_blame_depth_can_be_set() {
    use lv_mt5::DepthState;
    for (wait, want) in [(10, DepthState::Refused), (30, DepthState::Waiting)] {
        let broker = Broker::new();
        let mut access = access(&broker, PASSWORD);
        assert_eq!(access.depth_blame, Duration::from_secs(35));
        access.depth_blame = Duration::from_millis(20);
        let terminal = Terminal::open(access, Arc::new(|_| {})).await.unwrap();
        terminal.follow_depth(["EURUSD"]);
        sleep(Duration::from_millis(wait)).await;
        broker.hang_up();
        settle().await;
        assert_eq!(terminal.depth("EURUSD").unwrap().state, want);
    }
}

#[tokio::test(start_paused = true)]
async fn depth_that_silences_the_server() {
    use lv_mt5::DepthState;
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    broker.state().mute_on_depth = true;
    // The break is noticed only after 30 s of silence.
    terminal.follow_depth(["EURUSD"]);
    sleep(Duration::from_secs(300)).await;
    assert!(terminal.online());
    assert_eq!((events.lost(), broker.logins()), (1, 2));
    assert_eq!(terminal.depth("EURUSD").unwrap().state, DepthState::Refused);
    assert_eq!(broker.count(command::SUBSCRIBE_DEPTH), 1);

    // Later than that a break has nothing to do with it.
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    terminal.follow_depth(["EURUSD"]);
    sleep(Duration::from_secs(36)).await;
    broker.hang_up();
    settle().await;
    // Nor has a second break soon after the subscription that followed.
    broker.hang_up();
    sleep(Duration::from_secs(5)).await;
    assert_eq!(terminal.depth("EURUSD").unwrap().state, DepthState::Waiting);
    assert_eq!(broker.count(command::SUBSCRIBE_DEPTH), 3);
}

/// Opens a position and logs in again, so that the list shows it.
async fn with_position(broker: &Broker) -> (Terminal, Events, Position) {
    let (terminal, events) = open_with_price(broker).await;
    terminal.submit(&market(Side::Buy, 0.03)).await.unwrap();
    let position = only_position(&terminal).await;
    terminal.reconnect();
    settle().await;
    broker.quote(1, 120_010.0, 120_012.0);
    (terminal, events, position)
}

#[tokio::test(start_paused = true)]
async fn history_without_the_opening_deal() {
    let broker = Broker::new();
    let (terminal, _, position) = with_position(&broker).await;
    broker.state().history.deals.clear();
    assert_eq!(only_position(&terminal).await.lots, 0.03);
    // A part that is closed now is counted from there.
    terminal
        .close_out(&position, Some(0.01), None)
        .await
        .unwrap();
    assert_eq!(only_position(&terminal).await.lots, 0.02);
    assert_eq!(broker.logins(), 2);

    // A new client sees a closing deal without knowing when it happened. One
    // more login shows that the list has it already.
    let (terminal, _) = open(&broker).await;
    assert_eq!(only_position(&terminal).await.lots, 0.02);
    assert_eq!(broker.logins(), 4);
    terminal.reconnect();
    assert_eq!(only_position(&terminal).await.lots, 0.02);
    assert_eq!(broker.logins(), 5);

    // Closed, but the change got lost.
    broker.state().lose_changes = 2;
    broker.execute(&TradeRequest {
        action: 3,
        symbol: "EURUSD".into(),
        kind: 1,
        position: position.ticket,
        volume: 2_000_000,
        price: 1.1,
        ..Default::default()
    });
    settle().await;
    assert_eq!(terminal.holdings().await.unwrap().positions, []);
    assert_eq!(broker.logins(), 6);
}

#[tokio::test(start_paused = true)]
async fn deal_that_turns_a_position_around() {
    let broker = Broker::new();
    let (terminal, _, position) = with_position(&broker).await;
    {
        let deals = &mut broker.state().history.deals;
        for ticket in [position.ticket, 4000] {
            deals.push(DealRecord {
                ticket: ticket + 1000,
                position: ticket,
                entry: 2,
                kind: 1,
                volume: 7,
                symbol: "EURUSD".into(),
                price: 1.1,
                ..Default::default()
            });
        }
    }
    assert_eq!(only_position(&terminal).await.lots, 0.03);
    assert_eq!(broker.logins(), 2);
}

#[tokio::test(start_paused = true)]
async fn unreadable_messages_are_compared_first() {
    let broker = Broker::new();
    let unusable = Change {
        number: 1,
        operation: 2,
        body: ChangeBody::Order(Box::default()),
    };
    // Not decryptable, but no position is open whose stops could have changed.
    let (terminal, _) = open(&broker).await;
    broker.state().balance = 7.0;
    broker.push_raw(vec![1, 2, 3]);
    settle().await;
    assert!(matches!(terminal.holdings_now(), Err(Error::NotCertain(_))));
    assert_eq!(terminal.holdings().await.unwrap().positions, []);
    assert!(terminal.holdings_now().is_ok());
    // The balance is asked for again, too.
    assert_eq!(terminal.account().unwrap().balance, Some(7.0));
    assert_eq!(broker.logins(), 1);
    drop(terminal);
    settle().await;

    // An unusable entry about an order says nothing about stops.
    let (terminal, _, position) = with_position(&broker).await;
    let logins = broker.logins();
    broker.push(
        command::CHANGES,
        write_changes(std::slice::from_ref(&unusable)),
    );
    settle().await;
    assert!(matches!(terminal.holdings_now(), Err(Error::NotCertain(_))));
    assert_eq!(only_position(&terminal).await.lots, 0.03);
    assert_eq!(broker.logins(), logins);

    // A change of stops shows up neither in the history nor in the list.
    broker.state().cut_changes = 1;
    foreign(
        &broker,
        TradeRequest {
            action: 6,
            position: position.ticket,
            stop_loss: 1.05,
            ..Default::default()
        },
    );
    settle().await;
    assert_eq!(only_position(&terminal).await.stop_loss, Stop::At(1.05));
    assert_eq!(broker.logins(), logins + 1);

    sleep(Duration::from_secs(60)).await;
    // The same if it is readable, but came together with something that is not.
    let record = PositionRecord {
        stop_loss: 1.06,
        ..broker.state().positions[0].clone()
    };
    broker.state().positions[0].stop_loss = 1.06;
    let stops = Change {
        number: 1_000_000,
        operation: 1,
        body: ChangeBody::Deal {
            deal: Box::default(),
            position: Box::new(record),
            amounts: [0; 48],
        },
    };
    broker.push(command::CHANGES, write_changes(&[stops, unusable]));
    settle().await;
    assert_eq!(only_position(&terminal).await.stop_loss, Stop::At(1.06));
    assert_eq!(broker.logins(), logins + 2);
}

#[tokio::test(start_paused = true)]
async fn many_unreadable_messages_cause_few_logins() {
    let broker = Broker::new();
    let (terminal, _, _) = with_position(&broker).await;
    let logins = broker.logins();
    let start = Instant::now();
    let mut certain = 0;
    // Each one could have been a change of stops.
    while start.elapsed() < Duration::from_secs(290) {
        broker.push_raw(vec![1, 2, 3]);
        settle().await;
        assert!(matches!(terminal.holdings_now(), Err(Error::NotCertain(_))));
        match terminal.holdings().await {
            Ok(holdings) => {
                assert_eq!(holdings.positions.len(), 1);
                certain += 1;
            }
            Err(error) => assert!(matches!(error, Error::NotCertain(_))),
        }
        sleep(Duration::from_secs(5)).await;
    }
    assert_eq!(certain, broker.logins() - logins);
    assert!((3..=5).contains(&certain), "{certain}");
    // Once they stop, one more login is enough.
    sleep(Duration::from_secs(60)).await;
    assert!(terminal.holdings().await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn unreadable_change_without_hedging() {
    // Volumes cannot be compared with deals there, so only a login helps.
    let broker = Broker::new();
    broker.state().margin_mode = 0;
    let (terminal, _) = open(&broker).await;
    broker.state().cut_changes = 2;
    foreign(
        &broker,
        TradeRequest {
            action: 3,
            volume: 5,
            price: 1.1,
            ..Default::default()
        },
    );
    settle().await;
    assert_eq!(only_position(&terminal).await.open_price, 1.1);
    assert_eq!(broker.logins(), 2);
}

#[tokio::test(start_paused = true)]
async fn odd_login_code_without_an_account() {
    let broker = Broker::new();
    let (terminal, _) = open(&broker).await;
    {
        let mut state = broker.state();
        state.login_code = 3;
        state.hide_account = true;
    }
    // Final after a break as well, because the password could be wrong.
    broker.hang_up();
    sleep(Duration::from_secs(300)).await;
    assert_eq!(broker.logins(), 2);
    assert_eq!(terminal.holdings_now(), Err(Error::LoginRefused));
    let result = Terminal::open(access(&broker, PASSWORD), Arc::new(|_| {})).await;
    assert_eq!(result.err(), Some(Error::LoginRefused));
    assert_eq!(broker.logins(), 3);
}

#[tokio::test(start_paused = true)]
async fn restarting_server_is_no_refusal() {
    let broker = Broker::new();
    let (terminal, events) = open(&broker).await;
    broker.state().drop_logins = true;
    broker.hang_up();
    sleep(Duration::from_secs(300)).await;
    broker.state().drop_logins = false;
    broker.state().ignore_logins = true;
    sleep(Duration::from_secs(300)).await;
    let logins: Vec<_> = {
        let state = broker.state();
        let logins = state.log.iter().filter(|entry| entry.1 == command::LOGIN);
        logins.map(|entry| entry.3).collect()
    };
    let pauses = logins.windows(2).map(|pair| (pair[1] - pair[0]).as_secs());
    let pauses: Vec<u64> = pauses.skip(1).collect();
    assert_eq!(pauses[..7], [1, 2, 4, 8, 16, 30, 30]);
    // At last the 20 s without an answer come on top.
    assert_eq!(pauses.last(), Some(&50));
    broker.state().ignore_logins = false;
    sleep(Duration::from_secs(60)).await;
    assert!(terminal.holdings().await.is_ok());
    assert_eq!((events.lost(), events.count(|e| *e == Event::Back)), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn hang_up_at_the_first_login() {
    let broker = Broker::new();
    broker.state().drop_logins = true;
    let result = Terminal::open(access(&broker, PASSWORD), Arc::new(|_| {})).await;
    let error = result.err().unwrap();
    assert_eq!(error, Error::LoginDropped);
    assert!(error.to_string().contains("perhaps"));
    sleep(Duration::from_secs(600)).await;
    assert_eq!(broker.logins(), 1);

    let broker = Broker::new();
    broker.state().ignore_logins = true;
    let result = Terminal::open(access(&broker, PASSWORD), Arc::new(|_| {})).await;
    assert_eq!(result.err(), Some(Error::NoAnswer));
    assert_eq!(broker.logins(), 1);
}

#[tokio::test(start_paused = true)]
async fn values_that_are_no_numbers() {
    let broker = Broker::new();
    let (terminal, _, _) = with_position(&broker).await;
    {
        let mut state = broker.state();
        state.balance = f64::NAN;
        state.positions[0].profit = f64::NAN;
        state.positions[0].swap = f64::INFINITY;
        state.positions[0].commission = -0.5;
        state.history.deals[0].profit = f64::NEG_INFINITY;
        let broken = BarRecord {
            high: f64::NAN,
            ..bar(60)
        };
        state.answer_bars = vec![(Duration::ZERO, vec![broken, bar(120)])];
    }
    terminal.reconnect();
    let position = only_position(&terminal).await;
    assert_eq!((position.profit, position.swap), (None, None));
    assert_eq!(position.commission, Some(-0.5));
    assert_eq!(terminal.account().unwrap().balance, None);
    assert_eq!(terminal.account().unwrap().credit, Some(0.0));
    let deals = terminal.deals(0, i64::from(u32::MAX)).await.unwrap();
    assert_eq!((deals[0].profit, deals[0].swap), (None, Some(0.0)));
    let bars = terminal.bars("EURUSD", Timeframe::M1, 0, 200).await;
    assert_eq!(bars.unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn raw_questions_and_the_login_code() {
    let broker = Broker::new();
    broker.state().login_code = 3;
    let (terminal, _) = open(&broker).await;
    assert_eq!(terminal.login_code(), Some(3));
    let (code, body) = terminal.ask_raw(command::ACCOUNT, vec![]).await.unwrap();
    assert_eq!((code, body.is_empty()), (0, false));
    for forbidden in [0, 7, 8, 10, 12, 19, 22, 23, 28, 51] {
        let result = terminal.ask_raw(forbidden, vec![]).await;
        assert!(matches!(result, Err(Error::InvalidInput(_))));
    }
    assert_eq!(broker.requests(), []);
    assert_eq!(terminal.ask_raw(77, vec![1]).await, Err(Error::NoAnswer));

    let notes = Arc::new(Notes::default());
    let mut wrong = access(&broker, "wrong");
    wrong.observer = Some(notes.clone());
    let result = Terminal::open(wrong, Arc::new(|_| {})).await;
    assert_eq!(result.err(), Some(Error::LoginRefused));
    assert_eq!(*notes.0.lock().unwrap(), ["login 99 0"]);
}
