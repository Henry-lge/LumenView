//! Ticks from files that the user has downloaded, as HistData offers them:
//! `20120201 000003660,1.306600,1.306770,0` for time, bid, ask and volume.
//! <https://www.histdata.com/f-a-q/data-files-detailed-specification/>
//!
//! Their volume is always 0 and means nothing, so it is left out. They get a
//! source of their own and never mix with those of a broker. Its clock is UTC.

use std::collections::BTreeMap;
use std::io;

use lumenview_api::{Missed, Tick};
use serde::{Deserialize, Serialize};

use crate::block::{self, Span};
use crate::clock::{DAY, HOUR, MINUTE, weekday};
use crate::{Archive, day_file, lock, ticks_of};

/// The source of the imported ticks.
pub const HISTDATA: &str = "import/histdata";
/// Broken lines that are named, and gaps that are listed.
const NAMED: usize = 100;
/// A longer time without a tick is told to the user.
const PAUSE: i64 = 5 * MINUTE;
/// Two files that follow each other, for example two months.
const NEXT: i64 = HOUR;

/// The clock that the times in the files are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Zone {
    /// Five hours behind UTC all year, as HistData says: Eastern Standard Time without daylight saving.
    Est,
    Utc,
}

/// What a file has, before anything is stored.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    pub ticks: usize,
    /// Times of the first and the last one in UTC.
    pub first: Option<i64>,
    pub last: Option<i64>,
    /// How many lines make no sense or go back in time. They are left out.
    pub broken: usize,
    /// The numbers of the first of them, from 1.
    pub broken_lines: Vec<usize>,
    /// Times without a tick for more than five minutes, without weekends. The first ones only.
    pub gaps: Vec<Span>,
    pub more_gaps: bool,
}

/// A file on its way in, read piece by piece.
pub struct Import {
    ahead: i64,
    /// The end of the last piece, if a line goes on in the next one.
    rest: String,
    line: usize,
    checked: Checked,
    /// Blocks by day, as they are stored.
    days: BTreeMap<i64, Vec<u8>>,
}

impl Import {
    pub fn new(zone: Zone) -> Self {
        let ahead = if zone == Zone::Est { -5 * HOUR } else { 0 };
        Self { ahead, rest: String::new(), line: 0, checked: Checked::default(), days: BTreeMap::new() }
    }

    pub fn piece(&mut self, text: &str) {
        let mut all = std::mem::take(&mut self.rest);
        all.push_str(text);
        let end = all.rfind('\n').map_or(0, |n| n + 1);
        self.rest = all.split_off(end);
        self.lines(&all);
    }

    /// Everything is in. What it has can be looked at before it is stored.
    pub fn check(&mut self) -> &Checked {
        let last = std::mem::take(&mut self.rest);
        self.lines(&last);
        &self.checked
    }

    fn lines(&mut self, text: &str) {
        let mut good: Vec<Tick> = Vec::new();
        let mut digits = 0;
        for line in text.lines() {
            self.line += 1;
            let line = line.trim_start_matches('\u{feff}').trim();
            if line.is_empty() {
                continue;
            }
            let found = tick(line, self.ahead).filter(|(t, _)| self.checked.last.is_none_or(|last| t.time >= last));
            let Some((mut tick, own)) = found else {
                self.checked.broken += 1;
                if self.checked.broken_lines.len() < NAMED {
                    self.checked.broken_lines.push(self.line);
                }
                continue;
            };
            if let Some(last) = self.checked.last.filter(|last| tick.time - last > PAUSE && !weekend(*last, tick.time))
            {
                // Nobody knows whether the price rested or the file lacks something.
                tick.gap = Some(Missed::NotFollowed);
                if self.checked.gaps.len() < NAMED {
                    self.checked.gaps.push((last, tick.time));
                } else {
                    self.checked.more_gaps = true;
                }
            }
            self.checked.first.get_or_insert(tick.time);
            self.checked.last = Some(tick.time);
            self.checked.ticks += 1;
            digits = digits.max(own);
            good.push(tick);
        }
        for day in good.chunk_by(|a, b| a.time.div_euclid(DAY) == b.time.div_euclid(DAY)) {
            self.days.entry(day[0].time.div_euclid(DAY)).or_default().extend(block::ticks(day, digits));
        }
    }
}

/// A pause around a Saturday that is no longer than usual.
fn weekend(from: i64, to: i64) -> bool {
    let saturday = from + (6 - weekday(from)) * DAY;
    let noon = saturday.div_euclid(DAY) * DAY + 12 * HOUR;
    (from..to).contains(&noon) && to - from <= 60 * HOUR
}

