//! Records and encryption against fixed bytes.
//!
//! Records are also checked with bytes put at literal offsets, so that an
//! error in the offset tables cannot hide behind matching readers and writers.

use lv_mt5::wire::*;

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

fn counting_key() -> Key {
    Key::new(std::array::from_fn(|at| at as u8))
}

/// A body of zeros with values put at fixed places.
struct Raw(Vec<u8>);

impl Raw {
    fn new(size: usize) -> Self {
        Self(vec![0; size])
    }
    fn at(mut self, offset: usize, bytes: &[u8]) -> Self {
        self.0[offset..offset + bytes.len()].copy_from_slice(bytes);
        self
    }
    fn u16(self, offset: usize, value: u16) -> Self {
        self.at(offset, &value.to_le_bytes())
    }
    fn u32(self, offset: usize, value: u32) -> Self {
        self.at(offset, &value.to_le_bytes())
    }
    fn u64(self, offset: usize, value: u64) -> Self {
        self.at(offset, &value.to_le_bytes())
    }
    fn f64(self, offset: usize, value: f64) -> Self {
        self.at(offset, &value.to_le_bytes())
    }
    fn text(self, offset: usize, value: &str) -> Self {
        let bytes: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
        self.at(offset, &bytes)
    }
}

#[test]
fn encrypts_like_the_reference() {
    let plain: Vec<u8> = (0..16).collect();
    let sealed = hex("5a6e045708fb7196f02e553d02c3a69282877d1bd26cd1815595064df1adbad0");
    assert_eq!(counting_key().encrypt(plain.clone()), sealed);
    assert_eq!(counting_key().decrypt(&sealed).unwrap(), plain);
}

#[test]
fn seals_heartbeat_and_key_exchange() {
    let mut heartbeat = ClientFrame::new(command::HEARTBEAT, vec![]);
    heartbeat.salt = [0x11, 0x22];
    assert_eq!(
        heartbeat.seal(&counting_key()),
        hex("1000000001000000919fa9ac4482665a34b432648eefcb6e")
    );
    // Made with another tool.
    let mut question = key_question();
    question.salt = [0x11, 0x22];
    let want = concat!(
        "50000000010000006a9b5c69b18f2339d0b05b90a1e299d87c744a1805d64ae0390c59b91499ac00",
        "14e78b3c91b8482ffcedee3b123d87efdf938ab96fe61c1920a7b3a61eb7efe967e60e8c4c1acfa1",
        "564b913d1ab84047",
    );
    assert_eq!(question.seal(&counting_key()), hex(want));
}

#[test]
fn unusual_packets() {
    let key = counting_key();
    assert!(key.decrypt(&[]).is_err());
    assert!(key.decrypt(&[0; 15]).is_err());
    // Bytes without valid padding stay as they are.
    let sealed = key.encrypt(vec![200; 16]);
    assert_eq!(key.decrypt(&sealed[..16]).unwrap(), vec![200; 16]);

    let frame = ServerFrame {
        command: 3,
        code: 4,
        body: vec![5, 6],
    };
    let packet = frame.seal(&key);
    assert_eq!(ServerFrame::open(&key, &packet).unwrap(), frame);
    assert!(ServerFrame::open(&key, &packet[..packet.len() - 1]).is_err());
    let longer = [packet.clone(), vec![0]].concat();
    assert!(ServerFrame::open(&key, &longer).is_err());
    assert_eq!(format!("{key:?}"), "Key(…)");
}

#[test]
fn login_places() {
    let body = LoginForm::build(1234567, "geheim", "Example-Demo").unwrap();
    let raw = Raw::new(912)
        .text(4, "geheim")
        .u32(476, 12)
        .text(480, "Example-Demo")
        .u64(736, 1234567);
    assert_eq!(body, raw.0);
    let form = LoginForm::read(&body).unwrap();
    assert_eq!((form.account, form.password.as_str()), (1234567, "geheim"));
    assert_eq!(form.server, "Example-Demo");
    assert!(LoginForm::build(1, "x", &"s".repeat(129)).is_err());
    assert!(LoginForm::build(1, &"x".repeat(237), "s").is_err());

    let answer = Raw::new(98).at(66, &[9; 32]).0;
    assert_eq!(key_answer(&Key::new([9; 32])), answer);
    let mut frame = ServerFrame {
        command: 0,
        code: 0,
        body: answer,
    };
    assert_eq!(read_key_answer(&frame).unwrap(), Key::new([9; 32]));
    frame.code = 1;
    assert!(read_key_answer(&frame).is_err());
}

