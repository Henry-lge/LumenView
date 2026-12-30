//! Writes down what the server says about positions and orders, and what became
//! of our own orders, to compare it later with what the interface showed. It
//! has no account number, no balance and no password. The file stays on this
//! computer.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use lumenview_api::{OrderResult, Result as ApiResult};
use time::OffsetDateTime;
use time::macros::format_description;

use crate::api::from_mt5;
use crate::app::App;
use crate::mt5::wire::{self, Change, ChangeBody, OpenList, OrderRecord, PositionRecord, command};
use crate::mt5::{Heard, Holdings, PendingOrder, Position, Side, Stop};

const NAME: &str = "diagnosis.txt";
const OLD: &str = "diagnosis.old.txt";
/// Then a new file begins, and only the one before is kept.
const MAX_BYTES: u64 = 2_000_000;

/// Takes one line at a time.
pub type Sink = Arc<dyn Fn(&str) + Send + Sync>;

/// Takes a list of positions that nobody can read, as the server sent it. It
/// has amounts of money in it.
pub type RawSink = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// Appends to a file in this folder. Trouble with it must not disturb trading.
pub(crate) fn file(dir: &Path) -> Sink {
    let (path, old) = (dir.join(NAME), dir.join(OLD));
    let open: Mutex<Option<File>> = Mutex::new(None);
    Arc::new(move |line| {
        let mut file = open.lock().unwrap();
        if file.as_ref().and_then(|f| f.metadata().ok()).is_none_or(|m| m.len() > MAX_BYTES) {
            *file = begin(&path, &old);
        }
        if let Some(f) = &mut *file {
            let _ = writeln!(f, "{} {line}", stamp());
        }
    })
}

fn begin(path: &PathBuf, old: &PathBuf) -> Option<File> {
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        fs::rename(path, old).ok()?;
    }
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).ok()
}

/// UTC by this computer's clock.
fn stamp() -> String {
    let format = format_description!("[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:3]");
    OffsetDateTime::now_utc().format(format).unwrap_or_default()
}

pub(crate) fn heard(sink: &Sink, raw: Option<&RawSink>, what: &Heard) {
    match what {
        Heard::LoggedIn(command::LOGIN, 0) => {}
        Heard::LoggedIn(command, code) => sink(&format!("Login answered with command {command}, code {code}")),
        Heard::Listed(body) => {
            sink("Logged in again");
            list(body).iter().for_each(|l| sink(l));
            if let (Some(raw), Err(_)) = (raw, OpenList::read(body)) {
                raw(body);
            }
        }
        Heard::Pushed(command::CHANGES, body) => {
            sink(&format!("Command 10, {} bytes", body.len()));
            changes(body).iter().for_each(|l| sink(&format!("  {l}")));
        }
        Heard::Pushed(command::TRADE_RESULT, body) => sink(&trade(body)),
        Heard::Pushed(..) => {}
        Heard::Doubted(why) => sink(&format!("State unclear: {why}")),
    }
}

/// What the history has besides deals of positions. No amounts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Past {
    pub deposits: usize,
    pub withdrawals: usize,
    /// Tickets of the orders that ended without being executed at all.
    pub deleted: Vec<String>,
}

/// Between two seconds of the server's clock.
pub async fn past(app: &App, a: &str, from: i64, to: i64) -> ApiResult<Past> {
    /// The kind of a deal that is a payment.
    const PAYMENT: u32 = 2;
    let history = app.online(a)?.past(from, to).await.map_err(from_mt5)?;
    let payments = |ok: fn(f64) -> bool| history.deals.iter().filter(|d| d.kind == PAYMENT && ok(d.profit)).count();
    let unfilled = history.orders.iter().filter(|o| o.position == 0 && o.volume_open == o.volume_start);
    Ok(Past {
        deposits: payments(|p| p > 0.0),
        withdrawals: payments(|p| p < 0.0),
        deleted: unfilled.map(|o| o.ticket.to_string()).collect(),
    })
}

pub(crate) fn result(sink: &Sink, what: &str, r: &ApiResult<OrderResult>) {
    sink(&match r {
        Ok(r) => format!("{what}: {}", result_line(r)),
        Err(e) => format!("{what}: nothing sent, {:?}: {}", e.code, e.message),
    });
}

pub fn result_line(r: &OrderResult) -> String {
    let ticket = r.ticket.as_deref().unwrap_or("-");
    format!("{:?}, code {:?}, ticket {ticket}, {:?} lots at {:?}", r.status, r.retcode, r.volume, r.price)
}

fn position(p: &Position) -> String {
    format!(
        "Position {} {} {:?} {} lots, price {}, SL {:?}, TP {:?}",
        p.ticket, p.symbol, p.side, p.lots, p.open_price, p.stop_loss, p.take_profit
    )
}

fn order(o: &PendingOrder) -> String {
    format!(
        "Order {} {} {:?} {} lots, price {}, limit {:?}, SL {:?}, TP {:?}",
        o.ticket, o.symbol, o.kind, o.lots_open, o.price, o.limit_price, o.stop_loss, o.take_profit
    )
}

/// Positions and orders in short lines, without money.
pub fn lines(now: &Holdings) -> Vec<String> {
    now.positions.iter().map(position).chain(now.orders.iter().map(order)).collect()
}

fn stop(price: f64) -> Stop {
    match price {
        0.0 => Stop::None,
        p if p.is_finite() && p > 0.0 => Stop::At(p),
        _ => Stop::Unknown,
    }
}

