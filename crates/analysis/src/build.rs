//! Puts everything together, from candles alone and without a clock of its own.

use std::hash::{DefaultHasher, Hash, Hasher};

use lumenview_api::{AccountInfo, Candle, Deal, Quote, Timeframe};
use serde::Serialize;

use crate::clock::{self, DAY, HOUR, MINUTE, sessions_of_day};
use crate::entry::ote;
use crate::killzone::killzones;
use crate::lead::together;
use crate::levels::{length, newest, of_sessions, of_swings, previous, sessions};
use crate::reading::Reading;
use crate::risk::{Contract, RiskSettings, assess};
use crate::series::{self, atr, closed, closes, ema, macd, rsi};
use crate::setup::{Facts, SPREAD_LIMIT, judge};
use crate::structure::{Found, divergence, find};
use crate::types::*;
use crate::volume::{grade, profile, ratios, spike, vwap};
use crate::zones::{fair_value_gaps, order_blocks};

/// What an analysis is made of. The last candle of each list may be running.
#[derive(Debug, Clone, Default)]
pub struct Input<'a> {
    pub symbol: &'a str,
    pub digits: u32,
    /// Which of them the chart shows, and its candles.
    pub timeframe: Option<Timeframe>,
    pub chart: &'a [Candle],
    pub m5: &'a [Candle],
    pub m15: &'a [Candle],
    pub h1: &'a [Candle],
    pub h4: &'a [Candle],
    pub d1: &'a [Candle],
    pub quote: Option<&'a Quote>,
    pub connected: bool,
    /// How far the server's clock is ahead of UTC, in milliseconds.
    pub offset: Option<i64>,
    /// UTC.
    pub now: i64,
    /// The usual spread as a price difference.
    pub usual_spread: Option<f64>,
    pub account: Option<&'a AccountInfo>,
    /// Since midnight on the server's clock.
    pub deals: Option<&'a [Deal]>,
    pub contract: Option<&'a Contract>,
    pub risk: RiskSettings,
    /// What the caller noticed itself, newest first.
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, Copy)]
pub struct Units {
    pub digits: u32,
    pub pip: f64,
    pub unit: Unit,
}

impl Units {
    /// Currencies have pips, also gold (0.1) and silver (0.01). Everything
    /// else is measured in whole points.
    pub fn of(symbol: &str, digits: u32) -> Self {
        let name = symbol.to_uppercase();
        let pip = if name.starts_with("XAU") {
            Some(0.1)
        } else if name.starts_with("XAG") || (name.contains("JPY") && digits <= 3) {
            Some(0.01)
        } else if digits == 4 || digits == 5 {
            Some(0.0001)
        } else {
            None
        };
        let unit = if pip.is_some() { Unit::Pips } else { Unit::Points };
        Self { digits, pip: pip.unwrap_or(1.0), unit }
    }

    pub fn pips(&self, difference: f64) -> f64 {
        round(difference / self.pip, 1)
    }

    pub fn distance(&self, to: f64, from: f64, atr: Option<f64>) -> Distance {
        Distance { pips: self.pips(to - from), atr: atr.map(|a| round((to - from) / a, 1)) }
    }
}

struct Common {
    units: Units,
    price: Option<f64>,
    /// Of the chart, 14 closed candles.
    atr: Option<f64>,
    found: Found,
    ratios: Vec<Option<f64>>,
    range: Option<Range>,
    zones: Vec<Zone>,
    sessions: Vec<SessionRange>,
    /// All of the last days, the newest of a kind last.
    named: Vec<Level>,
    levels: Vec<Level>,
    vwap: Vec<f64>,
    profile: Option<Profile>,
    session_profile: Option<SessionProfile>,
}

