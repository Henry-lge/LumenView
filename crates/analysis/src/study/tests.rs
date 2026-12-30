//! Hand-made data with a known meaning, or drawn from a known distribution.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use async_trait::async_trait;
use lumenview_api::*;
use serde_json::json;
use tokio::sync::broadcast;

use super::Tick;
use super::math::{Dice, correlation, quantile};
use super::*;
use crate::build::Units;
use crate::clock::{DAY, HOUR, MINUTE};
use crate::hours::Hours;
use crate::reading::Reading;
use crate::risk::{Limit, RiskSettings};
use crate::types::{Direction, LevelKind, SessionKind};

/// Monday, 12 January 2026.
const MONDAY: i64 = 1_768_176_000_000;

fn candle(time: i64, open: f64, high: f64, low: f64, close: f64) -> Candle {
    Candle { time, open, high, low, close, tick_volume: 100, closed: true }
}

fn close_to(a: f64, b: f64, within: f64) {
    assert!((a - b).abs() <= within, "{a} is not {b}");
}

fn eurusd() -> Units {
    Units::of("EURUSD", 5)
}

/// Between -1 and 1, evenly.
fn noise(d: &mut Dice) -> f64 {
    d.below(2_000_001) as f64 / 1e6 - 1.0
}

/// Candles whose closes follow these returns, without wicks.
fn walk(step: i64, returns: impl IntoIterator<Item = f64>) -> Vec<Candle> {
    let mut p = 1.0;
    let one = |(i, r): (usize, f64)| {
        let open = p;
        p *= f64::exp(r);
        candle(MONDAY + i as i64 * step, open, open.max(p), open.min(p), p)
    };
    returns.into_iter().enumerate().map(one).collect()
}

#[test]
fn statistics() {
    assert_eq!(quantile(&[1.0, 2.0, 3.0, 5.0], 0.5), Some(2.5));
    assert_eq!((quantile(&[], 0.5), quantile(&[7.0], 0.9)), (None, Some(7.0)));
    close_to(correlation(&[1.0, 2.0, 3.0], &[-2.0, -4.0, -6.0]).unwrap(), -1.0, 1e-12);
    assert_eq!(correlation(&[1.0, 2.0, 3.0], &[1.0, 1.0, 1.0]), None, "one side does not move");
}

#[test]
fn realized_volatility_finds_the_true_one() {
    // 400 steps within each minute, so 0.01 percent per minute.
    let mut d = Dice(1);
    let step = 0.0001 / 20.0;
    let mut p = 1.0f64;
    let c: Vec<Candle> = (0..3000)
        .map(|i| {
            let (open, mut high, mut low) = (p, p, p);
            for _ in 0..400 {
                p *= if d.below(2) == 0 { 1.0 + step } else { 1.0 - step };
                (high, low) = (high.max(p), low.min(p));
            }
            candle(MONDAY + i * MINUTE, open, high, low, p)
        })
        .collect();
    let v = realized(&c, eurusd()).unwrap();
    assert_eq!(v.windows.iter().map(|w| w.minutes).collect::<Vec<_>>(), [60, 240, 1440]);
    let day = &v.windows[2];
    let truth = 0.01 * 1440f64.sqrt();
    for v in [day.parkinson, day.garman_klass, day.close_to_close] {
        close_to(v, truth, 0.08 * truth);
    }
    close_to(v.windows[0].ratio.unwrap(), 1.0, 0.3);
    assert_eq!(day.ratio, None, "one day before is not enough to compare");
    assert!(realized(&c[..30], eurusd()).is_none());
}

#[test]
fn cones_rank_the_present() {
    let calm = (0..300).map(|i| if i % 2 == 0 { 0.001 } else { -0.001 });
    let wild = (0..10).map(|i| if i % 2 == 0 { 0.01 } else { -0.01 });
    let c = cones(&walk(DAY, calm.chain(wild))).unwrap();
    let ten = &c.cones[1];
    assert_eq!((ten.days, ten.now), (10, ten.max));
    // Ten moves of 1 percent to either side: 1 * sqrt(10 / 9) a day.
    close_to(ten.now, (10.0f64 / 9.0).sqrt() * 252f64.sqrt(), 0.01);
    close_to(ten.median, ten.now / 10.0, 0.01);
    assert!(ten.rank > 99.0, "{}", ten.rank);
    assert!(cones(&walk(DAY, [0.01; 14])).is_none());
}

#[test]
fn expected_move_from_the_same_hours() {
    // Each day rises from 12 to 16 o'clock by 1, 2, 3 ... pips a quarter of an hour, and rests otherwise.
    let mut c = Vec::new();
    for day in 0..12 {
        for i in 0..96 {
            let at = |i: i64| 1.0 + (day + 1) as f64 * 0.0001 * (i - 48).clamp(0, 16) as f64;
            let t = MONDAY + day * DAY + i * 15 * MINUTE;
            c.push(candle(t, at(i), at(i + 1), at(i), at(i + 1)));
        }
    }
    let now = MONDAY + 12 * DAY + 12 * HOUR + 60_000;
    let e = expected(&c, 1.0, now, now + 4 * HOUR - 60_000, eurusd()).unwrap();
    assert_eq!(e.days, 12);
    // 16 to 192 pips, half of them stayed within the middle between the 6th and 7th.
    assert_eq!(e.half, 104.0);
    assert_eq!(e.low, 1.0, "it never fell");
    close_to(e.high, 1.0 + e.usual * 0.0001, 1e-5);
    assert!(expected(&c, 1.0, now, now - 1, eurusd()).is_none());

    // London is open at 10 UTC in winter until 17, the broker's clock is two hours ahead.
    let ten = MONDAY + 10 * HOUR;
    assert_eq!(session_end(ten, Some(2 * HOUR), &Hours::USUAL), MONDAY + 19 * HOUR);
    assert_eq!(session_end(MONDAY + 22 * HOUR + MINUTE, Some(HOUR), &Hours::USUAL), MONDAY + DAY);
}

#[test]
fn correlation_matrix() {
    let mut d = Dice(2);
    let r: Vec<f64> = (0..300).map(|_| 0.001 * noise(&mut d)).collect();
    let other: Vec<f64> = (0..300).map(|_| 0.001 * noise(&mut d)).collect();
    // Goes along at first, and against in the last 100.
    let turned = r.iter().enumerate().map(|(i, v)| if i < 200 { *v } else { -v });
    let mut all = vec![
        ("A".to_owned(), walk(HOUR, r.clone())),
        ("B".to_owned(), walk(HOUR, turned)),
        ("C".to_owned(), walk(HOUR, other)),
        ("NEW".to_owned(), walk(HOUR, r[..20].to_vec())),
    ];
    // A missing candle must not shift the others against each other.
    all[1].1.remove(250);
    let c = correlations(&all, Timeframe::H1, 90).unwrap();
    assert_eq!((c.symbols.len(), &c.missing[..]), (3, &["NEW".to_owned()][..]));
    assert_eq!((c.now[0][0], c.now[0][1]), (Some(1.0), Some(-1.0)));
    assert!(c.before[0][1].unwrap() > 0.7, "{:?}", c.before);
    assert!(c.now[0][2].unwrap().abs() < 0.35);
    let path = &c.rolling[0].points;
    assert!(path.len() <= 100 && path[0].value == Some(1.0) && path.last().unwrap().value == Some(-1.0));
    assert_eq!(path.last().unwrap().time, MONDAY + 299 * HOUR);
    assert!(correlations(&all[..1], Timeframe::H1, 90).is_none());
}

#[test]
fn currency_strength_from_dollar_pairs() {
    let flat = || walk(HOUR, [0.0; 30]);
    let up = || walk(HOUR, (0..30).map(|i| if i < 20 { 0.0 } else { 0.001 }));
    let pairs = [("EUR", false, up()), ("GBP", false, flat()), ("JPY", true, up()), ("CHF", true, vec![])];
    let s = strengths(&pairs, Timeframe::H1, 10).unwrap();
    let order: Vec<_> = s.currencies.iter().map(|c| c.currency.as_str()).collect();
    assert_eq!((order[0], order[3]), ("EUR", "JPY"), "a rising USDJPY is a falling yen");
    close_to(s.currencies.iter().map(|c| c.change).sum(), 0.0, 0.01);
    // EURJPY rose by twice the 1 percent.
    close_to(s.currencies[0].change - s.currencies[3].change, 2.0, 0.21);
    assert_eq!((s.missing, s.times.len()), (vec!["CHF".to_owned()], 11));
}

#[test]
fn who_moves_first() {
    let mut d = Dice(3);
    let r: Vec<f64> = (0..600).map(|_| 0.001 * noise(&mut d)).collect();
    let a = walk(MINUTE, r[3..].to_vec());
    let b = walk(MINUTE, r[..597].iter().map(|v| v + 0.0005 * noise(&mut d)));
    let l = lead_lag(("A", &a), ("B", &b), Timeframe::M1, 10).unwrap();
    assert_eq!((l.leader, l.by, l.lags.len()), (Leader::A, 3, 21));
    let l = lead_lag(("B", &b), ("A", &a), Timeframe::M1, 10).unwrap();
    assert_eq!((l.leader, l.by), (Leader::B, 3));
    let c = walk(MINUTE, (0..597).map(|_| 0.001 * noise(&mut d)));
    assert_eq!(lead_lag(("A", &a), ("C", &c), Timeframe::M1, 10).unwrap().leader, Leader::None);
    assert!(lead_lag(("A", &a[..40]), ("C", &c), Timeframe::M1, 10).is_none());
}

