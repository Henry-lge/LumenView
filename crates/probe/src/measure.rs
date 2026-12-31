//! Finds out what a real server puts into fields that nothing uses yet, and
//! whether it has an order book. It only reads. The output has no account
//! number and no money, the raw file is for this computer alone.
//!
//! The places of the fields of quotes and candles are known only from the
//! documentation of others, so they are a guess until a run confirms it. The
//! order book was measured with this in EURUSD.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lumenview_core::EnvLogin;
use lv_mt5::model::{AccountKind, Instrument, Timeframe};
use lv_mt5::wire::{
    BarQuestion, BarRecord, DepthRecord, QuoteRecord, SIDE_ASK, SIDE_BID, SIDE_CLEAR, STATE_CHANGE,
    STATE_CHANGE_ON_SECOND, STATE_CHECK, STATE_FIRST, command,
};
use lv_mt5::{DepthState, Event, Observer, Terminal};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

use crate::{Flags, Result, clock, login, now};

/// The order book is asked for only after ordinary quotes had their time.
const BEFORE_DEPTH: Duration = Duration::from_secs(60);
const LONGEST: u64 = 15;
/// A second symbol comes this often into the list of order books, and stays for so long.
const LIST_EVERY: Duration = Duration::from_secs(17);
const LIST_STAYS: Duration = Duration::from_secs(3);
const MOST_SYMBOLS: usize = 2;
/// Of the raw file, in bytes of messages.
const MOST_RAW: usize = 64 << 20;
const WANTED: [&str; 6] = ["US10Y", "10Y", "TNOTE", "VIX", "USDX", "DXY"];

const QUOTE_SIZE: usize = QuoteRecord::SIZE;
const CANDLE_SIZE: usize = BarRecord::SIZE;

#[derive(Default)]
struct Heap {
    quotes: Vec<Vec<u8>>,
    /// Command, code, body, and seconds since the begin.
    depth: Vec<(u16, u8, Vec<u8>, f64)>,
    /// When the list of order books changed, in seconds since the begin.
    lists: Vec<f64>,
    raw: Option<File>,
    written: usize,
}

impl Heap {
    fn keep(&mut self, at: f64, what: &str, cmd: u16, body: &[u8]) {
        let Some(file) = &mut self.raw else { return };
        self.written += body.len();
        if self.written > MOST_RAW {
            return;
        }
        let mut line = format!("{at:.3} {what} {cmd} {} ", body.len());
        for b in body {
            let _ = write!(line, "{b:02x}");
        }
        let _ = writeln!(file, "{line}");
    }
}

struct Tap {
    heap: Arc<Mutex<Heap>>,
    start: Instant,
}

impl Observer for Tap {
    fn unrequested(&self, command: u16, code: u8, body: &[u8]) {
        let at = self.start.elapsed().as_secs_f64();
        let mut heap = self.heap.lock().unwrap();
        match command {
            command::QUOTES => {
                heap.keep(at, "push", command, body);
                heap.quotes.push(body.to_vec());
            }
            command::SUBSCRIBE_DEPTH | command::DEPTH => {
                heap.keep(at, "push", command, body);
                heap.depth.push((command, code, body.to_vec(), at));
            }
            _ => {}
        }
    }
}

/// The server begins anew. Kind 1 without this is a comparison at a full second.
pub(crate) fn begins(r: &DepthRecord) -> bool {
    r.state == STATE_FIRST && r.levels.first().is_some_and(|l| l.side == SIDE_CLEAR)
}

/// Puts an order book together from its records, in raw numbers.
#[derive(Default)]
pub(crate) struct Book {
    state: Option<DepthState>,
    /// By side and price.
    pub(crate) levels: BTreeMap<(u8, i64), i64>,
    corrected: u32,
}

impl Book {
    pub(crate) fn state(&self) -> DepthState {
        self.state.unwrap_or(DepthState::Waiting)
    }

    fn doubt(&mut self) {
        self.state = self.state.map(|_| DepthState::Unknown);
    }