impl Input<'_> {
    fn tf(&self) -> Timeframe {
        self.timeframe.unwrap_or(Timeframe::M15)
    }

    /// The finer ones of the chart's own candles and M15.
    fn fine(&self) -> &[Candle] {
        if length(self.tf()) < length(Timeframe::M15) { self.chart } else { self.m15 }
    }

    /// Finer candles tell better at which price the volume was. The same for every chart.
    fn traded(&self) -> &[Candle] {
        closed(if self.m5.is_empty() { self.m15 } else { self.m5 })
    }

    fn common(&self) -> Common {
        let units = Units::of(self.symbol, self.digits);
        let r = &self.risk.reading;
        let price = self.quote.map(|q| q.bid).or_else(|| self.chart.last().map(|c| c.close));
        let c = closed(self.chart);
        let atrs = atr(c, series::ATR);
        let now = series::last(&atrs);
        let found = find(c, r);
        let range = found.range.map(|(low, high)| {
            let (low, high) = (c[low].low, c[high].high);
            let part = price.filter(|_| high > low).map(|p| (p - low) / (high - low));
            let location = part.map(|p| match p {
                p if p > (50.0 + r.middle / 2.0) / 100.0 => Location::Premium,
                p if p < (50.0 - r.middle / 2.0) / 100.0 => Location::Discount,
                _ => Location::Equilibrium,
            });
            Range { high, low, mid: round(f64::midpoint(high, low), self.digits), location }
        });
        let mut zones = order_blocks(c, &atrs, &found);
        zones.extend(fair_value_gaps(c, &atrs, &found));
        for z in &mut zones {
            z.distance = price.map(|p| units.distance(p.clamp(z.bottom, z.top), p, now));
        }
        let sessions = self.offset.map_or_else(Vec::new, |o| sessions(self.m15, o, 5, &r.hours));
        let mut named = previous(self.d1, self.m15, r.back);
        named.extend(of_sessions(&sessions, self.m15, r.back));
        let mut levels = newest(&named);
        if let Some(a) = now {
            levels.extend(of_swings(self.chart, &found.pivots, a, r));
        }
        for l in &mut levels {
            l.distance = price.map(|p| units.distance(l.price, p, now));
        }
        levels.sort_by(|a, b| b.price.total_cmp(&a.price).then(a.kind.cmp(&b.kind)));
        let fine = closed(self.fine());
        let tick = 10f64.powi(-(self.digits as i32));
        Common {
            vwap: vwap(fine),
            profile: today(self.traded()).and_then(|t| profile(t, tick, r)),
            session_profile: newest_session(&sessions, self.traded(), tick, r),
            ratios: if length(self.tf()) < DAY { ratios(c) } else { vec![None; c.len()] },
            units,
            price,
            atr: now,
            found,
            range,
            zones,
            sessions,
            named,
            levels,
        }
    }
}

/// The candles of the running day, or of the one before while it is young.
fn today(fine: &[Candle]) -> Option<&[Candle]> {
    let last = fine.last()?.time;
    let begin = |t: i64| fine.partition_point(|c| c.time < t.div_euclid(DAY) * DAY);
    let from = begin(last);
    if last - fine[from].time >= 2 * HOUR || from == 0 {
        return Some(&fine[from..]);
    }
    Some(&fine[begin(fine[from - 1].time)..from])
}

fn newest_session(sessions: &[SessionRange], traded: &[Candle], tick: f64, r: &Reading) -> Option<SessionProfile> {
    sessions.iter().rev().find_map(|s| {
        let from = traded.partition_point(|c| c.time < s.from);
        let inside = &traded[from..traded.partition_point(|c| c.time < s.to)];
        let long = inside.last()?.time - inside[0].time >= HOUR;
        Some(SessionProfile { kind: s.kind, profile: profile(inside, tick, r).filter(|_| long)? })
    })
}

fn hash(value: &impl Serialize) -> String {
    let mut h = DefaultHasher::new();
    serde_json::to_vec(value).unwrap_or_default().hash(&mut h);
    format!("{:016x}", h.finish())
}

/// An average tells the trend: which way it goes and on which side the price is.
fn trend(c: &[Candle], r: &Reading) -> Option<Direction> {
    let average = ema(&closes(c), r.average);
    let (now, before) = (series::last(&average)?, *average.get(average.len().checked_sub(11)?)?);
    let atr = series::last(&atr(c, series::ATR))?;
    if !before.is_finite() {
        return None;
    }
    let (moved, close) = (now - before, c.last()?.close);
    Some(if moved > r.steep * atr && close > now {
        Direction::Up
    } else if moved < -r.steep * atr && close < now {
        Direction::Down
    } else {
        Direction::Flat
    })
}

