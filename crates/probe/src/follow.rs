//! Writes down what a real server says while positions change. It only reads.
//! The output has no account number and no money, the raw file is for this
//! computer alone.

use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lumenview_core::EnvLogin;
use lumenview_core::diagnosis::{changes, lines, list};
use lv_mt5::wire::{DealRecord, History, HistoryQuestion, OpenList, command, units_to_lots};
use lv_mt5::{Event, Observer, Terminal};
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::{Flags, Result, clock, login, now};

const POLL: Duration = Duration::from_secs(10);
/// Rest after a change before a new login looks at the same things.
const SETTLED: Duration = Duration::from_secs(25);
/// All of them together, the first one included.
const MAX_LOGINS: u32 = 4;
const BETWEEN_LOGINS: Duration = Duration::from_secs(45);

type Raw = Arc<Mutex<Option<File>>>;

/// A message that nobody asked for.
struct Message {
    command: u16,
    code: u8,
    body: Vec<u8>,
}

struct Tap {
    raw: Raw,
    start: Instant,
    messages: mpsc::UnboundedSender<Message>,
}

impl Observer for Tap {
    fn unrequested(&self, command: u16, code: u8, body: &[u8]) {
        if !matches!(command, command::QUOTES | command::HEARTBEAT) {
            keep(&self.raw, self.start, "push", command, body);
            let _ = self.messages.send(Message { command, code, body: body.to_vec() });
        }
    }
}

fn keep(raw: &Raw, start: Instant, what: &str, cmd: u16, body: &[u8]) {
    let Some(file) = &mut *raw.lock().unwrap() else { return };
    let mut line = format!("{:.3} {what} {cmd} {} ", start.elapsed().as_secs_f64(), body.len());
    for b in body {
        let _ = write!(line, "{b:02x}");
    }
    let _ = writeln!(file, "{line}");
}

pub async fn run(flags: &Flags, env: EnvLogin) -> Result {
    let start = Instant::now();
    let raw = match &flags.raw {
        Some(path) => Some(OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?),
        None => None,
    };
    let raw: Raw = Arc::new(Mutex::new(raw));
    let (tx, messages) = mpsc::unbounded_channel();
    let tap = Arc::new(Tap { raw: raw.clone(), start, messages: tx });
    let events = move |e| {
        if let Event::Lost { .. } | Event::Back | Event::Replaced | Event::GaveUp { .. } = e {
            println!("[{:6.1} s] Connection: {e:?}", start.elapsed().as_secs_f64());
        }
    };
    let client = login::connect_with(flags, env, events, Some(tap)).await?;
    // As the program does it. Perhaps the server tells more to those who listen.
    client.follow([&flags.symbol]);
    let mut look = Look { client: &client, raw, start, seen: Seen::default() };
    let result = look.follow(messages, Duration::from_secs(flags.minutes * 60)).await;
    client.close();
    result
}

/// The answers to 3, 4 and 5 of one moment.
#[derive(Default, Clone, PartialEq)]
struct Seen {
    account: Vec<u8>,
    list: Vec<u8>,
    deals: Vec<u8>,
}

struct Look<'a> {
    client: &'a Terminal,
    raw: Raw,
    start: Instant,
    seen: Seen,
}

fn ours(comment: &str) -> bool {
    comment.starts_with("TU") || comment.starts_with("TA")
}

/// What only changes if somebody trades, unlike prices and profits.
fn essence(body: &[u8]) -> Vec<String> {
    let mut lines = list(body);
    // The first one has only sizes. They tell something if nothing else can be read.
    if OpenList::read(body).is_ok() {
        lines.remove(0);
    }
    lines
}

fn deal(d: &DealRecord) -> String {
    format!(
        "Deal {}: order {}, position {}, {} kind {} entry {}, {} lots at {}, magic {}, comment {:?}, {}",
        d.ticket,
        d.order,
        d.position,
        d.symbol.as_str(),
        d.kind,
        d.entry,
        units_to_lots(d.volume),
        d.price,
        d.magic,
        d.comment.as_str(),
        clock(d.time.into())
    )
}