#[test]
fn quotes_at_their_places() {
    // Invented prices in the form the server sends.
    let quote = |time: u32, ms: u16, fields: u32, bid: f64, ask: f64| {
        let raw = Raw::new(50).u32(0, 1).u32(4, time).u32(8, fields);
        raw.f64(12, bid).f64(20, ask).u16(44, ms).at(49, &[4]).0
    };
    for (ms, fields, bid, ask) in [
        (100, 0xc3, 120010.0, 120011.0),
        (999, 0xc2, 0.0, 120012.0),
        (0, 0xc1, 120009.0, 0.0),
    ] {
        let bytes = quote(1_700_000_000, ms, fields, bid, ask);
        let quotes = read_quotes(&bytes).unwrap();
        let q = &quotes[0];
        assert_eq!(quotes.len(), 1);
        assert_eq!((q.time, q.milliseconds), (1_700_000_000, ms.into()));
        assert_eq!((q.fields, q.bid, q.ask), (fields, bid, ask));
        assert_eq!((q.symbol, q.flags), (1, 1024));
        assert_eq!(write_quotes(&quotes), bytes);
    }
    assert!(read_quotes(&[0; 49]).is_err());
}

#[test]
fn account_and_symbol_places() {
    let mut raw = Raw::new(816)
        .at(0, &[1])
        .f64(9, 1000.25)
        .f64(17, 5.5)
        .text(25, "EUR")
        .u32(93, 30)
        .u32(744, 2);
    raw = raw.u32(1, 8);
    let account = AccountRecord::from_answer(&raw.0).unwrap();
    assert_eq!((account.kind, account.flags, account.leverage), (1, 8, 30));
    assert_eq!(
        (account.balance, account.credit, account.margin_mode),
        (1000.25, 5.5, 2)
    );
    assert_eq!(account.currency.as_str(), "EUR");
    assert_eq!(account.write(), raw.0);
    assert!(AccountRecord::from_answer(&raw.0[..815]).is_err());

    let raw = Raw::new(526)
        .text(0, "EURUSD")
        .text(64, "Euro")
        .u32(192, 5)
        .u32(196, 77)
        .text(200, "Forex\\EURUSD");
    let symbol = SymbolRecord::read(&raw.0).unwrap();
    assert_eq!(
        (symbol.name.as_str(), symbol.description.as_str()),
        ("EURUSD", "Euro")
    );
    assert_eq!(
        (symbol.digits, symbol.number, symbol.path.as_str()),
        (5, 77, "Forex\\EURUSD")
    );
    assert_eq!(symbol.write(), raw.0);

    let odd = SymbolRecord {
        digits: 16,
        ..symbol.clone()
    };
    let nameless = SymbolRecord {
        name: "".into(),
        ..symbol.clone()
    };
    let packed = Symbols::write(&[nameless, symbol.clone(), odd]);
    assert_eq!(Symbols::read(&packed).unwrap(), vec![symbol]);
    assert_eq!(Symbols::read(&[]).unwrap(), vec![]);
    assert!(Symbols::read(&packed[..20]).is_err());
}