/// Straight moves from point to point, ten candles each.
fn path(points: &[f64]) -> Vec<Candle> {
    let mut out = Vec::new();
    for (n, w) in points.windows(2).enumerate() {
        for k in 0..10 {
            let at = |k: usize| w[0] + (w[1] - w[0]) * k as f64 / 10.0;
            let (o, c) = (at(k), at(k + 1));
            out.push(candle(MONDAY + (n * 10 + k) as i64 * 15 * MINUTE, o, o.max(c) + 0.1, o.min(c) - 0.1, c));
        }
    }
    out
}

#[test]
fn only_one_makes_the_new_low() {
    let a = path(&[110.0, 120.0, 105.0, 115.0, 100.0, 112.0, 108.0]);
    let b = path(&[210.0, 220.0, 205.0, 215.0, 207.0, 214.0, 210.0]);
    let s = smt(("A", &a), ("B", &b), Timeframe::M15, &Reading::USUAL).unwrap();
    assert!(!s.inverse && !s.weak);
    let low = s.divergences.iter().find(|d| d.direction == Direction::Up).unwrap();
    assert!(low.a_beyond && low.a[1] < low.a[0] && low.b[1] > low.b[0], "{low:?}");
    assert!(smt(("A", &a), ("A", &a), Timeframe::M15, &Reading::USUAL).unwrap().divergences.is_empty());

    // The same against a symbol that runs the other way round.
    let c: Vec<Candle> =
        b.iter().map(|k| candle(k.time, 400.0 - k.open, 400.0 - k.low, 400.0 - k.high, 400.0 - k.close)).collect();
    let s = smt(("A", &a), ("C", &c), Timeframe::M15, &Reading::USUAL).unwrap();
    assert!(s.inverse && s.divergences.iter().any(|d| d.direction == Direction::Up && d.a_beyond));
}

fn info(name: &str, digits: u32, tick_value: Option<f64>) -> SymbolInfo {
    SymbolInfo {
        name: name.into(),
        description: None,
        path: None,
        digits,
        contract_size: None,
        tick_size: Some(10f64.powi(-(digits as i32))),
        tick_value,
        volume_min: None,
        volume_max: None,
        volume_step: None,
        tradable: None,
    }
}

fn position(ticket: &str, symbol: &str, side: Side, volume: f64, open_price: f64, sl: Option<f64>) -> Position {
    Position {
        ticket: ticket.into(),
        symbol: symbol.into(),
        side,
        volume,
        open_price,
        open_time: MONDAY,
        sl,
        tp: None,
        profit: None,
        swap: None,
        magic: None,
        comment: None,
    }
}

#[test]
fn exposure_by_currency() {
    // An account in dollars. A tick of one lot: 1 dollar in EURUSD, 1000 yen in USDJPY.
    let symbols = [
        info("EURUSD.a", 5, Some(1.0)),
        info("USDJPY.a", 3, Some(100.0 / 160.0)),
        info("GER40", 1, Some(0.1)),
        info("ODD", 2, None),
    ];
    let all = [
        position("1", "EURUSD.a", Side::Buy, 1.0, 1.2, Some(1.19)),
        position("2", "USDJPY.a", Side::Buy, 0.5, 160.0, None),
        position("3", "GER40", Side::Sell, 2.0, 20_000.0, Some(19_900.0)),
    ];
    let e = exposure(&all, &symbols, "USD");
    let net = |c: &str| e.currencies.iter().find(|x| x.currency == c).unwrap().net;
    assert_eq!((net("EUR"), net("JPY"), net("USD")), (120_000.0, -50_000.0, -70_000.0));
    assert_eq!((e.assets[0].symbol.as_str(), e.assets[0].net), ("GER40", -40_000.0));
    // 100 pips of one lot. The stop of the index is in profit.
    assert_eq!((e.stop_risk, &e.without_stop[..]), (Some(1000.0), &["2".to_owned()][..]));

    let odd = exposure(&[position("4", "ODD", Side::Buy, 1.0, 10.0, Some(9.0))], &symbols, "USD");
    assert_eq!((odd.stop_risk, odd.not_computable), (None, vec!["ODD".to_owned()]), "unknown is not 0");
    let none = exposure(&[], &symbols, "USD");
    assert_eq!((none.stop_risk, none.basis.caveats.len()), (Some(0.0), 0));

    let names = ["EURUSD", "EURUSDm", "XAUUSD.raw", "EURUSDX", "EUREUR", "GER40", "Übung1"];
    let found: Vec<_> = names.iter().map(|n| currencies(n).is_some()).collect();
    assert_eq!(found, [true, true, true, false, false, false, false]);
}

#[test]
fn ranges_of_days() {
    // Mondays move 50 pips, all other days 100. Candles of Sundays do not count.
    let c: Vec<Candle> = (0..70)
        .map(|i| {
            let range = [0.0050, 0.01, 0.01, 0.01, 0.01, 0.0, 0.0001][i % 7];
            candle(MONDAY + i as i64 * DAY, 1.0, 1.0 + range, 1.0, 1.0)
        })
        .collect();
    let r = day_ranges(&c, eurusd()).unwrap();
    assert_eq!((r.basis.count, r.range.median, r.range.low), (50, 100.0, 50.0));
    assert_eq!((r.weekdays[0].weekday, r.weekdays[0].median, r.weekdays[4].median), (1, 50.0, 100.0));
    assert_eq!(r.histogram.iter().map(|b| b.days).sum::<usize>(), 50);
}

#[test]
fn sweeps_by_hour() {
    // At 10:00 each day goes above the one before. On even days it falls back at once, on odd ones it stays.
    let mut c = Vec::new();
    let mut base = 100.0;
    for day in 0..5 {
        for i in 0..96 {
            let (even, t) = (day % 2 == 0, MONDAY + day * DAY + i * 15 * MINUTE);
            c.push(match i {
                40 if even => candle(t, base, base + 2.0, base, base),
                40.. if !even => candle(t, base + 2.0, base + 3.0, base + 1.5, base + 2.5),
                _ => candle(t, base, base + 1.0, base - 1.0, base),
            });
        }
        base += if day % 2 == 0 { 0.5 } else { 1.5 };
    }
    let (basis, all, asia) = sweeps(&c, None, 3, &Hours::USUAL);
    assert!(asia.is_empty(), "no sessions without the clock");
    let high = all.iter().find(|s| s.kind == LevelKind::PreviousDay && s.high).unwrap();
    // The first day may be cut off and the last still runs, and the one before it has no whole day after it.
    assert_eq!((high.cases, high.reached), (2, 2), "{high:?}");
    assert_eq!((high.swept, high.sweep_odds), (1, Some(50.0)));
    assert_eq!(high.hours.iter().map(|h| h.at).collect::<Vec<_>>(), [10]);
    assert!(basis.caveats.contains(&Caveat::FewSamples));
    assert!(sweeps(&[], Some(0), 3, &Hours::USUAL).1.is_empty());
}

#[test]
fn seasons() {
    // Rises by 0.1 percent at 9 o'clock on most days, and does nothing otherwise.
    let c: Vec<Candle> = (0..24 * 40)
        .map(|i| {
            let up = i % 24 == 9 && i / 24 % 4 != 0;
            candle(MONDAY + i * HOUR, 1.0, if up { 1.001 } else { 1.0 }, 1.0, if up { 1.001 } else { 1.0 })
        })
        .collect();
    let s = seasonality(&c, Season::Hour, eurusd()).unwrap();
    let nine = &s.slots[9];
    assert_eq!((nine.at, nine.count, nine.up, nine.mean, nine.range), (9, 40, 75.0, 0.075, 7.5));
    assert!(nine.t.unwrap() > 5.0 && s.slots[8].t.is_none());
    // Months, whose candles begin on the first.
    let months = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut t = 1_767_225_600_000; // 1 January 2026
    let mut c = Vec::new();
    for i in 0..36 {
        c.push(candle(t, 1.0, 1.1, 1.0, if i % 12 == 1 { 1.1 } else { 1.0 }));
        t += months[i % 12] * DAY;
    }
    let s = seasonality(&c, Season::Month, eurusd()).unwrap();
    assert_eq!((s.slots.len(), s.slots[1].at, s.slots[1].up, s.slots[2].up), (12, 2, 100.0, 0.0));
}

#[test]
fn regimes() {
    let series = |carry: f64, seed: u64| {
        let mut d = Dice(seed);
        let mut last = 0.0;
        let r = (0..1000).map(move |_| {
            last = carry * last + 0.001 * noise(&mut d);
            last
        });
        regime(&walk(HOUR, r), Timeframe::H1).unwrap()
    };
    let (trend, range, chance) = (series(0.4, 4), series(-0.4, 5), series(0.0, 6));
    assert_eq!(trend.regime, MarketRegime::Trend, "{trend:?}");
    assert_eq!(range.regime, MarketRegime::Range, "{range:?}");
    assert_eq!(chance.regime, MarketRegime::Unclear, "{chance:?}");
    close_to(chance.hurst, 0.5, 0.06);
    // An AR(1) with 0.4: the ratio for 2 candles is 1.4.
    close_to(trend.variance[0].ratio, 1.4, 0.1);

    // Calm for long, then three times as wild.
    let mut d = Dice(7);
    let r = (0..900).map(|i| if i % 300 < 200 { 0.001 } else { 0.004 } * noise(&mut d));
    let s = regime(&walk(HOUR, r), Timeframe::H1).unwrap();
    let states = s.states.unwrap();
    assert!(states.distinct && states.volatile_now > 90.0, "{states:?}");
    // The deviation of an even distribution is its half width by the root of 3.
    close_to(states.calm, 0.1 / 3f64.sqrt(), 0.01);
    close_to(states.volatile, 0.4 / 3f64.sqrt(), 0.04);
    assert_eq!(s.regime, MarketRegime::HighVolatility);
    assert!(regime(&walk(HOUR, [0.0; 100]), Timeframe::H1).is_none());
    assert!(regime(&walk(HOUR, [0.0; 500]), Timeframe::H1).is_none(), "nothing moved");
}

