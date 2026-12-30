use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lumenview_core::EnvLogin;
use lv_mt5::model::{Bar, DealEntry, DealKind, Quote, Timeframe};
use lv_mt5::wire::{
    DealRecord, History, HistoryQuestion, PositionRecord, TermsRecord, command, terms_question, units_to_lots,
};
use lv_mt5::{Event, Terminal};
use tokio::time::sleep;

use crate::{Flags, Result, clock, login, now};

const SECOND: &str = "GBPUSD";

/// Of a deal.
const SIZE: usize = DealRecord::SIZE;

type Log = Arc<Mutex<Vec<(Instant, Quote)>>>;

/// Measures how a real server behaves. It only reads, uses one connection at a
/// time and prints neither the account number nor the balance.
pub async fn run(flags: &Flags, env: EnvLogin) -> Result {
    let log = Log::default();
    let (sink, start) = (log.clone(), Instant::now());
    let client = login::connect(flags, env, move |e| {
        let after = start.elapsed().as_secs_f64();
        match e {
            Event::Quote(q) => sink.lock().unwrap().push((Instant::now(), q)),
            Event::Lost { reason } => println!("     connection lost after {after:.1} s: {reason}"),
            Event::Back => println!("     connection back after {after:.1} s"),
            Event::Replaced => {
                println!("     connection replaced after {after:.1} s, to be certain about the positions")
            }
            Event::GaveUp { reason } => println!("     connection given up after {after:.1} s: {reason}"),
            // Nobody asked for order books.
            Event::Depth { .. } => {}
            Event::AccountChanged => println!("     something on the account changed (event received)"),
        }
    })
    .await?;
    let result = check(&client, &log, flags).await;
    client.close();
    result
}

fn since(log: &Log, at: Instant, symbol: &str) -> Vec<Quote> {
    let log = log.lock().unwrap();
    log.iter().filter(|(t, q)| *t >= at && q.symbol == symbol).map(|(_, q)| q.clone()).collect()
}

fn last(candles: &[Bar]) -> String {
    candles.last().map_or_else(|| "-".into(), |c| clock(c.time))
}

async fn check(client: &Terminal, log: &Log, flags: &Flags) -> Result {
    let symbol = flags.symbol.as_str();
    println!("     Answer code of the login: {:?}", client.login_code());
    let start = Instant::now();
    client.follow([symbol]);
    let mut quote = client.await_price(symbol).await?;
    sleep(Duration::from_secs(4)).await;
    if let Some(q) = since(log, start, symbol).pop() {
        quote = q;
    }
    println!("\nClock (UTC now {})", clock(now()));
    let ahead = quote.time - quote.received_at / 1000;
    println!("  last tick, server time {}, offset to UTC {ahead:+} s", clock(quote.time));

    records(client, symbol).await?;
    if flags.records {
        return Ok(());
    }

    println!("\nCandles for each timeframe (end at UTC now / end 24 h later)");
    for tf in Timeframe::ALL {
        let (from, to) = (now() - 500 * tf.seconds(), now());
        let plain = client.bars(symbol, tf, from, to).await?;
        let wide = client.bars(symbol, tf, from, to + 86_400).await?;
        println!(
            "  {:<4} {:>4} until {} / {:>4} until {}",
            tf.name(),
            plain.len(),
            last(&plain),
            wide.len(),
            last(&wide)
        );
    }

    println!("\nOlder candles, M1");
    let day = 86_400;
    for (name, from, to) in [
        ("1 day, 7 days ago", now() - 8 * day, now() - 7 * day),
        ("30 days at once", now() - 30 * day, now() + day),
        ("1 day, 60 years ago", day, 2 * day),
    ] {
        let began = Instant::now();
        let got = client.bars(symbol, Timeframe::M1, from, to).await?;
        println!("  {name:<20} {:>6} candles in {} ms, until {}", got.len(), began.elapsed().as_millis(), last(&got));
    }
    if flags.candle {
        compare_candle(client, log, symbol).await?;
    }

    println!("\nSubscription test: after {symbol} only {SECOND}");
    client.follow([SECOND]);
    sleep(Duration::from_secs(1)).await;
    let mark = Instant::now();
    sleep(Duration::from_secs(5)).await;
    println!(
        "  ticks in 5 s: {symbol} {}, {SECOND} {}",
        since(log, mark, symbol).len(),
        since(log, mark, SECOND).len()
    );
    client.follow([symbol, SECOND]);

    println!("\nCutting the own connection");
    let mark = Instant::now();
    client.reconnect();
    while since(log, mark + Duration::from_millis(200), symbol).is_empty() {
        if mark.elapsed() > Duration::from_secs(45) {
            return Err("no quotes came any more after the cut".into());
        }
        sleep(Duration::from_millis(50)).await;
    }
    println!("  first quote afterwards after {:.1} s", mark.elapsed().as_secs_f64());
    println!("\n[ok] live check done, no order sent");
    Ok(())
}