#[test]
fn bars_and_terms_places() {
    let question = BarQuestion {
        symbol: "EURUSD".into(),
        timeframe: 16385,
        from: 100,
        to: 200,
    };
    let raw = Raw::new(74)
        .text(0, "EURUSD")
        .u16(64, 16385)
        .u32(66, 100)
        .u32(70, 200);
    assert_eq!(question.write(), raw.0);

    let raw = Raw::new(48)
        .u32(0, 60)
        .f64(4, 1.1)
        .f64(12, 1.4)
        .f64(20, 1.0)
        .f64(28, 1.2)
        .u64(36, 9);
    let bar = read_bars(&raw.0).unwrap().remove(0);
    assert_eq!((bar.time, bar.open, bar.high, bar.low), (60, 1.1, 1.4, 1.0));
    assert_eq!((bar.close, bar.volume), (1.2, 9));
    assert_eq!(write_bars(&[bar]), raw.0);

    assert_eq!(terms_question(7), hex("0100000007000000"));
    let raw = Raw::new(4 + 3068)
        .u32(0, 1)
        .text(4, "EURUSD")
        .text(4 + 1308, "USD")
        .f64(4 + 1396, 0.00001)
        .f64(4 + 1440, 1.0)
        .f64(4 + 1448, 0.5)
        .f64(4 + 1456, 100000.0)
        .u32(4 + 1468, 32)
        .u32(4 + 1800, 4)
        .u32(4 + 1804, 3)
        .u32(4 + 1812, 2)
        .u32(4 + 1816, 1)
        .u64(4 + 1852, 11)
        .u64(4 + 1872, 12)
        .u64(4 + 1880, 13)
        .u64(4 + 1888, 14);
    let terms = read_terms(&raw.0).unwrap().unwrap();
    assert_eq!(
        (terms.symbol.as_str(), terms.profit_currency.as_str()),
        ("EURUSD", "USD")
    );
    assert_eq!(
        (terms.point, terms.tick_value, terms.tick_size),
        (0.00001, 1.0, 0.5)
    );
    assert_eq!(
        (terms.contract_size, terms.calculation, terms.trading),
        (100000.0, 32, 4)
    );
    assert_eq!(
        (terms.stops_distance, terms.execution, terms.fillings),
        (3, 2, 1)
    );
    assert_eq!((terms.instant_volume, terms.volume_min), (11, 12));
    assert_eq!((terms.volume_max, terms.volume_step), (13, 14));
    assert_eq!(write_terms(&[terms]), raw.0);
    assert_eq!(read_terms(&[0; 4]).unwrap(), None);
    assert!(read_terms(&raw.0[..3000]).is_err());
}

fn position(ticket: u64) -> PositionRecord {
    PositionRecord {
        ticket,
        time: 5,
        symbol: "EURUSD".into(),
        open_price: 1.08326,
        volume: 29_000_000,
        ..Default::default()
    }
}

fn order(ticket: u64) -> OrderRecord {
    OrderRecord {
        ticket,
        symbol: "EURUSD".into(),
        kind: 2,
        price: 1.05,
        volume_start: 1_000_000,
        volume_open: 1_000_000,
        ..Default::default()
    }
}

#[test]
fn position_order_and_deal_places() {
    let raw = Raw::new(344)
        .u64(0, 1)
        .u32(16, 2)
        .text(24, "EURUSD")
        .u32(88, 1)
        .f64(92, 1.0832600000000001)
        .f64(100, 1.09)
        .f64(108, 1.07)
        .f64(116, 1.1)
        .u64(124, 3)
        .f64(132, 4.5)
        .f64(156, -5.5)
        .f64(164, -6.5)
        .u64(172, 7)
        .text(188, "note");
    let p = PositionRecord::read(&raw.0).unwrap();
    assert_eq!(
        (p.ticket, p.time, p.symbol.as_str(), p.side),
        (1, 2, "EURUSD", 1)
    );
    assert_eq!(
        (p.open_price, p.current_price, p.stop_loss, p.take_profit),
        (1.08326, 1.09, 1.07, 1.1)
    );
    assert_eq!(
        (p.volume, p.profit, p.commission, p.swap),
        (3, 4.5, -5.5, -6.5)
    );
    assert_eq!((p.magic, p.comment.as_str()), (7, "note"));
    assert_eq!(PositionRecord::read(&p.write()).unwrap(), p);

    let raw = Raw::new(356)
        .u64(0, 1)
        .text(72, "EURUSD")
        .u32(136, 2)
        .u32(140, 3)
        .u32(148, 6)
        .u32(156, 2)
        .f64(164, 1.1)
        .f64(172, 1.2)
        .f64(188, 1.3)
        .f64(196, 1.4)
        .u64(204, 8)
        .u64(212, 7)
        .u32(220, 4)
        .u64(224, 5)
        .u64(232, 6)
        .text(240, "note");
    let o = OrderRecord::read(&raw.0).unwrap();
    assert_eq!(
        (o.ticket, o.symbol.as_str(), o.time, o.expiry),
        (1, "EURUSD", 2, 3)
    );
    assert_eq!(
        (o.kind, o.validity, o.price, o.limit_price),
        (6, 2, 1.1, 1.2)
    );
    assert_eq!(
        (o.stop_loss, o.take_profit, o.volume_start, o.volume_open),
        (1.3, 1.4, 8, 7)
    );
    assert_eq!(
        (o.state, o.magic, o.position, o.comment.as_str()),
        (4, 5, 6, "note")
    );
    assert_eq!(o.write(), raw.0);

    let raw = Raw::new(356)
        .u64(0, 1)
        .u64(72, 2)
        .u32(80, 3)
        .text(88, "EURUSD")
        .u32(152, 1)
        .u32(156, 1)
        .f64(160, 1.1)
        .u64(192, 4)
        .f64(200, 5.5)
        .f64(224, -1.5)
        .f64(232, -2.5)
        .u64(240, 6)
        .u64(248, 7)
        .text(256, "note");
    let d = DealRecord::read(&raw.0).unwrap();
    assert_eq!(
        (d.ticket, d.order, d.time, d.symbol.as_str()),
        (1, 2, 3, "EURUSD")
    );
    assert_eq!(
        (d.kind, d.entry, d.price, d.volume, d.profit),
        (1, 1, 1.1, 4, 5.5)
    );
    assert_eq!(
        (d.commission, d.swap, d.magic, d.position),
        (-1.5, -2.5, 6, 7)
    );
    assert_eq!((d.write(), d.comment.as_str()), (raw.0, "note"));

    let question = HistoryQuestion { from: 1, to: 2 };
    assert_eq!(question.write(), hex("0100000002000000"));
}