fn row(tf: Timeframe, all: &[Candle], reading: &Reading) -> (Row, Found) {
    let c = closed(all);
    let found = find(c, reading);
    let trend = trend(c, reading);
    let bias = trend.zip(found.state).map(|both| match both {
        (Direction::Up | Direction::Flat, StructureState::Bullish) | (Direction::Up, StructureState::Ranging) => {
            Bias::Bullish
        }
        (Direction::Down | Direction::Flat, StructureState::Bearish) | (Direction::Down, StructureState::Ranging) => {
            Bias::Bearish
        }
        _ => Bias::Neutral,
    });
    let volume = if length(tf) < DAY { ratios(c).last().copied().flatten() } else { None };
    let last_break = found.breaks.last().map(|b| b.info);
    (
        Row {
            timeframe: tf,
            trend,
            structure: found.state,
            last_break,
            volume: volume.map(grade),
            volume_ratio: volume.map(|v| round(v, 1)),
            bias,
        },
        found,
    )
}

/// M15 candles missing in the last day although most days have them.
fn missing(m15: &[Candle]) -> u32 {
    let c = closed(m15);
    let Some(last) = c.last() else { return 0 };
    let has = |t: i64| c.binary_search_by_key(&t, |c| c.time).is_ok();
    let step = 15 * MINUTE;
    let slots = (1..DAY / step).map(|i| last.time - i * step);
    slots
        .filter(|&t| {
            // The same weekday counts, as Mondays begin and Fridays end differently.
            !has(t) && (1..=2).all(|w| has(t - 7 * w * DAY)) && (1..=5).filter(|d| has(t - d * DAY)).count() >= 3
        })
        .count() as u32
}