    pub(crate) fn apply(&mut self, r: &DepthRecord) {
        let before = (self.state() == DepthState::Live).then(|| self.levels.clone());
        let whole = matches!(r.state, STATE_FIRST | STATE_CHECK);
        let fits = match r.state {
            _ if whole => {
                self.levels.clear();
                self.add(r) && self.levels.values().all(|amount| *amount > 0)
            }
            STATE_CHANGE | STATE_CHANGE_ON_SECOND => before.is_some() && self.add(r),
            _ => false,
        };
        let differs = before.is_some_and(|before| before != self.levels);
        self.corrected += u32::from(fits && whole && !begins(r) && differs);
        self.state = Some(if fits { DepthState::Live } else { DepthState::Unknown });
    }

    /// Whether every level made sense.
    fn add(&mut self, r: &DepthRecord) -> bool {
        r.levels.iter().all(|l| match (l.side, l.amount) {
            (SIDE_CLEAR, _) => {
                self.levels.clear();
                true
            }
            (SIDE_ASK | SIDE_BID, 0) => self.levels.remove(&(l.side, l.price)).is_some(),
            (SIDE_ASK | SIDE_BID, amount) => {
                let sum = self.levels.entry((l.side, l.price)).or_default();
                *sum = sum.saturating_add(amount);
                *sum > 0
            }
            _ => false,
        })
    }

    /// Price and amount, the best ones first.
    fn best(&self, side: u8) -> Vec<(i64, i64)> {
        let mut all: Vec<_> = self.levels.iter().filter(|(at, _)| at.0 == side).map(|(at, n)| (at.1, *n)).collect();
        if side == SIDE_BID {
            all.reverse();
        }
        all.truncate(5);
        all
    }
}

fn kind(r: &DepthRecord) -> String {
    match r.state {
        STATE_FIRST => "Whole".into(),
        STATE_CHANGE => "Change".into(),
        STATE_CHANGE_ON_SECOND => "Change on the second".into(),
        STATE_CHECK => "Check".into(),
        other => format!("Kind {other}"),
    }
}

pub async fn run(flags: &Flags, env: EnvLogin) -> Result {
    let names = if flags.names.is_empty() { vec![flags.symbol.clone()] } else { flags.names.clone() };
    if names.len() > MOST_SYMBOLS {
        return Err("at most two symbols".into());
    }
    if !(2..=LONGEST).contains(&flags.minutes) {
        return Err("--minutes has to be between 2 and 15".into());
    }
    let raw = match &flags.raw {
        Some(path) => Some(OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?),
        None => None,
    };
    let start = Instant::now();
    let heap = Arc::new(Mutex::new(Heap { raw, ..Heap::default() }));
    let tap = Arc::new(Tap { heap: heap.clone(), start });
    let (lost, down) = watch::channel(false);
    let events = move |e| {
        if matches!(e, Event::Lost { .. } | Event::GaveUp { .. }) {
            lost.send_replace(true);
        }
        if let Event::Lost { .. } | Event::Back | Event::Replaced | Event::GaveUp { .. } = e {
            println!("[{:6.1} s] connection: {e:?}", start.elapsed().as_secs_f64());
        }
    };
    let client = login::connect_with(flags, env, events, Some(tap)).await?;
    let other = flags.change_list.as_deref().map(|name| Other { name, start, every: LIST_EVERY, stays: LIST_STAYS });
    let result = look(&client, &names, other, &heap, Duration::from_secs(60 * flags.minutes), down).await;
    client.close();
    result
}

/// A second symbol that comes into the list of order books and leaves again.
struct Other<'a> {
    name: &'a str,
    start: Instant,
    every: Duration,
    stays: Duration,
}

impl Other<'_> {
    /// Does not end by itself.
    async fn come_and_go(&self, client: &Terminal, names: &[String], heap: &Mutex<Heap>) {
        let follow = |names: Vec<&str>| {
            let at = self.start.elapsed().as_secs_f64();
            let mut heap = heap.lock().unwrap();
            heap.keep(at, "list", command::SUBSCRIBE_DEPTH, &[names.len() as u8]);
            heap.lists.push(at);
            drop(heap);
            client.follow_depth(names);
        };
        let own = || names.iter().map(String::as_str);
        loop {
            follow(own().chain([self.name]).collect());
            sleep(self.stays).await;
            follow(own().collect());
            sleep(self.every.saturating_sub(self.stays)).await;
        }
    }
}