#[test]
fn trade_places() {
    let raw = Raw::new(248)
        .u32(0, 1)
        .u32(4, 3)
        .text(8, "EURUSD")
        .u64(72, 2)
        .u32(80, 5)
        .u64(84, 6)
        .u32(92, 7)
        .u32(96, 1)
        .u32(100, 2)
        .u32(104, 3)
        .f64(112, 1.1)
        .f64(120, 1.2)
        .f64(128, 1.3)
        .f64(136, 1.4)
        .u32(144, 30)
        .text(164, "note")
        .u64(228, 8)
        .u32(244, 9);
    let r = TradeRequest::read(&raw.0).unwrap();
    assert_eq!(
        (r.number, r.action, r.symbol.as_str(), r.volume),
        (1, 3, "EURUSD", 2)
    );
    assert_eq!((r.digits, r.order, r.kind, r.filling), (5, 6, 7, 1));
    assert_eq!(
        (r.validity, r.purpose, r.price, r.limit_price),
        (2, 3, 1.1, 1.2)
    );
    assert_eq!((r.stop_loss, r.take_profit, r.deviation), (1.3, 1.4, 30));
    assert_eq!((r.comment.as_str(), r.position, r.expiry), ("note", 8, 9));
    assert_eq!(r.write(), raw.0);

    let body = Raw::new(4 + 248 + 128)
        .at(4, &raw.0)
        .u32(252, 10009)
        .u64(256, 21)
        .u64(264, 22)
        .u64(272, 23)
        .f64(280, 1.5)
        .text(316, "done");
    let (request, result) = read_result(&body.0).unwrap();
    assert_eq!(request, r);
    assert_eq!((result.code, result.deal, result.order), (10009, 21, 22));
    assert_eq!(
        (result.volume, result.price, result.comment.as_str()),
        (23, 1.5, "done")
    );
    assert_eq!(write_result(&request, &result), body.0);
    assert!(read_result(&body.0[..252 + 35]).is_err());
    assert_eq!(
        read_result(&body.0[..252 + 36]).unwrap().1.comment.as_str(),
        ""
    );

    assert_eq!(read_short_answer(&[]), None);
    assert_eq!(read_short_answer(&[0; 4]), None);
    assert_eq!(read_short_answer(&10009u32.to_le_bytes()), Some(10009));
}

#[test]
fn return_codes() {
    for code in [10001, 10002, 10003, 10028] {
        assert_eq!(classify(code), CodeClass::UnderWay);
    }
    for code in [10008, 10009, 10010, 11001] {
        assert_eq!(classify(code), CodeClass::Success);
    }
    for code in [
        10004, 10006, 10007, 10013, 10027, 10029, 10030, 10032, 10036, 10038, 10046,
    ] {
        assert_eq!(classify(code), CodeClass::Refused);
    }
    for code in [
        0, 1, 10000, 10005, 10011, 10012, 10031, 10037, 10047, 11000, 11002,
    ] {
        assert_eq!(classify(code), CodeClass::Unclear);
    }
}