/// One line, and how many digits its prices have.
fn tick(line: &str, ahead: i64) -> Option<(Tick, u32)> {
    let mut fields = line.split(',');
    let (when, bid, ask) = (fields.next()?, fields.next()?, fields.next()?);
    let time = time(when)? - ahead;
    let price = |s: &str| s.parse::<f64>().ok().filter(|p| p.is_finite() && *p > 0.0);
    let digits = [bid, ask].iter().filter_map(|s| Some(s.split_once('.')?.1.len())).max().unwrap_or(0);
    let (bid, ask) = (price(bid)?, price(ask)?);
    let digits = u32::try_from(digits).ok().filter(|d| *d <= 10)?;
    // More than a tenth apart is no price of a market, but a broken line.
    (ask >= bid && ask < bid * 1.1).then_some(())?;
    Some((Tick { time, at: time, bid, ask, last: None, volume: None, gap: None }, digits))
}

/// `20120201 000003660`, as if it were UTC.
fn time(text: &str) -> Option<i64> {
    let (day, clock) = text.split_once(' ')?;
    if day.len() != 8 || clock.len() != 9 || !text.bytes().all(|b| b.is_ascii_digit() || b == b' ') {
        return None;
    }
    let day = crate::day_of(&format!("{day}.lvt"))?;
    let n: i64 = clock.parse().ok()?;
    let (hour, minute, second, milli) = (n / 10_000_000, n / 100_000 % 100, n / 1000 % 100, n % 1000);
    (hour < 24 && minute < 60 && second < 60).then_some(day + ((hour * 60 + minute) * 60 + second) * 1000 + milli)
}

impl Archive {
    /// How many ticks an import would replace.
    pub fn already(&self, symbol: &str, checked: &Checked) -> io::Result<usize> {
        let (Some(first), Some(last)) = (checked.first, checked.last) else { return Ok(0) };
        let _disk = lock(&self.0.disk);
        let mut count = 0;
        for day in first.div_euclid(DAY)..=last.div_euclid(DAY) {
            let raw = self.0.files.read(&day_file(HISTDATA, symbol, day * DAY))?;
            let ticks = block::read(&raw).blocks.into_iter().filter_map(ticks_of).flatten();
            count += ticks.filter(|t| (first..=last).contains(&t.time)).count();
        }
        Ok(count)
    }