async fn look(
    client: &Terminal,
    names: &[String],
    other: Option<Other<'_>>,
    heap: &Mutex<Heap>,
    length: Duration,
    mut down: watch::Receiver<bool>,
) -> Result {
    if client.refresh_account().await?.kind != AccountKind::Demo {
        return Err("not a demo account according to the server, nothing is measured".into());
    }
    let symbols = client.instruments();
    println!("\nSymbols for yields, VIX and dollar index");
    let found = matches(&symbols);
    found.iter().for_each(|s| println!("  {} | {} | {}", s.name, s.description, s.path));
    if found.is_empty() {
        println!("  nothing found among {} symbols", symbols.len());
    }
    let mut own = Vec::new();
    for name in names {
        own.push(client.instrument(name).ok_or_else(|| format!("{name} does not exist here"))?);
    }

    if let Some(o) = &other
        && (names.iter().any(|n| n == o.name) || client.instrument(o.name).is_none())
    {
        return Err(format!("{} does not exist here or is measured already", o.name).into());
    }

    println!("\nCandles M1, bytes 44 to 47");
    for s in &own {
        let (from, to) = (now() - 3 * 86_400, now() + 86_400);
        let request = BarQuestion {
            symbol: s.name.as_str().into(),
            timeframe: Timeframe::M1.number(),
            from: from as i32,
            to: to as i32,
        };
        let (_, body) = client.ask_raw(command::BARS, request.write()).await?;
        println!("  {}: {}", s.name, candles(&body));
        heap.lock().unwrap().keep(0.0, "answer", command::BARS, &body);
    }

    client.follow(names);
    let first = (length / 2).min(BEFORE_DEPTH);
    println!("\nRecording quotes for {} s, without an order", first.as_secs());
    if timeout(first, down.wait_for(|d| *d)).await.is_ok() {
        return Err("connection lost before market depth was subscribed to".into());
    }
    // Whether or not there is a book, quotes have to go on as before.
    let before = heap.lock().unwrap().quotes.len();
    println!("Subscribing to market depth (command 22), then waiting {} s", (length - first).as_secs());
    // Sent once and never again: after a break the program must not provoke
    // the next one, so it ends here and the client is told to forget it.
    client.follow_depth(names);
    let rest = length - first;
    // Without a change first, to have something to compare with.
    let calm = if other.is_some() { rest / 3 } else { rest };
    let mut broke = timeout(calm, down.wait_for(|d| *d)).await.is_ok();
    if let (Some(other), false) = (&other, broke) {
        println!("From now on {} comes into the list and leaves it again", other.name);
        broke = tokio::select! {
            r = timeout(rest - calm, down.wait_for(|d| *d)) => r.is_ok(),
            () = other.come_and_go(client, names, heap) => false,
        };
    }
    if broke {
        client.follow_depth([""; 0]);
        println!("ATTENTION: the connection broke after command 22. The measurement ends here.");
    } else {
        println!("\nRecords of each whole minute against the ticks of the M1 candle");
        for s in &own {
            let candles = client.bars(&s.name, Timeframe::M1, now() - 3600, now() + 86_400).await?;
            let volume: BTreeMap<i64, i64> = candles.iter().map(|c| (c.time, c.tick_volume)).collect();
            let seen = minutes(&heap.lock().unwrap().quotes, s.number);
            println!("  {}: {}", s.name, compared(&seen, &volume));
        }
    }

    let heap = heap.lock().unwrap();
    println!("\nQuotes, command 8: {before} messages before the subscription, {} after it", heap.quotes.len() - before);
    for s in &own {
        println!("  {}: {}", s.name, quotes(&heap.quotes, s));
    }
    println!("\nMarket depth, commands 22 and 23: {} messages", heap.depth.len());
    depth(&heap.depth, &heap.lists, &own).iter().for_each(|l| println!("  {l}"));
    println!("The list changed {} times", heap.lists.len());
    println!("\n[ok] only read, no order sent. Still connected: {}", client.online());
    Ok(())
}