#[test]
fn lists_in_every_arrangement() {
    for n in 0..=3u64 {
        for m in 0..=3u64 {
            let list = OpenList {
                positions: (1..=n).map(position).collect(),
                orders: (11..11 + m).map(order).collect(),
            };
            let (gap, order_gap) = (12 * n as usize, 12 * m as usize);
            let positions: Vec<u8> = list.positions.iter().flat_map(|p| p.write()).collect();
            let orders: Vec<u8> = list.orders.iter().flat_map(|o| o.write()).collect();
            let build = |between: usize, after: usize| {
                [
                    &(n as u32).to_le_bytes()[..],
                    &positions,
                    &vec![0; between],
                    &(m as u32).to_le_bytes(),
                    &orders,
                    &vec![0; after],
                ]
                .concat()
            };
            let measured = list.write();
            assert_eq!(measured, build(0, gap));
            assert_eq!(measured.len(), 8 + 356 * (n + m) as usize);
            let accepted = [
                (0, gap),
                (0, 0),
                (gap, 0),
                (0, gap + order_gap),
                (gap, order_gap),
            ]
            .map(|(b, a)| {
                let body = build(b, a);
                assert_eq!(OpenList::read(&body).unwrap(), list, "{n} {m} {b} {a}");
                body
            });
            for length in 0..measured.len() {
                let body = &measured[..length];
                if !accepted.iter().any(|other| other == body) {
                    assert!(OpenList::read(body).is_err(), "{n} {m} cut to {length}");
                }
            }
            for body in accepted {
                assert!(OpenList::read(&[body, vec![0]].concat()).is_err());
            }
            if n > 0 {
                let mut body = measured.clone();
                *body.last_mut().unwrap() = 1;
                assert!(OpenList::read(&body).is_err());
            }
        }
    }
    assert!(OpenList::read(&hex("ffffffff00000000")).is_err());
}

#[test]
fn history_and_changes_fit_to_the_last_byte() {
    let deal = DealRecord {
        ticket: 5,
        symbol: "EURUSD".into(),
        price: 1.1,
        volume: 3,
        position: 1,
        ..Default::default()
    };
    let history = History {
        deals: vec![deal.clone()],
        orders: vec![order(9)],
    };
    let body = history.write();
    assert_eq!(History::read(&body).unwrap(), history);
    assert_eq!(History::read(&[]).unwrap(), History::default());
    for length in 1..body.len() {
        // The second part may be missing as a whole.
        assert_eq!(
            History::read(&body[..length]).is_ok(),
            length == 4 + 356,
            "{length}"
        );
    }
    assert!(History::read(&[body, vec![0]].concat()).is_err());

    let changes = vec![
        Change {
            number: 1,
            operation: 2,
            body: ChangeBody::Order(Box::new(order(9))),
        },
        Change {
            number: 2,
            operation: 0,
            body: ChangeBody::Finished(Box::new(order(9))),
        },
        Change {
            number: 3,
            operation: 0,
            body: ChangeBody::Deal {
                deal: Box::new(deal),
                position: Box::new(position(1)),
                amounts: [7; AMOUNTS_SIZE],
            },
        },
    ];
    let body = write_changes(&changes);
    assert_eq!(body.len(), 2 * (12 + 356) + 12 + 356 + 344 + 48);
    assert_eq!(read_changes(&body).unwrap(), changes);
    for length in 0..body.len() {
        let whole = length == 368 || length == 736;
        assert_eq!(read_changes(&body[..length]).is_ok(), whole, "{length}");
    }
    assert!(read_changes(&[body, vec![0]].concat()).is_err());
}