pub fn analyze(i: &Input) -> Analysis {
    let x = i.common();
    let c = closed(i.chart);
    let u = x.units;
    let away = |to: f64| x.price.map(|p| u.distance(to, p, x.atr));

    let fresh = i.quote.filter(|q| i.connected && !q.stale);
    let missing = missing(i.m15);
    let quality = match fresh {
        // Crypto also trades at weekends, then its prices are fresh.
        None if clock::closed(i.now) => Quality::Closed,
        None => Quality::Delayed,
        Some(_) if missing > 0 => Quality::Gaps,
        Some(_) => Quality::Live,
    };
    let spread = i.quote.map(|q| q.ask - q.bid).filter(|s| *s >= 0.0);
    let spread_of_atr = spread.zip(x.atr).map(|(s, a)| round(100.0 * s / a, 0));
    let spread_limit = i.risk.spread_limit.unwrap_or(SPREAD_LIMIT);
    let spread_light = spread_of_atr.map(|p| match p {
        p if p >= spread_limit => Light::Red,
        p if p >= spread_limit / 2.0 => Light::Yellow,
        _ => Light::Green,
    });
    let open = i.offset.map_or_else(Vec::new, |_| clock::open_at(i.now, &i.risk.reading.hours));
    let session = i.offset.and_then(|_| clock::session_at(i.now, &i.risk.reading.hours));
    let data = Data {
        quality,
        missing,
        spread: spread.map(|s| u.pips(s)),
        spread_of_atr,
        spread_ratio: spread.zip(i.usual_spread.filter(|u| *u > 0.0)).map(|(s, u)| round(s / u, 1)),
        spread_light,
        clock: i.offset.is_some(),
        session,
        open: open.clone(),
        spread_limit,
        sessions: i.offset.map_or_else(Vec::new, |o| sessions_of_day(i.now, o, &i.risk.reading.hours)),
    };

    let frames = [(Timeframe::M15, i.m15), (Timeframe::H1, i.h1), (Timeframe::H4, i.h4), (Timeframe::D1, i.d1)];
    let rows = frames.map(|(tf, c)| row(tf, c, &i.risk.reading));
    let range_location = x.range.as_ref().and_then(|r| r.location);
    let count = |b: Bias| rows.iter().filter(|r| r.0.bias == Some(b)).count() as u32;
    let lead = &i.risk.reading.lead;
    let leading: Vec<Bias> = rows.iter().filter(|r| lead.has(r.0.timeframe)).filter_map(|r| r.0.bias).collect();
    let bias = together(&leading);
    // Of the shortest one that leads.
    let first = frames.iter().find(|(tf, _)| lead.has(*tf)).map_or(&[][..], |(_, c)| c);
    let momentum = match macd(closed(first))[..] {
        [.., a, b] if a.is_finite() && b.is_finite() => Some(match (b > 0.0, b > a) {
            (true, true) => Direction::Up,
            (false, false) => Direction::Down,
            _ => Direction::Flat,
        }),
        _ => None,
    };
    let bias = BiasCard {
        bias,
        agree: count(bias),
        known: rows.iter().filter(|r| r.0.bias.is_some()).count() as u32,
        location: range_location,
        momentum,
    };

    let index = rsi(c, i.risk.reading.rsi);
    let last_break = |kind| x.found.breaks.iter().rev().map(|b| b.info).find(|b| b.kind == kind);
    let last_swing =
        |high| x.found.pivots.iter().rev().find(|p| p.swing.high == high).and_then(|p| away(p.swing.price));
    let near = |z: &&Zone| z.distance.map_or(f64::MAX, |d| d.pips.abs());
    let structure = Structure {
        state: x.found.state,
        bos: last_break(BreakKind::Bos),
        choch: last_break(BreakKind::Choch),
        range: x.range.clone(),
        range_width: x.range.as_ref().map(|r| x.units.distance(r.high, r.low, x.atr)),
        swings: x.found.pivots[x.found.pivots.len().saturating_sub(6)..].iter().map(|p| p.swing).collect(),
        swing_high: last_swing(true),
        swing_low: last_swing(false),
        next_zone: x.zones.iter().min_by(|a, b| near(a).total_cmp(&near(b))).cloned(),
        divergence: divergence(&x.found.pivots, c.len(), 20, |a, b, high| {
            if high { index[b] < index[a] } else { index[b] > index[a] }
        }),
    };

    let ratio = x.ratios.last().copied().flatten();
    let average = series::last(&x.vwap);
    // Around a swing, as the busiest candle is not always the outermost.
    let busy = |at: usize| c[at.saturating_sub(1)..(at + 2).min(c.len())].iter().map(|k| k.tick_volume).sum::<u64>();
    let fine = closed(i.fine());
    let spike = spike(fine, &ratios(fine), i.risk.reading.spike);
    let tick_volume = TickVolume {
        ratio: ratio.map(|r| round(r, 1)),
        grade: ratio.map(grade),
        vwap: average.map(|v| round(v, i.digits)),
        vwap_distance: average.and_then(away),
        poc_distance: x.profile.as_ref().and_then(|p| away(p.poc)),
        vah_distance: x.profile.as_ref().and_then(|p| away(p.vah)),
        val_distance: x.profile.as_ref().and_then(|p| away(p.val)),
        profile: x.profile.clone(),
        session_profile: x.session_profile.clone(),
        spike: spike.map(|s| Spike { ratio: round(s.ratio, 1), ..s }),
        divergence: divergence(&x.found.pivots, c.len(), 20, |a, b, _| busy(b) < busy(a)),
        delta: None,
    };

    let volatility = volatility(i, u);
    let mut risk = assess(&i.risk, i.account, i.deals, i.contract, None);
    let mut reasons = Vec::new();
    if spread_light == Some(Light::Red) {
        reasons.push(Reason::Spread);
    }
    if fresh.is_none() {
        reasons.push(Reason::NoLiveData);
    }
    if risk.daily_left == Some(0.0) {
        reasons.push(Reason::DailyLoss);
    }
    if risk.max_left == Some(0.0) {
        reasons.push(Reason::MaxLoss);
    }
    let setup = |reasons: Vec<Reason>| {
        judge(Facts {
            rules: &i.risk.setup,
            candles: c,
            ratios: &x.ratios,
            found: &x.found,
            range: x.range.as_ref(),
            zones: &x.zones,
            levels: &x.levels,
            leading: &leading,
            clock: i.offset.is_some(),
            open: &open,
            price: x.price,
            spread: spread.unwrap_or(0.0),
            atr: x.atr,
            units: u,
            reasons,
        })
    };
    let mut setup = setup(reasons);
    if setup.plan.is_some() {
        risk = assess(&i.risk, i.account, i.deals, i.contract, setup.plan.as_ref());
        // A stop that would break a limit.
        for (left, reason) in [(risk.daily_left, Reason::DailyLoss), (risk.max_left, Reason::MaxLoss)] {
            if risk.money.zip(left).is_some_and(|(money, left)| money > left) && !setup.reasons.contains(&reason) {
                setup.reasons.push(reason);
                setup.state = SetupState::NoTrade;
            }
        }
    }

    let mut out = Analysis {
        revision: String::new(),
        symbol: i.symbol.into(),
        timeframe: i.tf(),
        digits: i.digits,
        unit: u.unit,
        price: x.price,
        data,
        log: log(i, &x, &rows),
        matrix: rows.into_iter().map(|r| r.0).collect(),
        bias,
        structure,
        levels: x.levels,
        tick_volume,
        volatility,
        setup,
        risk,
    };
    out.revision = hash(&out);
    out
}