#[test]
fn market_profile_of_a_day() {
    // A and B between 10 and 20, then C to E in the upper half, F runs up to 40 and G to H stay there.
    let bars = [
        (10.0, 20.0),
        (10.0, 20.0),
        (15.0, 20.0),
        (15.0, 20.0),
        (15.0, 20.0),
        (15.0, 40.0),
        (35.0, 40.0),
        (35.0, 40.0),
    ];
    let c: Vec<Candle> =
        bars.iter().enumerate().map(|(i, (l, h))| candle(MONDAY + i as i64 * 30 * MINUTE, *l, *h, *l, *h)).collect();
    let p = market_profile(&c, 5, None, MONDAY + 4 * HOUR, 0, 70.0).unwrap();
    let d = &p.days[0];
    assert_eq!((p.days.len(), d.complete, d.step, d.bottom), (1, false, 1.0, 10.0));
    assert_eq!((d.balance_high, d.balance_low), (20.0, 10.0));
    assert_eq!((&d.rows[0][..], &d.rows[5][..]), (&[0, 1][..], &[0, 1, 2, 3, 4, 5][..]));
    assert!((15.0..=21.0).contains(&d.poc) && d.val >= 10.0 && d.vah < 35.0, "{d:?}");
    // F alone was between 21 and 34.
    assert_eq!((d.single_prints.len(), d.single_prints[0].bottom, d.single_prints[0].top), (1, 21.0, 35.0));
    assert!(d.buying_tail.is_none() && d.selling_tail.is_none());
    // Only the time from 1:00 to 2:00.
    let part = market_profile(&c, 5, Some((HOUR, 2 * HOUR)), MONDAY + 4 * HOUR, 0, 70.0).unwrap();
    assert_eq!((part.days[0].balance_low, part.days[0].complete, part.basis.count), (15.0, true, 6));
}

#[test]
fn average_since_a_moment() {
    let mut c: Vec<Candle> = (0..4).map(|i| candle(MONDAY + i * HOUR, 9.0, 9.0, 9.0, 9.0)).collect();
    c.push(candle(MONDAY + 4 * HOUR, 10.0, 10.0, 10.0, 10.0));
    c.push(Candle { tick_volume: 300, ..candle(MONDAY + 5 * HOUR, 14.0, 14.0, 14.0, 14.0) });
    let v = anchored(&c, Timeframe::H1, MONDAY + 4 * HOUR, 2).unwrap();
    assert_eq!((v.from, &v.vwap[..]), (MONDAY + 4 * HOUR, &[10.0, 13.0][..]));
    // 100 ticks 3 below and 300 ticks 1 above: the root of 3.
    close_to(v.deviation[1], 3f64.sqrt(), 1e-3);
    assert!(anchored(&c, Timeframe::H1, MONDAY - 1, 2).is_none(), "candles do not go back so far");

    let at = |a| resolve(a, &c, &[], Some(0), &Reading::USUAL);
    assert_eq!(at(Anchor::Time { time: MONDAY + 4 * HOUR + 5 }), Some(MONDAY + 4 * HOUR));
    assert_eq!((at(Anchor::Time { time: MONDAY - 5 }), at(Anchor::Day)), (None, Some(MONDAY)));
    assert_eq!(at(Anchor::Week), Some(MONDAY));
    let c = path(&[100.0, 110.0, 105.0, 120.0, 112.0]);
    let peak = c.iter().max_by(|a, b| a.high.total_cmp(&b.high)).unwrap().time;
    assert_eq!(resolve(Anchor::SwingHigh, &c, &[], None, &Reading::USUAL), Some(peak));
    let m15: Vec<Candle> = (0..96).map(|i| candle(MONDAY + i * 15 * MINUTE, 1.0, 1.0, 1.0, 1.0)).collect();
    let london = Anchor::Session { session: SessionKind::London };
    assert_eq!(resolve(london, &c, &m15, Some(0), &Reading::USUAL), Some(MONDAY + 8 * HOUR));
    assert_eq!(resolve(london, &c, &m15, None, &Reading::USUAL), None);
}

fn deal(position: &str, side: Side, entry: DealEntry, volume: f64, price: f64, profit: f64, time: i64) -> Deal {
    Deal {
        ticket: time.to_string(),
        order: "0".into(),
        position: position.into(),
        symbol: "EURUSD".into(),
        side,
        entry,
        volume,
        price,
        profit,
        commission: -1.0,
        swap: 0.0,
        time,
        magic: None,
        comment: None,
    }
}

#[test]
fn trades_from_deals() {
    use DealEntry::*;
    let deals = [
        deal("0", Side::Buy, Other, 0.0, 0.0, 5000.0, 1),
        deal("7", Side::Sell, Out, 1.0, 1.5, 9.0, 2), // opened before
        deal("8", Side::Buy, In, 1.0, 1.0, 0.0, 3),
        deal("8", Side::Sell, Out, 0.25, 1.4, 10.0, 4),
        deal("9", Side::Sell, In, 1.0, 1.0, 0.0, 5), // still open
        deal("8", Side::Sell, Out, 0.75, 1.2, 20.0, 6),
    ];
    let t = trades_of(&deals);
    assert_eq!(t.len(), 1);
    assert_eq!((t[0].side, t[0].open_time, t[0].close_time, t[0].profit), (Side::Buy, 3, 6, 27.0));
    close_to(t[0].close_price, 1.25, 1e-12);
}

fn trade(side: Side, from: i64, to: i64, open_price: f64, close_price: f64, profit: f64) -> Trade {
    Trade {
        symbol: "EURUSD".into(),
        side,
        volume: 1.0,
        open_time: from,
        open_price,
        close_time: to,
        close_price,
        profit,
        stop_loss: None,
    }
}

#[test]
fn how_far_trades_went() {
    let c: Vec<Candle> = [(1.0000, 1.0005), (0.9980, 1.0010), (1.0000, 1.0050), (0.9000, 1.1000)]
        .iter()
        .enumerate()
        .map(|(i, (l, h))| candle(MONDAY + i as i64 * MINUTE, *l, *h, *l, *h))
        .collect();
    let t = trade(Side::Buy, MONDAY + 5000, MONDAY + 2 * MINUTE + 5000, 1.0002, 1.0032, 30.0);
    let of = |t: &Trade| excursion(t, &c, Timeframe::M1, eurusd());
    let e = of(&t).unwrap();
    assert_eq!((e.mae, e.mfe, e.result), (22.0, 48.0, 30.0), "the wild candle came after it");
    let short = of(&Trade { side: Side::Sell, ..t.clone() }).unwrap();
    assert_eq!((short.mae, short.mfe, short.result), (48.0, 22.0, -30.0));
    assert!(of(&Trade { open_time: MONDAY - DAY, ..t.clone() }).is_none(), "no candles from then");
    assert_eq!(frame(&t), Timeframe::M1);
    assert_eq!(frame(&Trade { close_time: t.open_time + 3 * DAY, ..t }), Timeframe::M5);

    // Two winners that went 5 and 10 against the user, a loser that went 40.
    let one = |mae: f64, mfe: f64, result: f64| Excursion { mae, mfe, result, ..e.clone() };
    let all = excursions(vec![one(5.0, 30.0, 20.0), one(10.0, 30.0, 20.0), one(40.0, 8.0, -40.0)], 2).unwrap();
    let s = &all.symbols[0];
    assert_eq!((s.trades, s.winners, s.total, all.skipped), (3, 2, 0.0, 2));
    assert_eq!((s.winners_mae.unwrap()[0], s.losers_mfe.unwrap()[2]), (7.5, 8.0));
    let ten = s.stops.iter().find(|w| w.distance == 10.0).unwrap();
    // The second winner would have been stopped as well: 20 - 10 - 10.
    assert_eq!((ten.hit, ten.changed, ten.total), (2, 1, 0.0));
    let far = s.stops.iter().find(|w| w.distance > 10.0).unwrap();
    assert_eq!((far.hit, far.changed, far.total), (1, 0, super::super::types::round(40.0 - far.distance, 1)));
}

/// With whole days and results in money.
fn monte_carlo(
    trades: &[Trade],
    rules: &RiskSettings,
    balance: f64,
    horizon: usize,
    runs: usize,
    target: Option<f64>,
) -> Option<MonteCarlo> {
    let of = Simulation { horizon, runs, target, trades_per_day: None, risk_per_trade: None };
    super::monte_carlo(trades, rules, balance, of)
}