/// Where a message has something in it, and where known numbers and names are.
fn structure(r: &Message, tickets: &[u64], symbols: &[String]) -> String {
    let b = &r.body;
    let mut used = Vec::<(usize, usize)>::new();
    for (i, _) in b.iter().enumerate().filter(|(_, v)| **v != 0) {
        match used.last_mut() {
            // Doubles and wide text have zeros in between.
            Some((_, end)) if i <= *end + 4 => *end = i,
            _ => used.push((i, i)),
        }
    }
    let mut out = format!("Command {}, code {}, {} bytes, used {used:?}", r.command, r.code, b.len());
    for (at, w) in b.windows(8).enumerate() {
        let v = u64::from_le_bytes(w.try_into().unwrap());
        if tickets.contains(&v) {
            let _ = write!(out, "; ticket {v} at {at}");
        }
    }
    for s in symbols {
        let wide: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        for (at, _) in b.windows(wide.len()).enumerate().filter(|(_, w)| **w == *wide) {
            let _ = write!(out, "; {s} at {at}");
        }
    }
    if let Some(head) = b.get(..b.len().min(8)) {
        let _ = write!(out, "; begins with {head:02x?}");
    }
    out
}

fn differences(a: &[u8], b: &[u8]) -> Vec<usize> {
    a.iter().zip(b).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect()
}