/// Looks at fields whose meaning is only suspected.
async fn records(client: &Terminal, symbol: &str) -> Result {
    let u32_at = |b: &[u8], at: usize| b.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let u64_at = |b: &[u8], at: usize| b.get(at..at + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
    println!("\nRecords");
    let (_, account) = client.ask_raw(command::ACCOUNT, vec![]).await?;
    println!(
        "  account {} bytes, supposed margin mode (0 netting, 1 exchange, 2 hedging): {:?}",
        account.len(),
        u32_at(&account, 744)
    );
    let number = client.instrument(symbol).ok_or("unknown symbol")?.number;
    let (_, spec) = client.ask_raw(command::TERMS, terms_question(number)).await?;
    let record = spec.get(4..).unwrap_or_default();
    let f64_at = |at| u64_at(record, at).map(f64::from_bits);
    let lots = |at| u64_at(record, at).map(units_to_lots);
    println!("  {symbol} {} bytes, contract size {:?}, point {:?}", spec.len(), f64_at(1456), f64_at(1396));
    println!(
        "  supposed: trade mode {:?}, lots min {:?}, max {:?}, step {:?}",
        u32_at(record, 1800),
        lots(1872),
        lots(1880),
        lots(1888)
    );
    trade_fields(client, &account, record).await?;
    let now_open = client.holdings().await?;
    let (positions, orders) = (now_open.positions, now_open.orders);
    let known = positions.iter().all(|p| client.instrument(&p.symbol).is_some() && p.open_price > 0.0 && p.lots > 0.0);
    let known = known && orders.iter().all(|o| client.instrument(&o.symbol).is_some() && o.price > 0.0);
    println!("  {} positions and {} open orders, all fields plausible: {known}", positions.len(), orders.len());
    let deals = client.deals(now() - 7 * 86_400, now() + 86_400).await?;
    deal_layout(client).await?;
    let trades: Vec<_> = deals.iter().filter(|d| matches!(d.kind, DealKind::Trade(_))).collect();
    let known = trades.iter().all(|d| {
        client.instrument(&d.symbol).is_some() && d.price.is_some() && d.lots > 0.0 && d.entry != DealEntry::Unknown
    });
    println!("  {} deals in 7 days, all fields plausible: {known}", trades.len());
    Ok(())
}

/// The fields that decide whether and how orders are sent. No amounts.
async fn trade_fields(client: &Terminal, account: &[u8], spec: &[u8]) -> Result {
    let word = |b: &[u8], at: usize| b.get(at..at + 4).map_or(u32::MAX, |b| u32::from_le_bytes(b.try_into().unwrap()));
    let long = |b: &[u8], at: usize| b.get(at..at + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()));
    let real = |b: &[u8], at: usize| f64::from_bits(long(b, at));
    println!(
        "  kind of account {:?} (0 real, 1 demo, 2 contest), flags {:#x}, credit equals 0: {}",
        account.first(),
        word(account, 1),
        real(account, 17) == 0.0
    );
    println!(
        "  execution {} (1 instant, 2 market, 3 exchange), filling {:#x}, expiry {:#x}, order types {:#x}, smallest distance {} points",
        word(spec, 1812),
        word(spec, 1816),
        word(spec, 1820),
        word(spec, 1824),
        word(spec, 1804)
    );
    println!(
        "  calculation {}, tick size {}, tick value {}, profit currency as expected: {}",
        word(spec, 1468),
        real(spec, 1448),
        real(spec, 1440),
        TermsRecord::read(spec).is_some_and(|t| t.profit_currency.as_str() == "USD")
    );
    let (_, body) = client.ask_raw(command::OPEN_LIST, vec![]).await?;
    let count = word(&body, 0) as usize;
    let list = body.get(4..).unwrap_or_default();
    let positions: Vec<_> = list.as_chunks::<{ PositionRecord::SIZE }>().0.iter().take(count).collect();
    let longs = |at| positions.iter().map(|p| long(&p[..], at)).collect::<HashSet<_>>().len();
    let words = |at| positions.iter().map(|p| word(&p[..], at)).collect::<HashSet<_>>();
    println!(
        "  {} positions, distinct values: 0 {}, 8 {}, 172 {}, 180 {}; 264 {:?}, 268 {:?}",
        positions.len(),
        longs(0),
        longs(8),
        longs(172),
        longs(180),
        words(264),
        words(268)
    );
    let zero = |at| positions.iter().filter(|p| long(&p[..], at) == 0).count();
    println!("    of these 0: 172 {}, 180 {}, prices at 140 {}, 148 {}", zero(172), zero(180), zero(140), zero(148));
    Ok(())
}