fn volatility(i: &Input, u: Units) -> Volatility {
    let value = |c: &[Candle]| series::last(&atr(closed(c), series::ATR));
    let atrs = [(Timeframe::M15, i.m15), (Timeframe::H1, i.h1), (Timeframe::H4, i.h4)].into_iter();
    let (expected, today) = expected_day(i.d1).unzip();
    let range = today.map(|d| d.high - d.low);
    let h1 = atr(closed(i.h1), series::ATR);
    let regime = series::last(&h1).and_then(|now| {
        let known: Vec<f64> = h1.iter().copied().filter(|v| v.is_finite()).collect();
        let below = known.iter().filter(|v| **v < now).count() as f64 / known.len() as f64;
        (known.len() >= 100).then_some(match below {
            b if b >= 0.75 => Grade::High,
            b if b <= 0.25 => Grade::Low,
            _ => Grade::Normal,
        })
    });
    Volatility {
        atr: atrs
            .filter_map(|(tf, c)| {
                value(c).map(|p| Atr { timeframe: tf, price: round(p, u.digits + 1), pips: u.pips(p) })
            })
            .collect(),
        day_expected: expected.map(|e| u.pips(e)),
        day_range: range.map(|r| u.pips(r)),
        day_used: range.zip(expected).map(|(r, e)| round(100.0 * r / e, 0)),
        day_high: today.zip(expected).map(|(d, e)| round(d.low + e, u.digits)),
        day_low: today.zip(expected).map(|(d, e)| round(d.high - e, u.digits)),
        regime,
    }
}

/// The average range of the 14 days before today, and today. Short Sunday
/// candles would distort it.
fn expected_day(d1: &[Candle]) -> Option<(f64, &Candle)> {
    let (today, before) = d1.split_last()?;
    let usual: Vec<f64> =
        before.iter().rev().filter(|d| clock::weekday(d.time) != 0).take(14).map(|d| d.high - d.low).collect();
    let average = usual.iter().sum::<f64>() / usual.len().max(1) as f64;
    (usual.len() == 14 && average > 0.0).then_some((average, today))
}

/// What happened in the last three days, newest first.
fn log(i: &Input, x: &Common, rows: &[(Row, Found); 4]) -> Vec<Note> {
    const MOST: usize = 60;
    let Some(last) = i.m15.last() else { return i.notes.clone() };
    let from = last.time - 3 * DAY;
    let mut out = i.notes.clone();
    for l in x.named.iter().chain(x.levels.iter().filter(|l| l.kind == LevelKind::Equal)) {
        out.extend(of_level(l).filter(|n| n.time >= from));
    }
    for (row, found) in rows {
        out.extend(of_breaks(row.timeframe, found, from));
    }
    out.sort_by_key(|n| std::cmp::Reverse(n.time));
    out.truncate(MOST);
    out
}

/// How far back killzones are shown.
const KILLZONE_DAYS: i64 = 5;