#[test]
fn a_simulation_with_trades_a_day_and_a_risk() {
    let none = RiskSettings::default();
    let run = |all: &[Trade], rules: &RiskSettings, trades_per_day, risk_per_trade| {
        let of = Simulation { horizon: 10, runs: 20_000, target: None, trades_per_day, risk_per_trade };
        super::monte_carlo(all, rules, 1000.0, of)
    };
    // Each wins twice its risk, whatever it was in money.
    let win = |i: i64, side, sl: Option<f64>| {
        let to = if side == Side::Buy { 1.002 } else { 0.998 };
        Trade { stop_loss: sl, ..trade(side, MONDAY + i * DAY, MONDAY + i * DAY + HOUR, 1.0, to, 5.0) }
    };
    let mut all: Vec<Trade> = (0..3).map(|i| win(i, Side::Buy, Some(0.999))).collect();
    all.extend((3..6).map(|i| win(i, Side::Sell, Some(1.001))));
    // Not known, or no first stop.
    all.extend([win(6, Side::Buy, None), win(7, Side::Buy, Some(1.001)), win(8, Side::Buy, Some(1.0))]);

    let m = run(&all, &none, Some(3), Some(1.0)).unwrap();
    assert_eq!((m.trades, m.without_stop, m.days, m.basis.count), (6, Some(3), 6, 6));
    assert_eq!(m.basis.to, Some(MONDAY + 5 * DAY + HOUR));
    close_to(m.balance[2], 1000.0 * 1.02f64.powi(30), 0.01);
    let m = run(&all, &none, None, Some(1.0)).unwrap();
    close_to(m.balance[2], 1000.0 * 1.02f64.powi(10), 0.01);
    let m = run(&all, &none, Some(3), None).unwrap();
    assert_eq!((m.trades, m.without_stop, m.balance), (9, None, [1150.0; 5]));
    assert_eq!(run(&all, &none, None, None), monte_carlo(&all, &none, 1000.0, 10, 20_000, None));

    // Single trades do not need many days, but whole days do.
    let one: Vec<Trade> = (0..6).map(|_| win(0, Side::Buy, Some(0.999))).collect();
    assert!(run(&one, &none, Some(3), Some(1.0)).is_some() && run(&one, &none, None, Some(1.0)).is_none());
    assert!(run(&one[..4], &none, Some(3), None).is_none(), "too few trades");
    assert!(run(&all[6..], &none, Some(3), Some(1.0)).is_none(), "no stop is known");

    // Half of the trades lose their risk of 1 %. A day breaks its limit of 2.5 % only if all three do.
    let mixed: Vec<Trade> = (0..40)
        .map(|i| Trade { close_price: if i % 2 == 0 { 1.001 } else { 0.999 }, ..win(i, Side::Buy, Some(0.999)) })
        .collect();
    let rules = RiskSettings { daily: Some(Limit { value: 2.5, percent: true }), ..Default::default() };
    let m = run(&mixed, &rules, Some(3), Some(1.0)).unwrap();
    close_to(m.daily_broken.unwrap(), 100.0 * (1.0 - 0.875f64.powi(10)), 1.5);
    assert!(run(&mixed, &none, Some(3), Some(100.0)).unwrap().balance[0] >= 0.0);

    // The work stays bounded.
    let of = Simulation { horizon: 250, runs: 20_000, target: None, trades_per_day: Some(9999), risk_per_trade: None };
    let broken = RiskSettings { daily: Some(Limit { value: -1e9, percent: false }), ..Default::default() };
    assert_eq!(super::monte_carlo(&mixed, &broken, 1000.0, of).unwrap().runs, 8000);
}

#[test]
fn rules_break_as_often_as_they_must() {
    let day = |i: i64, profit: f64| trade(Side::Buy, MONDAY + i * DAY, MONDAY + i * DAY + HOUR, 1.0, 1.0, profit);
    let rules = |daily: f64, max: f64| RiskSettings {
        daily: Some(Limit { value: daily, percent: false }),
        max: Some(Limit { value: max, percent: true }),
        start_balance: Some(1000.0),
        ..Default::default()
    };
    // One day in ten loses 100. Over 10 days 1 - 0.9^10 of the runs meet it.
    let all: Vec<Trade> = (0..10).map(|i| day(i, if i == 4 { -100.0 } else { 0.0 })).collect();
    let m = monte_carlo(&all, &rules(100.0, 50.0), 1000.0, 10, 20_000, None).unwrap();
    close_to(m.daily_broken.unwrap(), 100.0 * (1.0 - 0.9f64.powi(10)), 1.5);
    assert_eq!((m.max_broken, m.max_limit, m.target_reached), (Some(0.0), Some(500.0), None));
    assert_eq!(m, monte_carlo(&all, &rules(100.0, 50.0), 1000.0, 10, 20_000, None).unwrap(), "repeatable");

    // Without limits of the user there is nothing to break, and none is made up.
    let free = monte_carlo(&all, &RiskSettings::default(), 1000.0, 10, 1000, Some(50.0)).unwrap();
    assert_eq!((free.daily_broken, free.max_broken, free.any_broken), (None, None, None));
    assert_eq!(free.target_reached, Some(0.0));
    let wins: Vec<Trade> = (0..10).map(|i| day(i, 10.0)).collect();
    let m = monte_carlo(&wins, &rules(100.0, 50.0), 1000.0, 10, 100, Some(100.0)).unwrap();
    assert_eq!((m.target_reached, m.balance, m.drawdown[4]), (Some(100.0), [1100.0; 5], 0.0));
    // Losses of one day add up to the limit even if each alone does not.
    let split: Vec<Trade> = (0..5).flat_map(|i| [day(i, -60.0), day(i, -60.0)]).collect();
    let m = monte_carlo(&split, &rules(100.0, 50.0), 1000.0, 10, 100, None).unwrap();
    assert_eq!((m.daily_broken, m.broken_after), (Some(100.0), Some(1)));
    assert!(monte_carlo(&wins[..4], &rules(1.0, 1.0), 1000.0, 10, 100, None).is_none(), "too few days");
    assert!(monte_carlo(&wins, &rules(1.0, 1.0), 0.0, 10, 100, None).is_none());
}

#[test]
fn monte_carlo_follows_the_rules_of_the_account() {
    let day = |i: i64, profit: f64| trade(Side::Buy, MONDAY + i * DAY, MONDAY + i * DAY + HOUR, 1.0, 1.0, profit);
    let rules = |change: serde_json::Value| {
        let mut all = json!({
            "name": "", "startBalance": 1000.0, "since": MONDAY, "reset": {"minutes": 0, "zone": "broker"},
            "daily": null, "max": {"limit": {"value": 10.0, "percent": true}, "follows": "balance", "stopsAtStart": false},
            "target": {"value": 8.0, "percent": true}, "tradingDays": null, "gainDays": null, "bestDay": null,
            "lots": {"perOrder": null, "perSymbol": null, "total": null}, "openTrades": null, "noHedging": false,
            "news": null, "weekend": null, "own": [], "warnAt": 80, "lock": true, "early": 0.0, "unlock": "nextDay"
        });
        all.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let profile = serde_json::from_value(all).unwrap();
        // These are not asked any more.
        let limit = Some(Limit { value: 1.0, percent: false });
        RiskSettings {
            daily: limit,
            max: limit,
            start_balance: Some(1.0),
            rules: Some(crate::risk::AccountRules { profile, status: None }),
            ..Default::default()
        }
    };
    let shares = |m: &MonteCarlo| (m.target_reached, m.max_broken, m.daily_broken, m.still_open);

    // 40 a day from 1000 on: the target of 80 is there after two days, and a run ends with it.
    let wins: Vec<Trade> = (0..5).map(|i| day(i, 40.0)).collect();
    let m = monte_carlo(&wins, &rules(json!({})), 1000.0, 10, 100, None).unwrap();
    assert_eq!(shares(&m), (Some(100.0), Some(0.0), None, Some(0.0)));
    assert_eq!((m.by_rules, m.balance[2], m.max_limit, m.daily_limit), (true, 1080.0, Some(100.0), None));
    let m = monte_carlo(&wins, &rules(json!({})), 1000.0, 1, 100, None).unwrap();
    assert_eq!(shares(&m), (Some(0.0), Some(0.0), None, Some(100.0)));

    // The limit has followed the balance up to 1050, so it breaks at 950 and not at 900.
    let losses: Vec<Trade> = (0..5).map(|i| day(i, -50.0)).collect();
    let m = monte_carlo(&losses, &rules(json!({})), 1050.0, 10, 100, None).unwrap();
    assert_eq!((shares(&m), m.broken_after), ((Some(0.0), Some(100.0), None, Some(0.0)), Some(2)));
    assert_eq!(m.max_floor, Some(950.0));
    let daily = json!({"daily": {"limit": {"value": 5.0, "percent": true}, "base": "balance"}});
    let m = monte_carlo(&losses, &rules(daily), 1050.0, 10, 100, None).unwrap();
    assert_eq!((m.daily_broken, m.max_broken, m.broken_after), (Some(100.0), Some(0.0), Some(1)));

    let mixed: Vec<Trade> = (0..10).map(|i| day(i, if i % 2 == 0 { 30.0 } else { -30.0 })).collect();
    let m = monte_carlo(&mixed, &rules(json!({})), 1000.0, 20, 5000, None).unwrap();
    let sum = m.target_reached.unwrap() + m.any_broken.unwrap() + m.still_open.unwrap();
    close_to(sum, 100.0, 0.2);
}

fn quote(symbol: &str, time: i64, bid: f64, spread: f64) -> Quote {
    Quote { symbol: symbol.into(), bid, ask: bid + spread, time, received_at: time, stale: false }
}

/// One tick a second.
fn ticks(bids: &[f64]) -> Vec<Tick> {
    let one = |(i, &bid): (usize, &f64)| {
        let time = MONDAY + i as i64 * 1000;
        Tick { time, at: time, bid, ask: bid + 0.1, gap: false }
    };
    bids.iter().enumerate().map(one).collect()
}

#[test]
fn the_tape_knows_its_gaps() {
    let mut t = Tape::default();
    t.add(&quote("A", 1, 1.0, 0.1));
    t.add(&Quote { stale: true, ..quote("A", 2, 1.0, 0.1) });
    t.add(&quote("A", 3, 0.0, 0.1));
    t.interrupt();
    t.add(&quote("A", 4, 1.0, 0.1));
    t.add(&quote("A", 5, 1.0, 0.1));
    t.add(&quote("B", 5, 1.0, 0.1));
    let gaps = |s: &str, from| t.read(s, from).iter().map(|t| (t.time, t.gap)).collect::<Vec<_>>();
    assert_eq!(gaps("A", 0), [(1, false), (4, true), (5, false)]);
    assert_eq!((gaps("A", 5).len(), gaps("B", 0), gaps("C", 0)), (1, vec![(5, false)], vec![]));
}