/// The shape of the deal list, in numbers of deals and no amounts.
async fn deal_layout(client: &Terminal) -> Result {
    let request = HistoryQuestion { from: (now() - 7 * 86_400) as u32, to: (now() + 86_400) as u32 };
    let (_, body) = client.ask_raw(command::HISTORY, request.write()).await?;
    let count = body.get(..4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap())) as usize;
    let rest = body.len() as i64 - 4 - (count * SIZE) as i64;
    println!("  deal list: {count} entries of {SIZE} bytes, then {rest} bytes");
    let list = body.get(4..).unwrap_or_default();
    // Only an opening deal can be a position's first one, and only a closing
    // deal has a profit. That tells which field is which.
    let mut seen = HashSet::new();
    let mut groups = BTreeMap::<(u32, u32), [usize; 3]>::new();
    let mut records: Vec<_> = list.as_chunks::<SIZE>().0.iter().take(count).collect();
    let u32_at = |r: &[u8; SIZE], at: usize| u32::from_le_bytes(r[at..at + 4].try_into().unwrap());
    records.sort_by_key(|r| (u32_at(r, 80), u32_at(r, 0)));
    for r in records {
        let group = groups.entry((u32_at(r, 152), u32_at(r, 156))).or_default();
        group[0] += 1;
        group[1] += usize::from(r[200..208] != [0; 8]);
        group[2] += usize::from(seen.insert(&r[248..256]));
    }
    for ((a, b), [all, profit, first]) in groups {
        println!(
            "    field 152 = {a}, field 156 = {b}: {all} deals, {profit} with profit or loss, {first} the first of their position"
        );
    }
    let mut close_by = BTreeMap::<u64, Vec<DealRecord>>::new();
    for d in History::read(&body)?.deals.into_iter().filter(|d| d.entry == 3) {
        close_by.entry(d.order).or_default().push(d);
    }
    let fits = |d: &[DealRecord]| match d {
        [a, b] => a.position != b.position && a.kind != b.kind && a.symbol == b.symbol && a.time == b.time,
        _ => false,
    };
    let one_result = close_by.values().filter(|d| d.iter().filter(|d| d.profit != 0.0).count() <= 1).count();
    println!(
        "  close by: {} orders, {} of them with exactly two fitting deals, {one_result} with at most one result",
        close_by.len(),
        close_by.values().filter(|d| fits(d)).count(),
    );
    Ok(())
}

/// Builds one complete M1 candle from bid ticks and compares it with the
/// server's version.
async fn compare_candle(client: &Terminal, log: &Log, symbol: &str) -> Result {
    println!("\nM1 candle from bid ticks against the candle of the server");
    let mark = Instant::now();
    sleep(Duration::from_secs(125)).await;
    let ticks = since(log, mark, symbol);
    let Some(first) = ticks.first() else {
        println!("  no ticks received");
        return Ok(());
    };
    let minute = first.time / 60 * 60 + 60;
    let bids: Vec<f64> = ticks.iter().filter(|q| q.time / 60 * 60 == minute).filter_map(|q| q.bid).collect();
    let (high, low) = (bids.iter().copied().fold(f64::MIN, f64::max), bids.iter().copied().fold(f64::MAX, f64::min));
    println!("  ticks   {:?} {high} {low} {:?}, {} ticks", bids.first(), bids.last(), bids.len());
    for c in client.bars(symbol, Timeframe::M1, minute, minute).await? {
        println!("  server  {} {} {} {}, {} ticks", c.open, c.high, c.low, c.close, c.tick_volume);
    }
    Ok(())
}
