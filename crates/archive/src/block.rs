//! The format of the files: blocks one after another, each with its length and
//! a checksum. New ones are only ever added at the end. If the program or the
//! computer stops in the middle of one, only that one is lost.
//!
//! ```text
//! 4 bytes  MAGIC
//! 1        kind, unknown ones are skipped (the order book will be one)
//! 1        digits of the prices
//! 4        length of the content
//! 4        CRC-32 of kind, digits and content
//! ```
//!
//! Prices are whole numbers of the smallest digit, and every number is the
//! difference to the one before, so that a tick needs about 7 bytes.

use lumenview_api::{Candle, Missed, Tick};

const MAGIC: [u8; 4] = [0x4C, 0x56, 0xB1, 0x0A];
const HEAD: usize = 14;
const TICKS: u8 = 1;
const CANDLES: u8 = 2;
const SPANS: u8 = 3;

const LAST: u8 = 1;
const VOLUME: u8 = 2;
/// The rest says why some before it are missing, 0 if none are.
const GAP: u8 = 4;
const REASONS: [Missed; 4] = [Missed::Closed, Missed::Connection, Missed::NotFollowed, Missed::Lost];

/// A time from the first to before the second, in milliseconds.
pub type Span = (i64, i64);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Block {
    Ticks(Vec<Tick>),
    Candles(Vec<Candle>),
    Spans(Vec<Span>),
}

/// What a file holds, and whether some of it could not be read.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Content {
    pub blocks: Vec<Block>,
    pub damaged: bool,
}

struct Writer(Vec<u8>);

impl Writer {
    fn count(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.0.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.0.push(v as u8);
    }

    fn signed(&mut self, v: i64) {
        self.count(((v << 1) ^ (v >> 63)) as u64);
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    fn count(&mut self) -> Option<u64> {
        let mut v = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            v |= u64::from(b & 0x7F) << shift;
            if b < 0x80 {
                return Some(v);
            }
        }
        None
    }

    fn signed(&mut self) -> Option<i64> {
        let v = self.count()?;
        Some((v >> 1) as i64 ^ -((v & 1) as i64))
    }

    fn number(&mut self) -> Option<f64> {
        let (first, rest) = self.0.split_first_chunk::<8>()?;
        self.0 = rest;
        Some(f64::from_le_bytes(*first))
    }
}

/// Prices as whole numbers.
#[derive(Clone, Copy)]
struct Points(f64);

impl Points {
    fn new(digits: u32) -> Self {
        Self(10f64.powi(digits as i32))
    }
    fn of(self, price: f64) -> i64 {
        (price * self.0).round() as i64
    }
    fn price(self, points: i64) -> f64 {
        points as f64 / self.0
    }
}

pub(crate) fn rounded(price: f64, digits: u32) -> f64 {
    let points = Points::new(digits);
    points.price(points.of(price))
}

fn sealed(kind: u8, digits: u32, content: &[u8]) -> Vec<u8> {
    let digits = digits as u8;
    let mut sum = crc32fast::Hasher::new();
    sum.update(&[kind, digits]);
    sum.update(content);
    let mut out = MAGIC.to_vec();
    out.extend([kind, digits]);
    out.extend((content.len() as u32).to_le_bytes());
    out.extend(sum.finalize().to_le_bytes());
    out.extend(content);
    out
}

pub(crate) fn ticks(all: &[Tick], digits: u32) -> Vec<u8> {
    let points = Points::new(digits);
    let mut w = Writer(Vec::with_capacity(8 * all.len()));
    let (mut time, mut at, mut bid, mut ask) = (0, 0, 0, 0);
    for t in all {
        let flag = |on, bit| if on { bit } else { 0 };
        let gap = t.gap.and_then(|g| REASONS.iter().position(|r| *r == g)).map_or(0, |n| n as u8 + 1);
        w.0.push((gap * GAP) | flag(t.last.is_some(), LAST) | flag(t.volume.is_some(), VOLUME));
        let new = (points.of(t.bid), points.of(t.ask));
        for (new, old) in [(t.time, time), (t.at, at), (new.0, bid), (new.1, ask)] {
            w.signed(new - old);
        }
        (time, at, bid, ask) = (t.time, t.at, new.0, new.1);
        if let Some(last) = t.last {
            w.signed(points.of(last) - bid);
        }
        if let Some(volume) = t.volume {
            w.0.extend(volume.to_le_bytes());
        }
    }
    sealed(TICKS, digits, &w.0)
}