#[test]
fn the_tape_has_an_end() {
    let mut t = Tape::default();
    for i in 0..200_005 {
        t.add(&quote("A", i, 1.0, 0.1));
    }
    let all = t.read("A", 0);
    assert_eq!((all.len(), all[0].time), (200_000, 5));
}

#[test]
fn profile_of_ticks() {
    let t = ticks(&[1.0, 1.1, 1.1, 1.1, 1.2, 1.5]);
    let p = recorded_profile(&t, &[], 1, &Reading::USUAL).unwrap();
    assert_eq!(p.profile.rows, [0.333, 1.0, 0.333, 0.0, 0.0, 0.333], "each price has its own row");
    close_to(p.profile.poc, 1.15, 1e-9);
    assert_eq!((p.coverage.percent, p.basis.count), (None, 6));
    assert!(p.basis.caveats.contains(&Caveat::RecordedOnly));
    assert!(recorded_profile(&[], &[], 1, &Reading::USUAL).is_none());
}

#[test]
fn coverage_against_the_server() {
    // Two whole minutes with 60 of our ticks each, of which the server had 100.
    let t = ticks(&(0..240).map(|i| 1.0 + f64::from(i % 2) / 10.0).collect::<Vec<_>>());
    let m1: Vec<Candle> = (0..3).map(|i| candle(MONDAY + i * MINUTE, 1.0, 1.1, 1.0, 1.0)).collect();
    let p = recorded_profile(&t, &m1, 1, &Reading::USUAL).unwrap();
    assert_eq!(p.coverage.percent, Some(60.0));
    assert!(p.basis.caveats.contains(&Caveat::Gaps));
}

#[test]
fn footprint_by_the_tick_rule() {
    // Unknown first, up, up, unchanged counts like the one before, down.
    let mut t = ticks(&[10.0, 11.0, 12.0, 12.0, 11.0]);
    let f = footprint(&t, &[], Timeframe::M1, 30, Some(1.0), 0, &Reading::USUAL).unwrap();
    let rows: Vec<_> = f.bars[0].rows.iter().map(|r| (r.price, r.up, r.down)).collect();
    assert_eq!(rows, [(11.0, 1, 1), (12.0, 2, 0)]);
    assert_eq!((f.bars[0].delta, f.bars[0].ticks, f.bars[0].partial), (2, 4, true));
    // After a gap the direction is unknown again.
    t[2].gap = true;
    assert_eq!(footprint(&t, &[], Timeframe::M1, 30, Some(1.0), 0, &Reading::USUAL).unwrap().bars[0].ticks, 2);
    // A spread that widens to both sides is no move.
    let still: Vec<Tick> = (0..9)
        .map(|i| Tick { time: MONDAY + i, at: 0, bid: 10.0 - i as f64, ask: 10.0 + i as f64, gap: false })
        .collect();
    assert!(footprint(&still, &[], Timeframe::M1, 30, Some(1.0), 0, &Reading::USUAL).is_none());

    // 12 times up at 11, and down only twice below.
    let bids: Vec<f64> =
        [vec![10.0, 11.0, 10.0, 11.0, 10.0], vec![11.0; 10], vec![12.0]].into_iter().flatten().collect();
    let f = footprint(&ticks(&bids), &[], Timeframe::M1, 30, Some(1.0), 0, &Reading::USUAL).unwrap();
    let of: Vec<_> = f.bars[0].rows.iter().map(|r| r.imbalance).collect();
    assert_eq!(of, [None, Some(Imbalance::Buy), None]);

    // The sum goes on over bars, also over those that are cut.
    let up: Vec<f64> = (0..180).map(f64::from).collect();
    let marked = |r: Reading| {
        let f = footprint(&ticks(&bids), &[], Timeframe::M1, 30, Some(1.0), 0, &r).unwrap();
        f.bars.iter().flat_map(|b| &b.rows).filter(|r| r.imbalance.is_some()).count()
    };
    assert!(marked(Reading::USUAL) > 0);
    assert_eq!(marked(Reading { outweigh_from: 100, ..Reading::USUAL }), 0);
    let f = footprint(&ticks(&up), &[], Timeframe::M1, 1, None, 0, &Reading::USUAL).unwrap();
    assert_eq!((f.bars.len(), f.bars[0].delta, f.bars[0].cumulative), (1, 60, 179));
}

#[test]
fn speed_and_spread() {
    // Ten minutes with a tick every 6 seconds, then one with a tick each second and three times the spread.
    let mut t = Vec::new();
    for i in 0..100 {
        let time = MONDAY + i * 6000;
        t.push(Tick { time, at: time, bid: 1.0, ask: 1.0001, gap: false });
    }
    for i in 0..60 {
        let time = MONDAY + 10 * MINUTE + i * 1000;
        t.push(Tick { time, at: time, bid: 1.0, ask: 1.0003, gap: false });
    }
    let f = flow(&t, &[], Timeframe::M1, 3, eurusd()).unwrap();
    let last = f.slots.last().unwrap();
    assert_eq!((f.slots.len(), last.ticks, last.spread, last.widest), (3, 60, 3.0, 3.0));
    assert_eq!((last.speed, last.spread_ratio), (Some(6.0), Some(3.0)));
    assert_eq!((f.speed_now, f.spread_now), (Some(6.0), Some(3.0)));
    let short = flow(&t[..5], &[], Timeframe::M1, 3, eurusd()).unwrap();
    assert_eq!((short.speed_now, short.spread_now, short.slots[0].speed), (None, None, None));
}

#[test]
fn bars_without_time() {
    let shape = |bids: &[f64], rule| -> Vec<(f64, f64, bool)> {
        let all = tick_bars(&ticks(bids), &[], rule, 100, 0).unwrap().bars;
        all.iter().map(|b| (b.open, b.close, b.closed)).collect()
    };
    let five = [10.0, 11.0, 12.0, 11.0, 13.0];
    assert_eq!(shape(&five, BarRule::Ticks { size: 2 }), [(10.0, 11.0, true), (12.0, 11.0, true), (13.0, 13.0, false)]);
    let range = shape(&[10.0, 12.0, 13.0, 11.0, 10.0], BarRule::Range { size: 2.0 });
    assert_eq!(range, [(10.0, 12.0, true), (13.0, 11.0, true), (10.0, 10.0, false)]);
    // Two bricks up, 1 down is no turn, 2 down is one.
    let renko = shape(&[10.0, 12.0, 11.0, 10.0], BarRule::Renko { size: 1.0 });
    assert_eq!(renko, [(10.0, 11.0, true), (11.0, 12.0, true), (11.0, 10.0, true)]);
    assert!(tick_bars(&ticks(&five), &[], BarRule::Range { size: 0.1 }, 9, 0).is_none(), "below a point");
    assert!(tick_bars(&ticks(&five), &[], BarRule::Ticks { size: 0 }, 9, 0).is_none());
    assert!(tick_bars(&ticks(&five), &[], BarRule::Renko { size: f64::NAN }, 9, 0).is_none());
}

#[test]
fn bubbles_where_it_was_busy() {
    // One tick each second that wanders, and 40 rising at once at one place.
    let mut t: Vec<Tick> = ticks(&(0..300).map(|i| 100.0 + f64::from(i % 20)).collect::<Vec<_>>());
    let at = MONDAY + 300_000;
    t.push(Tick { time: at, at, bid: 109.0, ask: 109.1, gap: false });
    t.extend((0..40).map(|i| Tick { time: at, at, bid: 110.0, ask: 110.1 + f64::from(i) * 0.1, gap: false }));
    let b = bubbles(&t, &[], Timeframe::M1, 100, None, 0, &Reading::USUAL).unwrap();
    let big = b.bubbles.iter().max_by_key(|b| b.ticks).unwrap();
    assert_eq!((big.time, big.size, big.up), (at, 1.0, 98.0), "one of them came down to it");
    close_to(big.price, 110.0, 0.1);
    assert!(big.ticks >= 40 && b.bubbles.len() < 20, "{:?}", b.bubbles);
    assert!(bubbles(&[], &[], Timeframe::M1, 100, None, 0, &Reading::USUAL).is_none());

    // The same again three seconds later is one bubble within 12 seconds, and two within one.
    let at = at + 3000;
    t.extend((0..40).map(|i| Tick { time: at, at, bid: 110.0, ask: 110.1 + f64::from(i) * 0.1, gap: false }));
    let large = |seconds| {
        let b = bubbles(&t, &[], Timeframe::M1, 100, seconds, 0, &Reading::USUAL).unwrap();
        b.bubbles.iter().filter(|b| b.ticks >= 40).map(|b| (b.time, b.ticks)).collect::<Vec<_>>()
    };
    assert_eq!(large(None), large(Some(12)));
    assert!(large(None).len() == 1 && large(None)[0].1 >= 80, "{:?}", large(None));
    assert_eq!(large(Some(1)).iter().map(|b| b.0).collect::<Vec<_>>(), [at - 3000, at]);
}

#[test]
fn as_many_bubbles_as_the_user_wants() {
    let one = |group: i64, i: i64| {
        let at = MONDAY + group * 20_000;
        Tick { time: at, at, bid: 100.0 + group as f64, ask: 101.0 + group as f64 + i as f64 * 0.1, gap: false }
    };
    let t: Vec<Tick> = (0..10).flat_map(|g| (0..10 + g).map(move |i| one(g, i))).collect();
    let count = |busy: f64| {
        let r = Reading { busy, ..Reading::USUAL };
        bubbles(&t, &[], Timeframe::M1, 100, None, 0, &r).unwrap().bubbles.len()
    };
    assert!(count(10.0) < count(50.0) && count(50.0) < count(100.0));
}