/// Records of each minute that was heard from its begin to its end.
fn minutes(messages: &[Vec<u8>], id: u32) -> BTreeMap<i64, i64> {
    let mut n = BTreeMap::new();
    for r in messages.iter().flat_map(|b| b.as_chunks::<QUOTE_SIZE>().0).filter(|r| u32_at(&r[..], 0) == id) {
        *n.entry(i64::from(u32_at(&r[..], 4)) / 60 * 60).or_default() += 1;
    }
    n.pop_first();
    n.pop_last();
    n
}

fn compared(seen: &BTreeMap<i64, i64>, volume: &BTreeMap<i64, i64>) -> String {
    let line = |(at, n): (&i64, &i64)| match volume.get(at) {
        Some(v) => format!("{} {n} of {v}", clock(*at)),
        None => format!("{} {n}, no candle", clock(*at)),
    };
    if seen.is_empty() { "no whole minute".into() } else { seen.iter().map(line).collect::<Vec<_>>().join("; ") }
}

fn matches(all: &[Instrument]) -> Vec<&Instrument> {
    let hit = |s: &&Instrument| {
        let text = format!("{} {}", s.name, s.description).to_uppercase();
        WANTED.iter().any(|w| text.contains(w))
    };
    all.iter().filter(hit).take(20).collect()
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |v| u32::from_le_bytes(v.try_into().unwrap()))
}

fn i64_at(b: &[u8], at: usize) -> i64 {
    b.get(at..at + 8).map_or(0, |v| i64::from_le_bytes(v.try_into().unwrap()))
}

fn f64_at(b: &[u8], at: usize) -> f64 {
    f64::from_bits(i64_at(b, at) as u64)
}

/// How often each value occurs, the most frequent first.
fn counted<T: Ord + std::fmt::Debug>(all: impl Iterator<Item = T>) -> String {
    let mut n: BTreeMap<T, usize> = BTreeMap::new();
    all.for_each(|v| *n.entry(v).or_default() += 1);
    let kinds = n.len();
    let mut n: Vec<_> = n.into_iter().collect();
    n.sort_by_key(|x| std::cmp::Reverse(x.1));
    let list: Vec<String> = n.iter().take(6).map(|(v, n)| format!("{v:?}: {n}")).collect();
    format!("{}{}", list.join(", "), if kinds > 6 { format!(" and {} more", kinds - 6) } else { String::new() })
}

fn candles(body: &[u8]) -> String {
    let rest = body.len() % CANDLE_SIZE;
    let all = body.as_chunks::<CANDLE_SIZE>().0;
    let last = &all[all.len().saturating_sub(500)..];
    let values = counted(last.iter().map(|k| u32_at(k, 44) as i32));
    format!("{} candles, rest {rest} bytes, most frequent values of the last {} [{values}]", all.len(), last.len())
}