    /// Stores it. What an earlier import has from the same time is replaced,
    /// so that a file read twice changes nothing. Fails with
    /// [`io::ErrorKind::StorageFull`] instead of deleting something for it.
    pub fn import(&self, symbol: &str, mut import: Import) -> io::Result<Checked> {
        import.check();
        let Import { checked, days, .. } = import;
        let (Some(first), Some(last)) = (checked.first, checked.last) else { return Ok(checked) };
        let _disk = lock(&self.0.disk);
        let room = u64::from(lock(&self.0.state).limits.megabytes) * 1_000_000;
        let there: u64 = self.0.files.list()?.values().sum();
        let new: usize = days.values().map(Vec::len).sum();
        if there + new as u64 > room {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let read = |day: i64| -> io::Result<Vec<Tick>> {
            let raw = self.0.files.read(&day_file(HISTDATA, symbol, day * DAY))?;
            Ok(block::read(&raw).blocks.into_iter().filter_map(ticks_of).flatten().collect())
        };
        // Whatever is not right before it leaves a gap.
        let begin = first.div_euclid(DAY);
        let before = read(begin)?.into_iter().rev().find(|t| t.time < first);
        let before = match before {
            None => read(begin - 1)?.pop(),
            some => some,
        };
        let follows = before.is_some_and(|t| first - t.time <= NEXT);
        let end = last.div_euclid(DAY);
        for (day, raw) in &days {
            let mut new: Vec<Tick> = block::read(raw).blocks.into_iter().filter_map(ticks_of).flatten().collect();
            if *day == begin && !follows {
                new[0].gap = Some(Missed::NotFollowed);
            }
            let old = read(*day)?;
            let (mut all, after): (Vec<Tick>, Vec<Tick>) =
                old.into_iter().filter(|t| t.time < first || t.time > last).partition(|t| t.time < first);
            all.append(&mut new);
            all.extend(after);
            self.store(symbol, *day, all, last)?;
        }
        // The next file may have been read first.
        if !days.contains_key(&(end + 1)) {
            let next = read(end + 1)?;
            if !next.is_empty() {
                self.store(symbol, end + 1, next, last)?;
            }
        }
        lock(&self.0.state).days.clear();
        self.0.tidy();
        Ok(checked)
    }

    /// Writes a day anew. The first tick after `last` gets its mark, or loses it.
    fn store(&self, symbol: &str, day: i64, mut all: Vec<Tick>, last: i64) -> io::Result<()> {
        if let Some(t) = all.iter_mut().find(|t| t.time > last) {
            t.gap = (t.time - last > NEXT).then_some(Missed::NotFollowed);
        }
        let digits = crate::places(all.iter().flat_map(|t| [t.bid, t.ask]));
        let done = self.0.files.replace(&day_file(HISTDATA, symbol, day * DAY), block::ticks(&all, digits));
        let failed = done.as_ref().err().map(io::Error::kind);
        self.0.wrote(done, 0);
        failed.map_or(Ok(()), |kind| Err(kind.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As on the page of HistData.
    const FILE: &str = "20120201 000003660,1.306600,1.306770,0\r\n20120201 000003973,1.306580,1.306750,0\r\n\
                        20120201 000014990,1.306570,1.306740,0\r\n";
    /// 2012-02-01 05:00 UTC
    const BEGIN: i64 = 1_328_072_400_000;

    fn read(text: &str, zone: Zone) -> Import {
        let mut i = Import::new(zone);
        // In the middle of lines.
        for piece in text.as_bytes().chunks(17) {
            i.piece(std::str::from_utf8(piece).unwrap());
        }
        i.check();
        i
    }

    #[test]
    fn reads_the_example_of_the_source() {
        let a = Archive::open(None);
        let i = read(FILE, Zone::Est);
        let expected =
            Checked { ticks: 3, first: Some(BEGIN + 3660), last: Some(BEGIN + 14_990), ..Checked::default() };
        assert_eq!(i.checked, expected);
        assert_eq!(a.already("EURUSD", &i.checked).unwrap(), 0);
        a.import("EURUSD", i).unwrap();
        let got = a.ticks(HISTDATA, "EURUSD", 0, i64::MAX, 10).unwrap().ticks;
        assert_eq!((got.len(), got[0].bid, got[0].ask, got[0].time), (3, 1.3066, 1.30677, BEGIN + 3660));
        assert_eq!((got[0].volume, got[0].gap, got[1].gap), (None, Some(Missed::NotFollowed), None));
        assert_eq!(read(FILE, Zone::Utc).checked.first, Some(BEGIN + 3660 - 5 * HOUR));
        // The broker's own are somewhere else.
        assert!(a.ticks("broker/1", "EURUSD", 0, i64::MAX, 10).unwrap().ticks.is_empty());

        let again = read(FILE, Zone::Est);
        assert_eq!(a.already("EURUSD", &again.checked).unwrap(), 3);
        a.import("EURUSD", again).unwrap();
        assert_eq!(a.ticks(HISTDATA, "EURUSD", 0, i64::MAX, 10).unwrap().ticks, got);
    }

    #[test]
    fn an_import_stays_or_is_refused() {
        let a = Archive::open(None);
        let limits = crate::Limits { megabytes: 10, tick_days: Some(1), ..a.limits() };
        a.import("EURUSD", read(FILE, Zone::Est)).unwrap();
        assert!(a.set_limits(limits));
        assert_eq!(a.ticks(HISTDATA, "EURUSD", 0, i64::MAX, 10).unwrap().ticks.len(), 3);

        a.0.files.replace("other", vec![0; 9_999_990]).unwrap();
        let refused = a.import("GBPUSD", read(FILE, Zone::Est)).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::StorageFull);
        assert!(a.ticks(HISTDATA, "GBPUSD", 0, i64::MAX, 10).unwrap().ticks.is_empty());
    }

    #[test]
    fn broken_lines_are_counted_and_named() {
        let text = format!(
            "time,bid,ask\n{FILE}20120201 000010000,1.3,1.3001,0\n20120201 246000000,1.3,1.3,0\n\
             20120230 000000000,1.3,1.3,0\n20120201 000100000,0,1.3,0\n20120201 000100000,1.3,1.2,0\n\
             20120201 000100000,1.3\n\n20120201 001100000,1.3065,1.3066,0"
        );
        let c = read(&text, Zone::Est).checked;
        assert_eq!((c.ticks, c.broken, c.broken_lines), (4, 7, vec![1, 5, 6, 7, 8, 9, 10]));
        assert_eq!(c.gaps, [(BEGIN + 14_990, BEGIN + 660_000)]);
        let week = "20120203 165900000,1.3,1.3001,0\n20120205 170000000,1.3,1.3001,0\n20120208 170000000,1.3,1.3001,0";
        assert_eq!(read(week, Zone::Est).checked.gaps.len(), 1);
        assert_eq!(read("", Zone::Est).checked, Checked::default());
    }

    #[test]
    fn months_join_whichever_comes_first() {
        let january = "20120131 235959000,1.30650,1.30660,0\n";
        for order in [[january, FILE], [FILE, january]] {
            let a = Archive::open(None);
            for file in order {
                a.import("EURUSD", read(file, Zone::Est)).unwrap();
            }
            let got = a.ticks(HISTDATA, "EURUSD", 0, i64::MAX, 10).unwrap().ticks;
            let gaps: Vec<bool> = got.iter().map(|t| t.gap.is_some()).collect();
            assert_eq!(gaps, [true, false, false, false]);
            assert_eq!(got[0].time, BEGIN - 1000);
        }
    }
}