#[test]
fn absorbed_after_a_fall() {
    let bar = |i: i64, open: f64, close: f64, ticks: u64| Candle {
        tick_volume: ticks,
        ..candle(MONDAY + i * MINUTE, open, open.max(close) + 0.5, open.min(close) - 0.5, close)
    };
    let mut c: Vec<Candle> = (0..60).map(|i| bar(i, 100.0, 100.0 + (i % 2) as f64, 100)).collect();
    c.extend((0..10).map(|i| bar(60 + i, 100.0 - i as f64, 99.0 - i as f64, 100)));
    // Five times the ticks and half the range, then up again.
    c.push(bar(70, 90.0, 90.0, 500));
    c.push(bar(71, 90.0, 90.0, 300));
    let fresh = absorption(&c, Timeframe::M1, &Reading::USUAL).unwrap();
    assert_eq!((fresh.places.len(), fresh.places[0].held), (1, None), "too early to say");
    c.extend((0..10).map(|i| bar(72 + i, 90.0 + i as f64, 91.0 + i as f64, 100)));
    let found = absorption(&c, Timeframe::M1, &Reading::USUAL).unwrap().places;
    let p = &found[0];
    assert_eq!((p.from, p.to), (MONDAY + 70 * MINUTE, MONDAY + 72 * MINUTE));
    assert_eq!((p.effort, p.direction, p.held), (4.0, Some(Direction::Up), Some(true)));
    // Many ticks with a wide range are just a strong move.
    c.push(bar(82, 100.0, 110.0, 900));
    assert_eq!(absorption(&c, Timeframe::M1, &Reading::USUAL).unwrap().places.len(), 1);
    let places = |r: Reading| absorption(&c, Timeframe::M1, &r).unwrap().places.len();
    assert_eq!(places(Reading { effort: 6.0, ..Reading::USUAL }), 0);
    assert_eq!(places(Reading { result: 0.1, ..Reading::USUAL }), 0);
}

#[test]
fn every_sweep_in_the_chart() {
    let mut c = path(&[100.0, 110.0, 104.0, 108.0, 100.0, 106.0, 102.0]);
    let next = |c: &[Candle]| c.last().unwrap().time + 15 * MINUTE;
    let events = |c: &[Candle]| sweep_events(c, Timeframe::M15, Units::of("X", 1), &Reading::USUAL).unwrap().sweeps;
    let before = events(&c).len();
    // Above the high of 108.1, but back at once.
    let t = next(&c);
    c.push(candle(t, 102.0, 109.1, 102.0, 103.0));
    let all = events(&c);
    assert_eq!(all.len(), before + 1);
    let s = &all[0];
    assert_eq!((s.time, s.back, s.direction, s.kind), (t, t, Direction::Down, LevelKind::Swing));
    close_to(s.price, 108.1, 1e-9);
    // 106.1 went at the same time.
    assert_eq!((s.levels, s.depth, s.extreme), (2, 1.0, 109.1));
    // What was found stays, also when the level is lost later.
    for i in 0..5 {
        c.push(candle(next(&c), 120.0 + i as f64, 121.0 + i as f64, 119.0, 120.5 + i as f64));
    }
    let later = events(&c);
    assert!(later.contains(s) && !later.iter().any(|s| s.time > t && s.direction == Direction::Down));
}

#[test]
fn delta_from_ticks_and_before_them_from_candles() {
    // Three minutes of candles. The last two are recorded, the second of them wholly.
    let m1: Vec<Candle> = [(1.0, 2.0), (2.0, 1.0), (1.0, 1.0)]
        .iter()
        .enumerate()
        .map(|(i, (o, c))| Candle { tick_volume: 60, ..candle(MONDAY + i as i64 * MINUTE, *o, 3.0, 1.0, *c) })
        .collect();
    let up: Vec<Tick> = ticks(&(0..90).map(f64::from).collect::<Vec<_>>())
        .into_iter()
        .map(|t| Tick { time: t.time + MINUTE + 30_000, ..t })
        .collect();
    let d = cumulative_delta(&up, &m1, Timeframe::M1, 10, 0).unwrap();
    // Half of the range up, half of it down, then 60 ticks that all rise.
    let bars: Vec<_> = d.bars.iter().map(|b| (b.delta, b.cumulative, b.recorded)).collect();
    assert_eq!(bars, [(30.0, 30.0, 0.0), (-30.0, 0.0, 0.0), (60.0, 60.0, 100.0)]);
    assert_eq!((d.recorded_since, d.basis.source), (Some(MONDAY + 2 * MINUTE), Source::Ticks));
    assert!(d.basis.caveats.contains(&Caveat::CandleRule));
    let old = cumulative_delta(&[], &m1, Timeframe::M5, 10, 0).unwrap();
    assert_eq!((old.recorded_since, old.basis.source, old.bars.len()), (None, Source::Candles, 1));
    // Each day begins at 0.
    let two = [m1[0].clone(), Candle { time: MONDAY + DAY, ..m1[0].clone() }];
    assert_eq!(cumulative_delta(&[], &two, Timeframe::M1, 10, 0).unwrap().bars[1].cumulative, 30.0);
}

#[test]
fn pulse_of_the_last_minutes() {
    let p = pulse(&ticks(&(0..=360).map(f64::from).collect::<Vec<_>>()), &[], Units::of("X", 0)).unwrap();
    // Nothing for 15 minutes, as only 6 were recorded.
    assert_eq!(p.windows.iter().map(|w| (w.minutes, w.ticks)).collect::<Vec<_>>(), [(1, 60), (5, 300)]);
    assert_eq!((p.windows[0].deviation, p.windows[0].pressure), (29.5, 100.0));
    assert_eq!(p.windows[0].speed, Some(1.0));
    assert!(pulse(&ticks(&[1.0, 2.0]), &[], Units::of("X", 0)).is_none());
}

/// Answers with a gentle wave, as far back as asked, and counts requests.
struct Fake {
    asked: AtomicU32,
    /// Requests that run at the same time, which a broker cannot answer.
    running: AtomicU32,
    events: broadcast::Sender<Event>,
    /// `None`: there is no archive.
    archive: std::sync::Mutex<Option<Vec<lumenview_api::Tick>>>,
    read: AtomicU32,
}

impl Fake {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            asked: AtomicU32::new(0),
            running: AtomicU32::new(0),
            events: broadcast::channel(64).0,
            archive: std::sync::Mutex::default(),
            read: AtomicU32::new(0),
        })
    }
}

#[async_trait]
impl Core for Fake {
    async fn accounts(&self) -> Result<Vec<AccountInfo>> {
        Ok(vec![AccountInfo {
            account_id: "a".into(),
            server: "s".into(),
            is_demo: Some(true),
            simulation: true,
            margin_mode: None,
            currency: "USD".into(),
            leverage: 30,
            balance: Some(1000.0),
            credit: None,
            equity: None,
            margin: None,
            free_margin: None,
            server_utc_offset_minutes: Some(120),
        }])
    }
    async fn connection(&self, _: &str) -> Result<ConnectionState> {
        Ok(ConnectionState::Connected)
    }
    async fn account(&self, _: &str) -> Result<AccountInfo> {
        unimplemented!()
    }
    async fn symbols(&self, _: &str) -> Result<Vec<SymbolInfo>> {
        let names = ["EURUSD.a", "GBPUSD.a", "USDJPY.a", "EURUSD.long"];
        Ok(names.iter().map(|n| info(n, 5, Some(1.0))).collect())
    }
    async fn quote(&self, _: &str, _: &str) -> Result<Quote> {
        unimplemented!()
    }
    async fn candles(&self, _: &str, s: &str, tf: Timeframe, to: Option<i64>, count: u32) -> Result<Vec<Candle>> {
        assert_eq!(self.running.fetch_add(1, Ordering::SeqCst), 0, "one request at a time");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        self.running.fetch_sub(1, Ordering::SeqCst);
        self.asked.fetch_add(1, Ordering::SeqCst);
        if !s.ends_with(".a") {
            return Err(ApiError::new(ErrorCode::UnknownSymbol, "?"));
        }
        assert!(count <= MAX_CANDLES);
        let long = crate::levels::length(tf);
        let end = to.unwrap_or_else(|| crate::service::utc() + 2 * HOUR).div_euclid(long);
        let at = |i: i64| 1.0 + 0.01 * (i as f64 / 7.0).sin() + 0.004 * (i as f64 / 2.3).cos();
        let one = |i: i64| {
            let (o, c) = (at(i), at(i + 1));
            candle(i * long, o, o.max(c) + 0.001, o.min(c) - 0.001, c)
        };
        Ok((end - i64::from(count)..end).filter(|i| i * long >= MONDAY - 3000 * DAY).map(one).collect())
    }
    async fn ticks(&self, _: &str, _: &str, from: i64, to: i64, most: usize) -> Result<Recording> {
        self.read.fetch_add(1, Ordering::SeqCst);
        let archive = self.archive.lock().unwrap();
        let all = archive.as_ref().ok_or_else(|| ApiError::new(ErrorCode::NotFound, "?"))?;
        let mut ticks: Vec<_> = all.iter().filter(|t| (from..to).contains(&t.time)).copied().collect();
        let more = ticks.len().saturating_sub(most);
        ticks.drain(..more);
        Ok(Recording { ticks, more: more > 0, damaged: false })
    }
    async fn positions(&self, _: &str) -> Result<Vec<Position>> {
        Ok(vec![position("1", "EURUSD.a", Side::Buy, 1.0, 1.0, None)])
    }
    async fn pending_orders(&self, _: &str) -> Result<Vec<PendingOrder>> {
        unimplemented!()
    }
    async fn deals(&self, _: &str, _: i64, _: i64) -> Result<Vec<Deal>> {
        let one = |i: i64| {
            let t = MONDAY + i * DAY;
            let id = i.to_string();
            let mut pair = [
                deal(&id, Side::Buy, DealEntry::In, 1.0, 1.0, 0.0, t),
                deal(&id, Side::Sell, DealEntry::Out, 1.0, 1.001, 10.0, t + HOUR),
            ];
            pair.iter_mut().for_each(|d| d.symbol = "EURUSD.a".into());
            pair
        };
        Ok((0..8).flat_map(one).collect())
    }
    fn events(&self, _: &str) -> Result<broadcast::Receiver<Event>> {
        Ok(self.events.subscribe())
    }
    async fn watch(&self, _: &str, _: &[String]) -> Result<Watch> {
        Ok(Watch::new(()))
    }
    async fn watch_candles(&self, _: &str, _: &str, _: Timeframe) -> Result<Watch> {
        unimplemented!()
    }
    async fn place_order(&self, _: &str, _: &Actor, _: OrderRequest) -> Result<OrderResult> {
        unreachable!("an analysis never trades")
    }
    async fn modify(&self, _: &str, _: &Actor, _: &str, _: Modify) -> Result<OrderResult> {
        unreachable!("an analysis never trades")
    }
    async fn cancel(&self, _: &str, _: &Actor, _: &str) -> Result<OrderResult> {
        unreachable!("an analysis never trades")
    }
    async fn close(&self, _: &str, _: &Actor, _: &str, _: Option<f64>) -> Result<OrderResult> {
        unreachable!("an analysis never trades")
    }
}