/// What happened to a level. It can be swept first and broken later.
pub(crate) fn of_level(l: &Level) -> impl Iterator<Item = Note> + use<> {
    let swept = l.reached.filter(|_| l.state != LevelState::Testing && l.broken != l.reached);
    let (level, high, price) = (l.kind, l.high, l.price);
    [(NoteKind::Swept, swept), (NoteKind::Broken, l.broken)].into_iter().filter_map(move |(kind, time)| {
        let (level, high, price) = (Some(level), Some(high), Some(price));
        Some(Note { time: time?, kind, timeframe: None, level, high, direction: None, price })
    })
}

/// The breaks of a timeframe since `from`, newest first.
pub(crate) fn of_breaks(tf: Timeframe, found: &Found, from: i64) -> impl Iterator<Item = Note> {
    let breaks = found.breaks.iter().rev().map(|b| b.info).take_while(move |b| b.time >= from);
    // Every BOS of a low timeframe would bury the rest.
    breaks.filter(move |b| b.kind != BreakKind::Bos || tf != Timeframe::M15).map(move |b| Note {
        time: b.time,
        kind: if b.kind == BreakKind::Bos { NoteKind::Bos } else { NoteKind::Choch },
        timeframe: Some(tf),
        level: None,
        high: None,
        direction: Some(b.direction),
        price: Some(b.price),
    })
}

pub fn overlays(i: &Input) -> Overlays {
    let x = i.common();
    let c = closed(i.chart);
    let some = |v: Vec<f64>| -> Vec<Option<f64>> {
        v.into_iter().map(|v| v.is_finite().then(|| round(v, i.digits + 1))).collect()
    };
    let values = closes(c);
    let fine = closed(i.fine());
    let own = length(i.tf());
    let average = if own < DAY {
        // The last finer candle that ended with this one.
        let at = |k: &Candle| fine.partition_point(|f| f.time < k.time + own).checked_sub(1);
        c.iter().map(|k| at(k).filter(|&f| fine[f].time >= k.time).map_or(f64::NAN, |f| x.vwap[f])).collect()
    } else {
        vec![]
    };
    let v = volatility(i, x.units);
    // Inside one or two candles there is nothing to see of a session, a day or a week.
    let fits = |k: LevelKind| {
        let candle = length(i.tf());
        match k {
            LevelKind::Asia | LevelKind::London | LevelKind::NewYork => candle < 4 * HOUR,
            LevelKind::PreviousDay => candle < DAY,
            LevelKind::PreviousWeek => candle < 7 * DAY,
            LevelKind::Equal | LevelKind::Swing => true,
        }
    };
    // Distances change with each price, and nothing here shows them.
    let still = |mut l: Vec<Level>| {
        l.retain(|l| fits(l.kind));
        l.iter_mut().for_each(|l| l.distance = None);
        l
    };
    let killzones = i.offset.map(|o| {
        let tf = if length(i.tf()) < length(Timeframe::M15) { i.tf() } else { Timeframe::M15 };
        let mut all = killzones(i.fine(), tf, i.now, o, KILLZONE_DAYS);
        if own > HOUR {
            all.ranges.clear();
        }
        all
    });
    let origin = x.found.range.map(|(low, high)| c[low.min(high)].time);
    let zones = x.zones.into_iter().map(|z| Zone { distance: None, ..z }).collect();
    let mut out = Overlays {
        revision: String::new(),
        symbol: i.symbol.into(),
        timeframe: i.tf(),
        end: c.last().map_or(0, |k| k.time),
        averages: [i.risk.reading.average, i.risk.reading.slow],
        ema50: some(ema(&values, i.risk.reading.average)),
        ema200: some(ema(&values, i.risk.reading.slow)),
        vwap: some(average),
        sessions: if fits(LevelKind::Asia) { x.sessions } else { vec![] },
        levels: still(x.levels),
        zones,
        swings: x.found.pivots.iter().map(|p| p.swing).collect(),
        breaks: x.found.breaks.iter().map(|b| b.info).collect(),
        range: x.range.map(|r| Range { location: None, ..r }),
        range_from: origin,
        ote: ote(c, &x.found, i.digits, &i.risk.reading),
        killzones,
        profile: x.profile,
        session_profile: x.session_profile,
        day_from: i.d1.last().map(|d| d.time),
        day_high: v.day_high,
        day_low: v.day_low,
    };
    out.revision = hash(&out);
    out
}