fn position_record(p: &PositionRecord) -> String {
    let side = if p.side == 0 { Side::Buy } else { Side::Sell };
    let (lots, sl, tp) = (wire::units_to_lots(p.volume), stop(p.stop_loss), stop(p.take_profit));
    format!(
        "Position {} {} {side:?} {lots} lots, price {}, SL {sl:?}, TP {tp:?}",
        p.ticket,
        p.symbol.as_str(),
        p.open_price
    )
}

fn order_record(o: &OrderRecord) -> String {
    let (lots, sl, tp) = (wire::units_to_lots(o.volume_open), stop(o.stop_loss), stop(o.take_profit));
    format!(
        "Order {} {} kind {} {lots} lots, price {}, limit {}, SL {sl:?}, TP {tp:?}",
        o.ticket,
        o.symbol.as_str(),
        o.kind,
        o.price,
        o.limit_price
    )
}

fn word(body: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(body.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// Where servers may put the zero bytes of a list, see `docs/interface.md`.
#[derive(Debug, Clone, Copy)]
enum Layout {
    Between,
    End,
    BetweenAndEnd,
    EndForAll,
    Without,
}

/// The layouts that fit a list to its last byte.
fn layouts(body: &[u8]) -> Vec<Layout> {
    const ZEROS: usize = 12;
    let fits = |layout: &Layout| {
        let positions = word(body, 0)? as usize;
        let end = positions.checked_mul(PositionRecord::SIZE)?.checked_add(4)?;
        let own = positions * ZEROS;
        let between = if matches!(layout, Layout::Between | Layout::BetweenAndEnd) { own } else { 0 };
        let orders = word(body, end.checked_add(between)?)? as usize;
        let after = match layout {
            Layout::Between | Layout::Without => 0,
            Layout::End => own,
            Layout::BetweenAndEnd => orders.checked_mul(ZEROS)?,
            Layout::EndForAll => orders.checked_mul(ZEROS)?.checked_add(own)?,
        };
        let records = orders.checked_mul(OrderRecord::SIZE)?.checked_add(end + between + 4)?;
        let whole = records.checked_add(after)? == body.len();
        (whole && body[end..end + between].iter().chain(&body[records..]).all(|b| *b == 0)).then_some(())
    };
    let all = [Layout::Between, Layout::End, Layout::BetweenAndEnd, Layout::EndForAll, Layout::Without];
    all.into_iter().filter(|l| fits(l).is_some()).collect()
}

/// The list as the server sent it, and in which ways it can be read.
pub fn list(body: &[u8]) -> Vec<String> {
    let count = word(body, 0).unwrap_or(0);
    let read = OpenList::read(body);
    let orders = read.as_ref().map_or("?".into(), |l| l.orders.len().to_string());
    let mut out = vec![format!(
        "List: {} bytes, {count} positions, {orders} orders, fitting layouts: {:?}",
        body.len(),
        layouts(body),
    )];
    match read {
        Ok(list) => {
            let lines = list.positions.iter().map(position_record).chain(list.orders.iter().map(order_record));
            out.extend(lines.map(|l| format!("  {l}")));
        }
        Err(_) => out.push("  UNREADABLE".into()),
    }
    out
}

/// What a message about a change was read as.
pub fn changes(body: &[u8]) -> Vec<String> {
    let Ok(all) = wire::read_changes(body) else {
        let head: Vec<_> = (0..3).map(|i| word(body, i * 4).unwrap_or(0)).collect();
        return vec![format!("UNREADABLE, begins with {head:?}")];
    };
    let line = |change: &Change| {
        let what = match &change.body {
            ChangeBody::Order(o) if change.operation == 2 => format!("Order {} no longer open", o.ticket),
            ChangeBody::Order(o) => format!("open: {}", order_record(o)),
            ChangeBody::Finished(o) => format!("Order {} now in the history", o.ticket),
            ChangeBody::Deal { deal, .. } if change.operation == 0 && !deal.is_trade() => {
                "no position concerned".into()
            }
            ChangeBody::Deal { deal, position, .. } if position.volume == 0 => {
                format!("Position {} closed by deal {}", position.ticket, deal.ticket)
            }
            ChangeBody::Deal { deal, position, .. } => {
                let by = Some(deal.ticket).filter(|t| *t != 0);
                format!("{}, by deal {by:?}", position_record(position))
            }
        };
        format!("Kind {}, operation {}, number {}: {what}", change.body.kind(), change.operation, change.number)
    };
    all.iter().map(line).collect()
}

fn trade(body: &[u8]) -> String {
    let Ok((asked, r)) = wire::read_result(body) else {
        return format!("Command 19, {} bytes, UNREADABLE", body.len());
    };
    format!(
        "Command 19: code {}, action {}, order {}, position {}, price {}, limit {}, SL {}, TP {}, result ticket {:?}, deal {:?}",
        r.code,
        asked.action,
        asked.order,
        asked.position,
        asked.price,
        asked.limit_price,
        asked.stop_loss,
        asked.take_profit,
        r.order,
        r.deal
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_can_read_is_named() {
        let lines = list(&[0; 8]);
        assert!(lines.len() == 1 && lines[0].contains("0 positions, 0 orders, fitting layouts: [Between, "));
        assert_eq!(list(&[255; 9])[1], "  UNREADABLE");
        assert_eq!(changes(&[1; 4]), ["UNREADABLE, begins with [16843009, 0, 0]"]);
        assert!(trade(&[0; 8]).contains("UNREADABLE"));
    }

    #[test]
    fn a_large_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(NAME), vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        file(dir.path())("new");
        assert!(fs::read_to_string(dir.path().join(NAME)).unwrap().ends_with(" new\n"));
        assert!(fs::metadata(dir.path().join(OLD)).unwrap().len() > MAX_BYTES);
    }
}