fn read(json: serde_json::Value) -> Study {
    serde_json::from_value(json).unwrap()
}

/// How each question looks from outside.
fn every() -> Vec<Study> {
    let s = "EURUSD.a";
    [
        serde_json::json!({ "tool": "realizedVolatility", "symbol": s }),
        serde_json::json!({ "tool": "volatilityCones", "symbol": s }),
        serde_json::json!({ "tool": "expectedMove", "symbol": s }),
        serde_json::json!({ "tool": "sessionStatistics", "symbol": s }),
        serde_json::json!({ "tool": "seasonality", "symbol": s, "season": "hour" }),
        serde_json::json!({ "tool": "regime", "symbol": s }),
        serde_json::json!({ "tool": "correlations", "symbols": [s, "GBPUSD.a", "WRONG"] }),
        serde_json::json!({ "tool": "currencyStrength" }),
        serde_json::json!({ "tool": "leadLag", "a": s, "b": "GBPUSD.a" }),
        serde_json::json!({ "tool": "smtDivergence", "a": s, "b": "GBPUSD.a" }),
        serde_json::json!({ "tool": "exposure" }),
        serde_json::json!({ "tool": "marketProfile", "symbol": s, "session": "london" }),
        serde_json::json!({ "tool": "anchoredVwap", "symbol": s, "anchor": { "at": "swingLow" } }),
        serde_json::json!({ "tool": "excursions" }),
        serde_json::json!({ "tool": "monteCarlo" }),
        serde_json::json!({ "tool": "tickProfile", "symbol": s }),
        serde_json::json!({ "tool": "footprint", "symbol": s }),
        serde_json::json!({ "tool": "flow", "symbol": s }),
        serde_json::json!({ "tool": "tickBars", "symbol": s, "rule": { "by": "ticks", "size": 2 } }),
        serde_json::json!({ "tool": "bubbles", "symbol": s }),
        serde_json::json!({ "tool": "absorption", "symbol": s }),
        serde_json::json!({ "tool": "sweeps", "symbol": s }),
        serde_json::json!({ "tool": "cumulativeDelta", "symbol": s }),
        serde_json::json!({ "tool": "pulse", "symbol": s }),
    ]
    .into_iter()
    .map(read)
    .collect()
}

#[tokio::test(start_paused = true)]
async fn every_tool_answers() {
    let fake = Fake::new();
    let studies = Studies::new(fake.clone());
    studies.record("a");
    // An hour with a tick every second.
    for i in 0..3600 {
        let bid = 1.0 + 0.002 * (i as f64 / 300.0).sin() + 0.0002 * (i as f64 / 3.0).sin();
        fake.events.send(Event::Quote(quote("EURUSD.a", MONDAY + i * 1000, bid, 1e-4))).unwrap();
        if i % 50 == 49 {
            tokio::task::yield_now().await;
        }
    }
    let rules = RiskSettings::default();
    for study in every() {
        let name = serde_json::to_value(&study).unwrap()["tool"].clone();
        let mut got = studies.study("a", study, &rules).await.unwrap();
        let mut short = got.clone();
        short.shorten(50);
        let short = serde_json::to_string(&short).unwrap().len();
        assert!(short < 80_000, "{name} still has {short} bytes");
        got.shorten(usize::MAX);
        let got = serde_json::to_value(got).unwrap();
        assert_eq!(got["tool"], name);
        assert!(got["result"]["basis"]["count"].as_u64() > Some(0), "{name}: {got}");
        let size = got.to_string().len();
        assert!(size < 200_000, "{name} has {size} bytes");
    }
    assert_eq!(every().len(), 24);
}

#[tokio::test(start_paused = true)]
async fn asks_the_broker_as_little_as_possible() {
    let fake = Fake::new();
    let studies = Studies::new(fake.clone());
    let rules = RiskSettings::default();
    let asked = || fake.asked.swap(0, Ordering::SeqCst);
    let cones =
        || studies.study("a", read(serde_json::json!({ "tool": "volatilityCones", "symbol": "EURUSD.a" })), &rules);
    let volatility =
        || studies.study("a", read(serde_json::json!({ "tool": "realizedVolatility", "symbol": "EURUSD.a" })), &rules);
    // At the same time, which the fake would not bear.
    let (a, b) = tokio::join!(cones(), cones());
    assert_eq!((a.unwrap(), asked()), (b.unwrap(), 1));
    let long = volatility().await.unwrap();
    assert_eq!(asked(), 2, "10000 candles in two parts");
    let Studied::RealizedVolatility(Some(v)) = long else { panic!() };
    assert_eq!(v.basis.count, 10_000);
    volatility().await.unwrap();
    assert_eq!(asked(), 0);

    let none = studies.study("a", read(serde_json::json!({ "tool": "regime", "symbol": "NO" })), &rules).await;
    assert_eq!(none.unwrap_err().code, ErrorCode::UnknownSymbol);
    let one =
        studies.study("a", read(serde_json::json!({ "tool": "correlations", "symbols": ["X", "X"] })), &rules).await;
    assert_eq!(one.unwrap_err().code, ErrorCode::InvalidArgument);
    // Trades of others, such as those of a replay, but not nonsense.
    let bad = trade(Side::Buy, 5, 4, 1.0, 1.0, 0.0);
    let bad = Study::Excursions { days: 1, trades: Some(vec![bad]) };
    assert_eq!(studies.study("a", bad, &rules).await.unwrap_err().code, ErrorCode::InvalidArgument);
    let unknown = serde_json::json!({ "tool": "regime", "symbol": "X", "days": 3 });
    assert!(serde_json::from_value::<Study>(unknown).is_err());
}

#[tokio::test(start_paused = true)]
async fn records_until_the_account_changes() {
    let fake = Fake::new();
    let studies = Studies::new(fake.clone());
    let rules = RiskSettings::default();
    let bars = |a: &'static str| {
        let q =
            read(serde_json::json!({ "tool": "tickBars", "symbol": "EURUSD.a", "rule": { "by": "ticks", "size": 1 } }));
        studies.study(a, q, &rules)
    };
    assert_eq!(bars("a").await.unwrap(), Studied::TickBars(None), "nothing yet, which is no error");
    fake.events.send(Event::Quote(quote("EURUSD.a", MONDAY, 1.0, 0.1))).unwrap();
    tokio::task::yield_now().await;
    let Studied::TickBars(Some(one)) = bars("a").await.unwrap() else { panic!() };
    assert_eq!(one.bars.len(), 1);
    assert_eq!(bars("b").await.unwrap(), Studied::TickBars(None));
    tokio::task::yield_now().await;
    assert_eq!(fake.events.receiver_count(), 1, "the old recording has ended");
}

#[tokio::test(start_paused = true)]
async fn earlier_runs_come_from_the_archive() {
    let fake = Fake::new();
    let studies = Studies::new(fake.clone());
    let old = |second: i64, gap: Option<Missed>| {
        let time = MONDAY + second * 1000;
        lumenview_api::Tick { time, at: time, bid: 1.0 + second as f64, ask: 2.0, last: None, volume: None, gap }
    };
    let seen = async |from: i64, span: Option<i64>| {
        let t = studies.ticks("a", "EURUSD.a", from, span).await.unwrap();
        t.iter().map(|t| ((t.time - MONDAY) / 1000, t.gap)).collect::<Vec<_>>()
    };
    assert_eq!(seen(0, None).await, [], "no archive is no error");
    *fake.archive.lock().unwrap() = Some(vec![old(1, None), old(2, None), old(5, Some(Missed::Connection))]);
    assert_eq!(seen(0, None).await, [(1, false), (2, false), (5, true)]);
    assert_eq!(seen(0, Some(3000)).await, [(2, false), (5, true)], "counted from the newest one");

    // A new run. Its first tick is in both, and the archive knows what is missing before it.
    let tell = |second: i64| {
        let q = Quote { ask: 2.0, ..quote("EURUSD.a", MONDAY + second * 1000, 1.0 + second as f64, 0.1) };
        fake.events.send(Event::Quote(Quote { received_at: q.time, ..q })).unwrap();
    };
    fake.archive.lock().unwrap().as_mut().unwrap().push(old(60, Some(Missed::Closed)));
    tell(60);
    tell(61);
    tokio::task::yield_now().await;
    let all = vec![(1, false), (2, false), (5, true), (60, true), (61, false)];
    assert_eq!(seen(0, None).await, all, "each only once");
    assert_eq!(seen(MONDAY + 5000, None).await, all[2..]);
    fake.read.store(0, Ordering::SeqCst);
    assert_eq!((seen(0, None).await, fake.read.load(Ordering::SeqCst)), (all.clone(), 0), "read only once");
    assert_eq!(seen(0, Some(1000)).await, [(60, false), (61, false)], "nothing is missing where the answer begins");
}