/// Assumed: fields at 8, last at 28, volume at 36, milliseconds at 44, flags at 48.
fn quotes(messages: &[Vec<u8>], s: &Instrument) -> String {
    let odd = messages.iter().filter(|b| b.len() % QUOTE_SIZE != 0).count();
    let own: Vec<&[u8; QUOTE_SIZE]> =
        messages.iter().flat_map(|b| b.as_chunks::<QUOTE_SIZE>().0).filter(|r| u32_at(&r[..], 0) == s.number).collect();
    let last: Vec<f64> = own.iter().map(|r| f64_at(&r[..], 28)).filter(|v| *v != 0.0).collect();
    let volume: Vec<i64> = own.iter().map(|r| i64_at(&r[..], 36)).filter(|v| *v != 0).collect();
    let ms: Vec<u32> = own.iter().map(|r| u32_at(&r[..], 44)).collect();
    let several = own.windows(2).filter(|w| u32_at(&w[0][..], 4) == u32_at(&w[1][..], 4)).count();
    let mut out = format!("{} records, {odd} messages of odd length", own.len());
    let _ = write!(out, "\n    field mask (8): [{}]", counted(own.iter().map(|r| u32_at(&r[..], 8))));
    let _ = write!(out, "\n    last (28): {} times set, latest {:?}", last.len(), last.last());
    let _ = write!(out, "\n    volume (36): {} times set [{}]", volume.len(), counted(volume.iter()));
    let _ = write!(
        out,
        "\n    milliseconds (44): {} times set, largest value {:?}, {} distinct",
        ms.iter().filter(|v| **v != 0).count(),
        ms.iter().max(),
        ms.iter().collect::<BTreeSet<_>>().len()
    );
    let _ = write!(out, "\n    flags (48): [{}]", counted(own.iter().map(|r| u16::from_le_bytes([r[48], r[49]]))));
    let _ = write!(out, "\n    follows the one before in the same second: {several}");
    out
}

/// What came about the order books. Everything readable is put together, as the program does it.
fn depth(all: &[(u16, u8, Vec<u8>, f64)], lists: &[f64], own: &[Instrument]) -> Vec<String> {
    if all.is_empty() {
        return vec![
            "No answer. Either the broker has no market depth for these symbols, or it understands the request \
             differently. This cannot tell the two apart."
                .into(),
        ];
    }
    let mut out = vec![format!("command, code, length: [{}]", counted(all.iter().map(|m| (m.0, m.1, m.2.len()))))];
    let told: Vec<_> =
        all.iter().filter(|m| m.0 == command::DEPTH).map(|m| (m, DepthRecord::read_all(&m.2).ok())).collect();
    let fits = told.iter().filter(|t| t.1.is_some()).count();
    out.push(format!("{fits} of {} messages with command 23 have the known layout", told.len()));
    for s in own {
        let (mut book, mut kinds, mut lost, mut odd) = (Book::default(), Vec::new(), 0, Vec::new());
        for ((_, _, _, at), records) in &told {
            let Some(records) = records else {
                book.doubt();
                continue;
            };
            for r in records.iter().filter(|r| r.symbol == s.number) {
                let (was, corrected) = (book.state(), book.corrected);
                book.apply(r);
                let unfit = was == DepthState::Live && book.state() != DepthState::Live;
                lost += usize::from(unfit);
                if unfit || book.corrected > corrected {
                    let what = if unfit { "did not fit" } else { "was different" };
                    let since = lists.iter().rfind(|l| *l <= at).map(|l| at - l);
                    let since = since.map_or("before any change of the list".into(), |s| {
                        format!("{s:.3} s after a change of the list")
                    });
                    odd.push(format!("  {} at {at:.3} s {what}, {since}", kind(r)));
                }
                kinds.push(kind(r));
            }
        }
        out.push(format!(
            "{}: records [{}], {lost} times something did not fit, {} checks differed, {:?} at the end",
            s.name,
            counted(kinds.iter()),
            book.corrected,
            book.state()
        ));
        out.append(&mut odd);
        out.push(format!("  latest bid {:?}, ask {:?}", book.best(SIDE_BID), book.best(SIDE_ASK)));
    }
    if let Some(((_, _, body, at), _)) = told.iter().find(|t| t.1.is_none()) {
        out.push(format!("begin of the first unreadable one at {at:.1} s: {:02x?}", &body[..body.len().min(64)]));
    }
    out
}

#[cfg(test)]
mod tests {
    use lv_mt5::model::Side;
    use mt5_sim::{Config as SimConfig, DepthKind, Level, Server, depth_message, depth_record};

    use super::*;