#[test]
fn records_that_cannot_be_right() {
    let known = |name: &str| name == "EURUSD";
    let list = |p: PositionRecord| {
        OpenList {
            positions: vec![p],
            orders: vec![],
        }
        .check(&known)
    };
    assert!(list(position(1)).is_ok());
    assert!(list(position(0)).is_err());
    assert!(
        list(PositionRecord {
            symbol: "OTHER".into(),
            ..position(1)
        })
        .is_err()
    );
    assert!(
        list(PositionRecord {
            volume: 0,
            ..position(1)
        })
        .is_err()
    );
    assert!(
        list(PositionRecord {
            open_price: f64::NAN,
            ..position(1)
        })
        .is_err()
    );
    assert!(
        list(PositionRecord {
            side: 2,
            ..position(1)
        })
        .is_err()
    );
    let list = |o: OrderRecord| {
        OpenList {
            positions: vec![],
            orders: vec![o],
        }
        .check(&known)
    };
    assert!(list(order(1)).is_ok());
    assert!(
        list(OrderRecord {
            price: 0.0,
            ..order(1)
        })
        .is_err()
    );
    assert!(
        list(OrderRecord {
            price: 0.0,
            kind: 1,
            ..order(1)
        })
        .is_ok()
    );
    assert!(
        list(OrderRecord {
            kind: 8,
            ..order(1)
        })
        .is_err()
    );
}

#[test]
fn volumes_and_text() {
    assert_eq!(lots_to_units(0.29), Some(29_000_000));
    assert_eq!(units_to_lots(29_000_000), 0.29);
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e300, 1e-9] {
        assert_eq!(lots_to_units(bad), None);
    }
    assert_eq!(round_significant(1.0832600000000001), 1.08326);
    assert_eq!(round_significant(-0.1 - 0.2), -0.3);
    assert_eq!(Text::<8>::from("abcdef").as_str(), "abcd");
    assert_eq!(Text::<6>::from("ab😀").as_str(), "ab");
}

#[test]
fn depth_at_its_places() {
    // Two records: a first state with three levels, then a change with one.
    let level = |raw: Raw, offset: usize, side: u8, price: u64, amount: u64| {
        raw.at(offset + 4, &[side])
            .u64(offset + 5, price)
            .u64(offset + 13, amount)
    };
    let mut raw = Raw::new(4 + 22 + 3 * 21 + 22 + 21).u32(0, 2);
    raw = raw.u32(4, 7).u32(8, 1_700_000_000).u32(12, 250);
    raw = raw.u32(16, STATE_FIRST).u16(24, 3);
    raw = level(raw, 26, SIDE_CLEAR, 0, 0);
    raw = level(raw, 47, SIDE_ASK, 120_011, 300);
    raw = level(raw, 68, SIDE_BID, 120_010, 200);
    raw = raw.u32(89, 7).u32(93, 1_700_000_001).u32(97, 5);
    raw = raw.u32(101, STATE_CHANGE).u16(109, 1);
    let body = level(raw, 111, SIDE_ASK, 120_011, -100_i64 as u64).0;

    let level = |side, price, amount| DepthLevel {
        side,
        price,
        amount,
    };
    let first = DepthRecord {
        symbol: 7,
        time: 1_700_000_000,
        milliseconds: 250,
        state: STATE_FIRST,
        flags: 0,
        levels: vec![
            level(SIDE_CLEAR, 0, 0),
            level(SIDE_ASK, 120_011, 300),
            level(SIDE_BID, 120_010, 200),
        ],
    };
    let change = DepthRecord {
        time: 1_700_000_001,
        milliseconds: 5,
        state: STATE_CHANGE,
        levels: vec![level(SIDE_ASK, 120_011, -100)],
        ..first.clone()
    };
    let records = vec![first, change];
    assert_eq!(DepthRecord::read_all(&body).unwrap(), records);
    assert_eq!(DepthRecord::write_all(&records), body);
    for end in 0..body.len() {
        assert!(DepthRecord::read_all(&body[..end]).is_err());
    }
}

#[test]
fn deal_and_position_of_a_change_belong_together() {
    let check = |deal_position, entry, volume| {
        let deal = DealRecord {
            ticket: 5,
            symbol: "EURUSD".into(),
            price: 1.1,
            volume: 3,
            position: deal_position,
            entry,
            ..Default::default()
        };
        let position = PositionRecord {
            ticket: 1,
            symbol: "EURUSD".into(),
            open_price: 1.1,
            volume,
            ..Default::default()
        };
        let change = Change {
            number: 1,
            operation: 0,
            body: ChangeBody::Deal {
                deal: Box::new(deal),
                position: Box::new(position),
                amounts: [0; AMOUNTS_SIZE],
            },
        };
        change.check(&|name| name == "EURUSD").is_ok()
    };
    assert!(check(1, 0, 3) && check(1, 1, 0) && check(1, 1, 2));
    assert!(!check(2, 0, 3) && !check(0, 1, 0));
    assert!(!check(1, 0, 0));
}