impl Look<'_> {
    fn deals(&self) -> Vec<DealRecord> {
        History::read(&self.seen.deals).map(|h| h.deals).unwrap_or_default()
    }

    async fn ask(&self, command: u16, body: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.client.ask_raw(command, body).await?.1)
    }

    fn say(&self, text: &str) {
        println!("[{:6.1} s] {text}", self.start.elapsed().as_secs_f64());
    }

    async fn read(&self) -> Result<Seen> {
        let range = HistoryQuestion { from: (now() - 2 * 86_400) as u32, to: (now() + 86_400) as u32 };
        let seen = Seen {
            account: self.ask(command::ACCOUNT, vec![]).await?,
            list: self.ask(command::OPEN_LIST, vec![]).await?,
            deals: self.ask(command::HISTORY, range.write()).await?,
        };
        for (command, body) in
            [(command::ACCOUNT, &seen.account), (command::OPEN_LIST, &seen.list), (command::HISTORY, &seen.deals)]
        {
            keep(&self.raw, self.start, "answer", command, body);
        }
        Ok(seen)
    }

    /// Reads all three and tells what is different. Whether somebody traded.
    async fn compare(&mut self, why: &str) -> Result<bool> {
        let new = self.read().await?;
        let old = std::mem::replace(&mut self.seen, new);
        let new = &self.seen;
        if old == *new {
            return Ok(false);
        }
        self.say(&format!("Change seen ({why})"));
        if old.account != new.account {
            println!("    Account differs, at {:?}", differences(&old.account, &new.account));
        }
        // The market price in it moves all the time on some servers.
        if old.list != new.list {
            list(&new.list).iter().for_each(|l| println!("    {l}"));
        }
        let before: Vec<u64> =
            History::read(&old.deals).map_or_else(|_| vec![], |h| h.deals.iter().map(|d| d.ticket).collect());
        for d in self.deals().iter().filter(|d| !before.contains(&d.ticket)) {
            println!("    New {}", deal(d));
        }
        Ok(old.deals != new.deals || essence(&old.list) != essence(&new.list))
    }

    async fn follow(&mut self, mut messages: mpsc::UnboundedReceiver<Message>, length: Duration) -> Result {
        self.seen = self.read().await?;
        list(&self.seen.list).iter().for_each(|l| println!("{l}"));
        let deals = self.deals();
        println!("{} entries in the history of the last 2 days, by LumenView:", deals.len());
        let own: Vec<u64> = deals.iter().filter(|d| ours(&d.comment)).map(|d| d.position).collect();
        deals.iter().filter(|d| own.contains(&d.position)).for_each(|d| println!("  {}", deal(d)));
        if length.is_zero() {
            println!("[ok] Only read, no order sent");
            return Ok(());
        }

        println!("\nReady. This writes down {} minutes and sends no order.", length.as_secs() / 60);
        let (mut logins, mut last_login) = (1, Instant::now());
        // When something last changed that no new login has looked at yet.
        let mut open: Option<Instant> = None;
        let mut announced = 0;
        while self.start.elapsed() < length {
            let changed = match timeout(POLL, messages.recv()).await {
                Ok(None) => break,
                Err(_) => self.compare("regular reading").await?,
                Ok(Some(first)) => {
                    let mut all = vec![first];
                    while let Ok(Some(r)) = timeout(Duration::from_millis(300), messages.recv()).await {
                        all.push(r);
                    }
                    let mut tickets: Vec<u64> =
                        self.deals().iter().rev().take(10).flat_map(|d| [d.ticket, d.order, d.position]).collect();
                    let changed = self.compare("after a message").await?;
                    let new = self.deals();
                    tickets.extend(new.iter().rev().take(4).flat_map(|d| [d.ticket, d.order, d.position]));
                    tickets.extend(
                        all.iter().filter_map(|r| Some(u64::from_le_bytes(r.body.get(268..276)?.try_into().ok()?))),
                    );
                    tickets.retain(|t| *t != 0);
                    tickets.sort_unstable();
                    tickets.dedup();
                    let symbols: Vec<String> =
                        new.iter().map(|d| d.symbol.to_string()).filter(|s| !s.is_empty()).collect();
                    let symbols = std::collections::BTreeSet::from_iter(symbols).into_iter().collect::<Vec<_>>();
                    for r in &all {
                        self.say(&format!("Message: {}", structure(r, &tickets, &symbols)));
                        if r.command == command::CHANGES {
                            changes(&r.body).iter().for_each(|l| println!("    read: {l}"));
                        }
                    }
                    announced += all.len();
                    if !changed {
                        println!("    List and history have not changed after it");
                    }
                    true
                }
            };
            if changed {
                open = Some(Instant::now());
            }
            let due = open.is_some_and(|t| t.elapsed() >= SETTLED) && last_login.elapsed() >= BETWEEN_LOGINS;
            if due && logins < MAX_LOGINS {
                (logins, last_login, open) = (logins + 1, Instant::now(), None);
                self.fresh().await?;
            }
        }
        if open.is_some() && logins < MAX_LOGINS {
            logins += 1;
            self.fresh().await?;
        }
        println!("\n[ok] Done, {announced} messages, {logins} logins, no order sent");
        Ok(())
    }

    /// Logs in again and compares the new session with the old one.
    async fn fresh(&mut self) -> Result {
        let old = self.read().await?;
        // What the program would show, kept up to date by the messages.
        let kept = self.client.holdings_now();
        self.client.reconnect();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let new = self.read().await?;
        self.say("Logged in again, compared with the old session");
        let current = self.client.holdings_now();
        match (&kept, &current) {
            (Ok(kept), Ok(current)) if lines(kept) == lines(current) => {
                println!("    The state kept up to date equals the new login: yes ({} entries)", lines(kept).len());
            }
            (kept, current) => {
                println!("    The state kept up to date equals the new login: NO");
                for (name, state) in [("kept", kept), ("new", current)] {
                    match state {
                        Ok(state) => lines(state).iter().for_each(|l| println!("      {name}: {l}")),
                        Err(e) => println!("      {name}: {e}"),
                    }
                }
            }
        }
        let (a, b) = (list(&old.list), list(&new.list));
        println!("    List equal: {}", a == b);
        if a != b {
            a.iter().for_each(|l| println!("    old {l}"));
            b.iter().for_each(|l| println!("    new {l}"));
        }
        println!("    History equal: {}, account equal: {}", old.deals == new.deals, old.account == new.account);
        self.seen = new;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_tells_where_things_are() {
        let mut body = vec![0; 40];
        body[8..16].copy_from_slice(&900_001u64.to_le_bytes());
        for (at, unit) in "EURUSD".encode_utf16().enumerate() {
            body[20 + 2 * at..22 + 2 * at].copy_from_slice(&unit.to_le_bytes());
        }
        let text = structure(&Message { command: 10, code: 0, body }, &[900_001], &["EURUSD".into()]);
        assert!(text.contains("40 bytes") && text.contains("900001 at 8") && text.contains("EURUSD at 20"), "{text}");
    }
}