pub(crate) fn candles<'a>(all: impl IntoIterator<Item = &'a Candle>, digits: u32) -> Vec<u8> {
    let points = Points::new(digits);
    let mut w = Writer(Vec::new());
    let (mut time, mut close) = (0, 0);
    for k in all {
        let open = points.of(k.open);
        w.signed(k.time / 1000 - time);
        w.signed(open - close);
        time = k.time / 1000;
        close = points.of(k.close);
        for v in [points.of(k.high), points.of(k.low), close] {
            w.signed(v - open);
        }
        w.count(k.tick_volume);
    }
    sealed(CANDLES, digits, &w.0)
}

pub(crate) fn spans(all: &[Span]) -> Vec<u8> {
    let mut w = Writer(Vec::new());
    for (from, to) in all {
        w.signed(*from);
        w.signed(to - from);
    }
    sealed(SPANS, 0, &w.0)
}

pub(crate) fn read(mut raw: &[u8]) -> Content {
    let mut out = Content::default();
    while !raw.is_empty() {
        match block(raw) {
            Some((known, length)) => {
                raw = &raw[length..];
                match known {
                    // After a loss the next ticks do not follow the last ones.
                    Some(Block::Ticks(mut t)) => {
                        if out.damaged
                            && let Some(first) = t.first_mut()
                        {
                            first.gap = Some(Missed::Lost);
                        }
                        out.blocks.push(Block::Ticks(t));
                    }
                    Some(b) => out.blocks.push(b),
                    None => {}
                }
            }
            None => {
                out.damaged = true;
                // The next one that is whole.
                let next = raw[1..].windows(MAGIC.len()).position(|w| w == MAGIC);
                raw = next.map_or(&[], |n| &raw[n + 1..]);
            }
        }
    }
    out
}

/// The first block and its length. The inner `None` is a kind from a newer
/// version, the outer one a damaged block.
fn block(raw: &[u8]) -> Option<(Option<Block>, usize)> {
    let head = raw.get(..HEAD).filter(|h| h[..4] == MAGIC)?;
    let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let length = HEAD.checked_add(word(6) as usize)?;
    let content = raw.get(HEAD..length)?;
    let mut sum = crc32fast::Hasher::new();
    sum.update(&head[4..6]);
    sum.update(content);
    if sum.finalize() != word(10) {
        return None;
    }
    let (points, mut r) = (Points::new(head[5].into()), Reader(content));
    Some((
        match head[4] {
            TICKS => Some(Block::Ticks(all(&mut r, tick_reader(points))?)),
            CANDLES => Some(Block::Candles(all(&mut r, candle_reader(points))?)),
            SPANS => Some(Block::Spans(all(&mut r, |r| {
                let from = r.signed()?;
                Some((from, from + r.signed()?))
            })?)),
            _ => None,
        },
        length,
    ))
}

fn all<T>(r: &mut Reader, mut one: impl FnMut(&mut Reader) -> Option<T>) -> Option<Vec<T>> {
    let mut out = Vec::new();
    while !r.0.is_empty() {
        out.push(one(r)?);
    }
    Some(out)
}