/// Orders and heartbeats have to go on while something is worked out.
#[tokio::test]
async fn calculations_leave_the_threads_of_the_program_alone() {
    use std::sync::mpsc;
    let studies = Studies::new(Fake::new());
    let patience = std::time::Duration::from_secs(20);
    let (go, wait) = mpsc::channel();
    let (began, begun) = tokio::sync::oneshot::channel();
    let ended = AtomicUsize::new(0);
    // Only the task beside it lets the first one end, on the only thread there is.
    let first = async {
        let work = move || {
            began.send(()).unwrap();
            wait.recv_timeout(patience).is_ok()
        };
        assert!(studies.compute(work).await.unwrap(), "nothing else ran meanwhile");
        ended.fetch_add(1, Ordering::SeqCst);
    };
    let beside = async {
        begun.await.unwrap();
        let mut second = std::pin::pin!(studies.compute(|| ()));
        let early = tokio::time::timeout(std::time::Duration::from_millis(50), &mut second).await;
        assert!(early.is_err(), "one at a time");
        assert_eq!(ended.load(Ordering::SeqCst), 0);
        go.send(()).unwrap();
        second.await.unwrap();
    };
    tokio::join!(first, beside);

    // A calculation that nobody waits for any more still counts.
    let (go, wait) = mpsc::channel();
    let given_up = studies.compute(move || wait.recv_timeout(patience).is_ok());
    assert!(tokio::time::timeout(std::time::Duration::from_millis(50), given_up).await.is_err());
    assert!(tokio::time::timeout(std::time::Duration::from_millis(50), studies.compute(|| ())).await.is_err());
    go.send(()).unwrap();
    studies.compute(|| ()).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn every_tool_waits_for_its_turn() {
    let studies = Studies::new(Fake::new());
    let one = studies.busy.clone().lock_owned().await;
    let rules = RiskSettings::default();
    for study in every() {
        let name = format!("{study:?}");
        let answer = tokio::time::timeout(std::time::Duration::from_secs(600), studies.study("a", study, &rules)).await;
        assert!(answer.is_err(), "{name} computes on a thread of the program");
    }
    drop(one);
    studies.study("a", Study::Exposure {}, &rules).await.unwrap();
}

#[test]
fn a_long_simulation_makes_fewer_runs() {
    let day = |i: i64| trade(Side::Buy, MONDAY + i % 5 * DAY, MONDAY + i % 5 * DAY + HOUR, 1.0, 1.0, 1.0);
    let runs = |trades: i64, horizon: usize| {
        let all: Vec<Trade> = (0..trades).map(day).collect();
        // Breaks on the first trade, so the test itself is short.
        let rules = RiskSettings { daily: Some(Limit { value: -1e9, percent: false }), ..Default::default() };
        monte_carlo(&all, &rules, 1000.0, horizon, 20_000, None).unwrap().runs
    };
    assert_eq!((runs(2000, 250), runs(2000, 20), runs(50, 250)), (2000, 20_000, 20_000));
}

#[test]
fn phases_of_the_market() {
    // 100 candles that go nowhere, 80 that rise, and so on.
    let series = |drift: f64, wild_end: usize, seed: u64| {
        let mut d = Dice(seed);
        let r = (0..980).map(move |i| {
            let up = if i % 180 >= 100 { drift } else { 0.0 };
            let size = if i >= 980 - wild_end { 0.005 } else { 0.001 };
            up + size * noise(&mut d)
        });
        regime(&walk(HOUR, r), Timeframe::H1).unwrap().phases.unwrap()
    };
    let sum = |p: &Phases| p.trend + p.range + p.high_volatility;
    // It rose from 820 to 899 and rests since then.
    let up = series(0.0008, 0, 1);
    assert_eq!(
        (up.now, up.before, up.distinct, sum(&up)),
        (MarketRegime::Range, Some(MarketRegime::Trend), true, 100.0)
    );
    let wild = series(0.0, 40, 2);
    assert_eq!((wild.now, wild.distinct, sum(&wild)), (MarketRegime::HighVolatility, true, 100.0), "{wild:?}");
    close_to(((wild.since - MONDAY) / HOUR) as f64, 940.0, 6.0);

    let mut d = Dice(3);
    let r = (0..980).map(|i| if i >= 920 { -0.0008 } else { 0.0 } + 0.001 * noise(&mut d));
    let down = regime(&walk(HOUR, r), Timeframe::H1).unwrap().phases.unwrap();
    assert_eq!(
        (down.now, down.before, down.distinct),
        (MarketRegime::Trend, Some(MarketRegime::Range), true),
        "{down:?}"
    );
    assert!(down.trend > 80.0, "{down:?}");
    close_to(((down.since - MONDAY) / HOUR) as f64, 920.0, 8.0);

    // Chance is told apart nearly always.
    let fooled = (0..40).filter(|seed| {
        let p = series(0.0, 0, 100 + seed);
        p.distinct
    });
    assert!(fooled.count() <= 2);
}

#[test]
fn sweeps_of_the_asian_range() {
    // Four weeks of M15 candles without a move, but on Tuesdays at 10:00 one goes above and comes back.
    let quiet = |i: i64| candle(MONDAY + i * 15 * MINUTE, 1.0, 1.001, 0.999, 1.0);
    let c: Vec<Candle> = (0..28 * 96)
        .filter(|i| i / 96 % 7 < 5)
        .map(|i| match (i / 96 % 7, i % 96) {
            (1, 40) => Candle { high: 1.01, ..quiet(i) },
            // Both sides within an hour are one day.
            (2, 44) => Candle { high: 1.01, low: 0.99, ..quiet(i) },
            _ => quiet(i),
        })
        .collect();
    let (_, _, asia) = sweeps(&c, Some(0), 3, &Hours::USUAL);
    assert_eq!(asia.iter().map(|d| d.weekday).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
    for d in &asia {
        let want = |h: usize| if (d.weekday, h) == (2, 10) || (d.weekday, h) == (3, 11) { 100.0 } else { 0.0 };
        assert!(d.days >= 3 && d.hours.len() == 24, "{d:?}");
        assert!(d.hours.iter().enumerate().all(|(h, v)| *v == want(h)), "{d:?}");
    }
}

#[test]
fn volatility_from_whole_days() {
    // Every day from 1 to e^0.01 and back.
    let c: Vec<Candle> = (0..60).map(|i| candle(MONDAY + i * DAY, 1.0, 0.01f64.exp(), 1.0, 1.0)).collect();
    let r = cones(&c).unwrap().ranges.unwrap();
    let year = 252f64.sqrt() * 100.0;
    close_to(r.parkinson, 0.01 / (4.0 * 2f64.ln()).sqrt() * year, 0.01);
    close_to(r.garman_klass, 0.01 * 0.5f64.sqrt() * year, 0.01);
}

#[test]
fn trades_in_terms_of_their_risk() {
    let c: Vec<Candle> = (0..5).map(|i| candle(MONDAY + i * MINUTE, 1.0, 1.004, 0.999, 1.002)).collect();
    let one = |side, stop_loss| {
        let t = Trade { stop_loss, ..trade(side, MONDAY, MONDAY + 4 * MINUTE, 1.0, 1.002, 1.0) };
        excursion(&t, &c, Timeframe::M1, eurusd()).unwrap()
    };
    let risk = |side, sl| one(side, Some(sl)).risk;
    assert_eq!((risk(Side::Buy, 0.998), risk(Side::Sell, 1.005)), (Some(20.0), Some(50.0)));
    assert_eq!((risk(Side::Buy, 1.001), one(Side::Buy, None).risk), (None, None), "moved into profit, not known");
    let all = excursions(vec![one(Side::Buy, Some(0.998)), one(Side::Buy, None)], 0).unwrap();
    let s = &all.symbols[0];
    assert_eq!((s.winners_mae, s.winners_mae_r, s.with_risk), (Some([10.0; 3]), Some([0.5; 3]), 1));
}

#[test]
fn a_simulation_tells_its_path() {
    let day = |i: i64, profit: f64| trade(Side::Buy, MONDAY + i * DAY, MONDAY + i * DAY + HOUR, 1.0, 1.0, profit);
    let wins: Vec<Trade> = (0..10).map(|i| day(i, 10.0)).collect();
    let m = monte_carlo(&wins, &RiskSettings::default(), 1000.0, 20, 100, None).unwrap();
    assert_eq!((m.path.len(), m.path[0].balance, m.path[7].balance), (21, [1000.0; 5], [1070.0; 5]));
    // Broken on the first day, and flat from then on.
    let rules = RiskSettings { daily: Some(Limit { value: 50.0, percent: false }), ..Default::default() };
    let losses: Vec<Trade> = (0..10).map(|i| day(i, -60.0)).collect();
    let m = monte_carlo(&losses, &rules, 1000.0, 250, 100, None).unwrap();
    assert!(m.path.len() <= 51 && m.path[1..].iter().all(|p| p.balance == [940.0; 5]));
    assert_eq!((m.path[m.path.len() - 1].day, m.path[m.path.len() - 1].balance), (250, m.balance));
}