    #[tokio::test]
    async fn runs_against_the_simulator_and_only_on_demo_accounts() {
        for (account_kind, ok) in [(1, true), (0, false)] {
            let sim = Server::start(SimConfig { account_kind, ..SimConfig::demo(1000, "simulation") }).await.unwrap();
            let client = crate::simulated(&sim).await;
            let (_lost, down) = watch::channel(false);
            let heap = Mutex::default();
            let (every, stays) = (Duration::from_millis(60), Duration::from_millis(20));
            let other = Some(Other { name: "GBPUSD", start: Instant::now(), every, stays });
            let result = look(&client, &["EURUSD".into()], other, &heap, Duration::from_millis(400), down).await;
            assert_eq!(result.is_ok(), ok, "{result:?}");
            assert_eq!(heap.lock().unwrap().lists.len() > 1, ok);
            assert!(sim.trades().is_empty());
        }
    }

    #[test]
    fn only_whole_minutes_count() {
        let record = |at: u32| [&5u32.to_le_bytes()[..], &at.to_le_bytes(), &[0; QUOTE_SIZE - 8]].concat();
        let seen = minutes(&[50, 60, 70, 119, 130].map(record), 5);
        assert_eq!(seen, BTreeMap::from([(60, 3)]));
        assert!(compared(&seen, &BTreeMap::from([(60, 4)])).ends_with("3 of 4"));
    }

    #[test]
    fn order_books_are_put_together_and_what_is_unreadable_is_shown() {
        let symbol = |number| Instrument {
            name: "X".into(),
            description: String::new(),
            path: String::new(),
            number,
            digits: 2,
        };
        let said = |bodies: &[Vec<u8>]| {
            let all: Vec<_> = bodies.iter().map(|b| (command::DEPTH, 0, b.clone(), 61.0)).collect();
            depth(&all, &[60.5], &[symbol(5)])
        };
        let tell = |kind, levels: &[Level]| depth_message(&[depth_record(5, 7, kind, levels)]);
        let whole = tell(DepthKind::Whole, &[(Side::Buy, 99, 3), (Side::Sell, 101, 2)]);
        let change = tell(DepthKind::Change, &[(Side::Buy, 99, 1)]);
        let out = said(&[whole.clone(), change.clone()]);
        assert!(
            out[1].starts_with("2 of 2")
                && out[2].ends_with("0 times something did not fit, 0 checks differed, Live at the end"),
            "{out:?}"
        );
        assert_eq!((out[3].as_str(), out.len()), ("  latest bid [(99, 4)], ask [(101, 2)]", 4));
        // A level that was never told is a gap, and it is said when.
        let gone = tell(DepthKind::Change, &[(Side::Buy, 98, 0)]);
        let out = said(&[whole.clone(), gone]);
        assert_eq!(out[3], "  Change at 61.000 s did not fit, 0.500 s after a change of the list");
        // What cannot be read is shown, not guessed.
        let out = said(&[whole, vec![1; 30], change]);
        assert!(out[1].starts_with("2 of 3") && out[2].ends_with("Unknown at the end"), "{out:?}");
        assert!(out.last().unwrap().contains("61.0 s"), "{out:?}");
        assert!(depth(&[], &[], &[symbol(5)])[0].starts_with("No answer"));
    }

    #[test]
    fn unused_fields_of_quotes_and_candles() {
        let mut q = vec![0; 2 * QUOTE_SIZE];
        q[0] = 5;
        q[28..36].copy_from_slice(&1.5f64.to_le_bytes());
        q[36] = 9;
        q[44..46].copy_from_slice(&250u16.to_le_bytes());
        q[QUOTE_SIZE] = 6;
        let s = Instrument {
            name: "X".into(),
            description: "Dollar Index USDX".into(),
            path: String::new(),
            number: 5,
            digits: 2,
        };
        let said = quotes(&[q, vec![0; 7]], &s);
        for part in ["1 records, 1 messages", "last (28): 1 times set, latest Some(1.5)", "[9: 1]", "Some(250)"] {
            assert!(said.contains(part), "{part}: {said}");
        }
        assert_eq!(matches(std::slice::from_ref(&s)).len(), 1);
        let mut k = vec![0; 2 * CANDLE_SIZE + 3];
        k[44] = 12;
        assert!(candles(&k).starts_with("2 candles, rest 3 bytes") && candles(&k).contains("12: 1"));
    }
}