fn tick_reader(points: Points) -> impl FnMut(&mut Reader) -> Option<Tick> {
    let (mut time, mut at, mut bid, mut ask) = (0, 0, 0, 0);
    move |r| {
        let flags = r.byte()?;
        for v in [&mut time, &mut at, &mut bid, &mut ask] {
            *v += r.signed()?;
        }
        let last = if flags & LAST > 0 { Some(points.price(bid + r.signed()?)) } else { None };
        let volume = if flags & VOLUME > 0 { Some(r.number()?) } else { None };
        let gap = match flags / GAP {
            0 => None,
            // A reason from a newer version.
            n => Some(REASONS.get(usize::from(n) - 1).copied().unwrap_or(Missed::Lost)),
        };
        Some(Tick { time, at, bid: points.price(bid), ask: points.price(ask), last, volume, gap })
    }
}

fn candle_reader(points: Points) -> impl FnMut(&mut Reader) -> Option<Candle> {
    let (mut time, mut before) = (0, 0);
    move |r| {
        time += r.signed()?;
        let open = before + r.signed()?;
        let (high, low, close) = (open + r.signed()?, open + r.signed()?, open + r.signed()?);
        before = close;
        let [open, high, low, close] = [open, high, low, close].map(|p| points.price(p));
        Some(Candle { time: time * 1000, open, high, low, close, tick_volume: r.count()?, closed: true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(n: i64) -> Vec<Tick> {
        (0..n)
            .map(|i| Tick {
                time: 1_798_500_000_000 + i / 3 * 1000,
                at: 1_798_492_800_123 + i * 317,
                bid: (108_523 + i % 7 - 3) as f64 / 1e5,
                ask: (108_531 + i % 5) as f64 / 1e5,
                last: (i % 4 == 1).then_some(1.08524),
                volume: (i % 4 == 1).then_some(0.35),
                gap: REASONS.get(i as usize).copied(),
            })
            .collect()
    }

    #[test]
    fn everything_comes_back_exactly() {
        let t = some(1000);
        let k = |time, open: f64| Candle {
            time,
            open,
            high: open + 1.25,
            low: open - 0.5,
            close: open + 0.75,
            tick_volume: 7,
            closed: true,
        };
        // Also downwards, and far before 1970.
        let c = vec![k(60_000, 2315.25), k(120_000, 2300.0), k(-86_400_000, 2.0)];
        let s = vec![(0, 5), (1_798_500_000_000, 1_798_500_060_000)];
        let raw = [ticks(&t, 5), candles(&c, 2), spans(&s)].concat();
        let blocks = vec![Block::Ticks(t), Block::Candles(c), Block::Spans(s)];
        assert_eq!(read(&raw), Content { blocks, damaged: false });
        let plain: Vec<Tick> = some(1000).into_iter().map(|t| Tick { last: None, volume: None, ..t }).collect();
        assert!(ticks(&plain, 5).len() < 8000);
    }

    #[test]
    fn a_damaged_block_costs_only_itself() {
        let one = ticks(&some(5), 5);
        let whole = [one.clone(), one.clone(), one.clone()].concat();
        for at in 0..one.len() {
            let mut raw = whole.clone();
            raw[one.len() + at] ^= 0x10;
            let got = read(&raw);
            assert!(got.damaged && got.blocks.len() == 2, "{at}");
        }
        // The power failed while the last one was written, and the program went on later.
        for cut in 1..one.len() {
            let mut third = some(5);
            third[0].gap = None;
            let got = read(&[&one[..], &one[..cut], &ticks(&third, 5)].concat());
            assert!(got.damaged);
            let Some(Block::Ticks(t)) = got.blocks.last() else { panic!() };
            assert!(got.blocks.len() == 2 && t[0].gap == Some(Missed::Lost), "{cut}");
        }
        assert_eq!(read(b"rubbish"), Content { blocks: vec![], damaged: true });
    }

    #[test]
    fn kinds_of_newer_versions_are_skipped() {
        let raw = [sealed(9, 0, b"order book"), spans(&[(1, 2)])].concat();
        assert_eq!(read(&raw), Content { blocks: vec![Block::Spans(vec![(1, 2)])], damaged: false });
    }
}
