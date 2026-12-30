//! Hand-made candles with a known meaning.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use async_trait::async_trait;
use lumenview_api::*;
use tokio::sync::broadcast;

use crate::clock::{DAY, HOUR, MINUTE};
use crate::levels::{of_swings, previous, sessions};
use crate::series::atr;
use crate::structure::find;
use crate::types::*;
use crate::volume::{profile, ratios, spike, vwap};
use crate::zones::{fair_value_gaps, order_blocks};
use crate::*;

/// Monday, 12 January 2026.
const MONDAY: i64 = 1_768_176_000_000;
const M15: i64 = 15 * MINUTE;
const USUAL: Reading = Reading::USUAL;

fn candle(time: i64, open: f64, high: f64, low: f64, close: f64) -> Candle {
    Candle { time, open, high, low, close, tick_volume: 100, closed: true }
}

/// Straight moves from point to point, five candles each, wicks of 0.2.
fn path(points: &[f64]) -> Vec<Candle> {
    let mut out = Vec::new();
    for (n, w) in points.windows(2).enumerate() {
        for k in 0..5 {
            let at = |k: usize| w[0] + (w[1] - w[0]) * k as f64 / 5.0;
            let (o, c) = (at(k), at(k + 1));
            out.push(candle(MONDAY + (n * 5 + k) as i64 * M15, o, o.max(c) + 0.2, o.min(c) - 0.2, c));
        }
    }
    out
}

fn kinds(c: &[Candle]) -> Vec<(BreakKind, Direction)> {
    find(c, &USUAL).breaks.iter().map(|b| (b.info.kind, b.info.direction)).collect()
}

#[test]
fn structure_breaks() {
    use BreakKind::*;
    use Direction::*;
    let rising = [100.0, 105.0, 102.0, 109.0, 106.0, 113.0, 110.0];
    let c = path(&rising);
    let found = find(&c, &USUAL);
    assert_eq!(kinds(&c), [(Bos, Up), (Bos, Up)]);
    assert_eq!(found.state, Some(StructureState::Bullish));
    assert_eq!(found.breaks[0].info.price, 105.2);
    let (low, high) = found.range.unwrap();
    assert_eq!((c[low].low, c[high].high), (105.8, 113.2), "from the last higher low to the high");

    // Below the low the last move began at.
    let turned = [&rising[..], &[103.0, 107.0, 99.0]].concat();
    assert_eq!(kinds(&path(&turned)), [(Bos, Up), (Bos, Up), (Choch, Down), (Bos, Down)]);
    assert_eq!(find(&path(&turned), &USUAL).state, Some(StructureState::Bearish));

    let sideways = [&rising[..], &[112.0, 109.0, 112.5, 109.5, 112.0, 109.2, 112.0, 109.4, 111.0]].concat();
    assert_eq!(find(&path(&sideways), &USUAL).state, Some(StructureState::Ranging));
    assert!(find(&[], &USUAL).breaks.is_empty());
}

#[test]
fn what_was_found_stays() {
    let c = path(&[100.0, 105.0, 102.0, 109.0, 106.0, 113.0, 103.0, 107.0, 99.0, 104.0, 96.0]);
    let all = kinds(&c);
    for n in 0..c.len() {
        assert!(all.starts_with(&kinds(&c[..n])), "at {n}");
    }
}

fn entry(c: &[Candle]) -> Option<Ote> {
    let mut input = Input { symbol: "X", digits: 2, chart: c, m15: c, ..Input::default() };
    assert_eq!(overlays(&input).killzones, None, "without a clock");
    input.offset = Some(0);
    input.now = MONDAY + DAY;
    let out = overlays(&input);
    let kinds: Vec<_> = out.killzones.unwrap().ranges.iter().map(|k| k.kind).collect();
    // The one of Sunday evening in New York begins on Monday at 1:00 UTC.
    assert_eq!(kinds.first(), c.first().map(|_| &Killzone::Asia));
    out.ote
}

#[test]
fn optimal_entry() {
    let rising = [100.0, 105.0, 102.0, 109.0, 106.0, 113.0];
    // From 105.8 to 113.2: the zone lies between 108.612 and 107.354.
    let near = path(&[&rising[..], &[110.0]].concat());
    let o = entry(&near).unwrap();
    assert_eq!((o.direction, o.top, o.bottom, o.middle), (Direction::Up, 108.61, 107.35, 107.98));
    assert_eq!((o.low, o.high, o.reached, o.inside, o.deepest), (105.8, 113.2, None, false, 46.0));
    let own = Reading { ote_from: 25.0, ote_middle: 50.0, ote_to: 75.0, ..USUAL };
    let risk = RiskSettings { reading: own, ..Default::default() };
    let o = overlays(&Input { digits: 2, chart: &near, m15: &near, risk, ..Input::default() }).ote.unwrap();
    assert_eq!((o.top, o.middle, o.bottom, o.inside), (111.35, 109.5, 107.65, true));
    let deep = path(&[&rising[..], &[108.0]].concat());
    let o = entry(&deep).unwrap();
    assert!(o.inside && o.reached == Some(deep.last().unwrap().time), "{o:?}");
    // The same upside down.
    let falling: Vec<f64> = rising.iter().chain(&[108.0]).map(|v| 200.0 - v).collect();
    let o = entry(&path(&falling)).unwrap();
    assert_eq!((o.direction, o.top, o.bottom, o.inside), (Direction::Down, 92.65, 91.39, true));
    assert!(entry(&[]).is_none());
    // A running candle does not count.
    let mut open = deep.clone();
    open.last_mut().unwrap().closed = false;
    assert_eq!(entry(&open), entry(&deep[..deep.len() - 1]));
}

#[test]
fn gaps_fill() {
    let mut c: Vec<Candle> = (0..20).map(|i| candle(i * M15, 100.0, 100.5, 99.5, 100.0)).collect();
    c.push(candle(20 * M15, 100.0, 103.0, 99.9, 102.9));
    c.push(candle(21 * M15, 102.9, 104.0, 102.5, 103.5));
    let open = |c: &[Candle]| fair_value_gaps(c, &atr(c, 14), &find(c, &USUAL));
    let z = &open(&c)[0];
    assert_eq!((z.direction, z.bottom, z.top, z.time), (Direction::Up, 100.5, 102.5, 20 * M15));
    let fresh = z.strength;
    // Half of it remains.
    c.push(candle(22 * M15, 103.5, 103.6, 101.5, 103.0));
    let z = &open(&c)[0];
    assert_eq!((z.bottom, z.top), (100.5, 101.5));
    assert!(z.strength < fresh);
    c.push(candle(23 * M15, 103.0, 103.1, 100.4, 103.0));
    assert!(open(&c).is_empty());
}

#[test]
fn order_block_until_a_close_beyond() {
    let mut c = path(&[100.0, 105.0, 102.0, 109.0]);
    let blocks = |c: &[Candle]| order_blocks(c, &atr(c, 14), &find(c, &USUAL));
    // The last falling candle before the move: from 102.6 to 102.0.
    let z = &blocks(&c)[0];
    assert_eq!((z.kind, z.direction, z.touches), (ZoneKind::OrderBlock, Direction::Up, 0));
    assert!((z.top - 102.8).abs() < 1e-9 && (z.bottom - 101.8).abs() < 1e-9, "{z:?}");
    let t = c.last().unwrap().time;
    c.push(candle(t + M15, 109.0, 109.0, 102.5, 104.0));
    assert_eq!(blocks(&c)[0].touches, 1);
    c.push(candle(t + 2 * M15, 104.0, 104.0, 101.0, 101.5));
    assert!(blocks(&c).iter().all(|z| z.direction == Direction::Down));
}

#[test]
fn swept_or_broken() {
    let days = [
        candle(MONDAY - 3 * DAY, 100.0, 110.0, 90.0, 100.0),
        candle(MONDAY, 100.0, 105.0, 95.0, 100.0),
        candle(MONDAY + DAY, 100.0, 107.0, 94.0, 100.0),
    ];
    let t = MONDAY + DAY;
    let bars = |closes: [f64; 3]| {
        let [a, b, c] = closes;
        [
            candle(t, 100.0, 104.0, 99.0, 104.0),
            candle(t + M15, 104.0, 106.0, 103.0, a),
            candle(t + 2 * M15, a, 106.5, 104.0, b),
            candle(t + 3 * M15, b, 107.0, 104.0, c),
        ]
    };
    let state = |m15: &[Candle]| {
        let l = previous(&days, m15, 3);
        assert_eq!((l.len(), l[0].kind, l[0].price, l[1].state), (2, LevelKind::PreviousDay, 105.0, LevelState::Open));
        (l[0].state, l[0].reached)
    };
    let at = Some(t + M15);
    assert_eq!(state(&bars([104.5, 106.0, 106.0])), (LevelState::Swept, at));
    assert_eq!(state(&bars([105.5, 104.5, 106.0])), (LevelState::Swept, at));
    assert_eq!(state(&bars([105.5, 106.0, 106.2])), (LevelState::Broken, at));
    assert_eq!(state(&bars([105.5, 106.0, 106.2])[..3]), (LevelState::Testing, at));
    // Swept first, and lost later.
    let mut later = bars([104.5, 106.0, 106.0]).to_vec();
    later.push(candle(t + 4 * M15, 106.0, 107.0, 105.5, 106.0));
    assert_eq!(state(&later), (LevelState::Broken, at));
    assert_eq!(previous(&days, &later, 3)[0].broken, Some(t + 2 * M15));
    // A running candle below the level decides nothing.
    let mut running = bars([104.5, 106.0, 106.0]);
    running[1].closed = false;
    assert_eq!(state(&running[..2]).0, LevelState::Testing);
}

#[test]
fn equal_highs() {
    let c = path(&[100.0, 110.0, 105.0, 110.05, 104.0, 107.0, 103.0, 106.0]);
    let find_levels = |c: &[Candle]| of_swings(c, &find(c, &USUAL).pivots, 1.5, &USUAL);
    let equal: Vec<Level> = find_levels(&c).into_iter().filter(|l| l.kind == LevelKind::Equal).collect();
    assert_eq!(equal.len(), 1);
    assert_eq!((equal[0].high, equal[0].price, equal[0].state), (true, 110.25, LevelState::Open));
    // Too far apart.
    let c = path(&[100.0, 110.0, 105.0, 111.0, 104.0, 107.0]);
    assert!(find_levels(&c).iter().all(|l| l.kind == LevelKind::Swing));
}

#[test]
fn everything_follows_the_reading() {
    let c = path(&[100.0, 110.0, 105.0, 111.0, 104.0, 107.0, 103.0, 106.0, 98.0, 103.0]);
    let i = |reading: Reading| Input {
        chart: &c,
        m15: &c,
        digits: 2,
        risk: RiskSettings { reading, ..Default::default() },
        ..Input::default()
    };
    let drawn = |reading: Reading| overlays(&i(reading));
    let read = |reading: Reading| analyze(&i(reading));
    let usual = drawn(USUAL);
    assert!(drawn(Reading { wing: 5, ..USUAL }).swings.len() < usual.swings.len());
    let of = |o: &Overlays, kind: ZoneKind| o.zones.iter().filter(|z| z.kind == kind).count();
    assert!(of(&usual, ZoneKind::OrderBlock) > 1);
    assert_eq!(of(&drawn(Reading { zones: 1, ..USUAL }), ZoneKind::OrderBlock), 1);
    let levels = |o: &Overlays, kind: LevelKind| o.levels.iter().filter(|l| l.kind == kind).count();
    assert!(levels(&usual, LevelKind::Swing) > 0);
    assert_eq!(levels(&drawn(Reading { swings: 0, ..USUAL }), LevelKind::Swing), 0);
    // The two highs lie 1.0 apart, which is less than one average range.
    let near = Reading { equal: 1.0, ..USUAL };
    assert!(levels(&drawn(near), LevelKind::Equal) > levels(&usual, LevelKind::Equal));
    let profile = |r: Reading| drawn(r).profile.unwrap();
    assert_eq!(profile(Reading { rows: 20, ..USUAL }).rows.len(), 20);
    let wide = |r: Reading| profile(r).vah - profile(r).val;
    assert!(wide(Reading { area: 95.0, ..USUAL }) > wide(Reading { area: 30.0, ..USUAL }));
    // With all of the range in the middle there is neither premium nor discount.
    let place = |r: Reading| read(r).structure.range.unwrap().location;
    assert_ne!(place(USUAL), Some(Location::Equilibrium));
    assert_eq!(place(Reading { middle: 90.0, ..USUAL }), Some(Location::Equilibrium));
}

#[test]
fn sizes_of_gaps_and_spikes() {
    let mut c: Vec<Candle> = (0..20).map(|i| candle(i * M15, 100.0, 100.5, 99.5, 100.0)).collect();
    c.push(candle(20 * M15, 100.0, 103.0, 99.9, 102.9));
    c.push(candle(21 * M15, 102.9, 104.0, 102.5, 103.5));
    let gaps = |r: Reading| fair_value_gaps(&c, &atr(&c, 14), &find(&c, &r)).len();
    assert_eq!((gaps(USUAL), gaps(Reading { gap: 5.0, ..USUAL })), (1, 0));

    // One close beyond breaks a level, if only one candle may close back.
    let days = [
        candle(MONDAY - 3 * DAY, 100.0, 110.0, 90.0, 100.0),
        candle(MONDAY, 100.0, 105.0, 95.0, 100.0),
        candle(MONDAY + DAY, 100.0, 107.0, 94.0, 100.0),
    ];
    let m15 =
        [candle(MONDAY + DAY, 104.0, 106.0, 103.0, 105.5), candle(MONDAY + DAY + M15, 105.5, 106.0, 104.0, 104.5)];
    let state = |back: usize| previous(&days, &m15, back)[0].state;
    assert_eq!((state(3), state(1)), (LevelState::Swept, LevelState::Broken));
}

#[test]
fn a_reading_is_taken_whole_or_not_at_all() {
    let read = |v: serde_json::Value| RiskSettings::from_saved(Some(&v)).reading;
    let own = Reading { wing: 5, area: 80.0, ..USUAL };
    assert_eq!(read(serde_json::json!({"reading": {"wing": 5, "area": 80}})), own);
    for bad in [
        serde_json::json!({"wing": 0, "area": 80}),
        serde_json::json!({"wing": 5.5}),
        serde_json::json!({"wing": 5, "rows": 1}),
        serde_json::json!({"wing": 5, "spike": "x"}),
        serde_json::json!("x"),
    ] {
        assert_eq!(read(serde_json::json!({"reading": bad})), USUAL);
    }
    assert_eq!(RiskSettings::from_saved(None).reading, USUAL);
}

#[test]
fn sessions_on_the_servers_clock() {
    // Two days of M15 candles that count upwards, the server is 2 hours ahead.
    let c: Vec<Candle> =
        (0..192).map(|i| candle(MONDAY + i * M15, i as f64, i as f64 + 1.0, i as f64, i as f64 + 0.5)).collect();
    let s = sessions(&c, 2 * HOUR, 2, &Hours::USUAL);
    let asia = &s[0];
    assert_eq!((asia.kind, asia.from, asia.to), (SessionKind::Asia, MONDAY + 2 * HOUR, MONDAY + 10 * HOUR));
    assert_eq!((asia.low, asia.high, asia.complete), (8.0, 40.0, true));
    // New York ends at midnight here, London at 19 o'clock.
    assert_eq!(s.last().map(|s| (s.kind, s.to, s.complete)), Some((SessionKind::NewYork, MONDAY + 2 * DAY, true)));
    assert_eq!(s.len(), 6);
    // London from 23 to 2 o'clock: the one of the evening before the first candle is cut, the last one still runs.
    let own = Hours { london: Span { from: 23 * 60, to: 2 * 60 }, ..Hours::USUAL };
    let s = sessions(&c, 2 * HOUR, 2, &own);
    let london: Vec<_> = s.iter().filter(|s| s.kind == SessionKind::London).map(|s| (s.from, s.to)).collect();
    assert_eq!(london, [(MONDAY + 25 * HOUR, MONDAY + 28 * HOUR)]);
    assert!(s.is_sorted_by_key(|s| s.from));
}

#[test]
fn the_edge_of_a_range_is_up_to_the_user() {
    let read = |edge: f64| SetupRules::from_saved(Some(&serde_json::json!({"setup": {"edge": edge}})));
    assert_eq!((read(10.0).edge, read(50.0).edge, read(51.0).edge), (10.0, 50.0, 25.0));
}

#[test]
fn averages_and_leading_timeframes_follow_the_user() {
    // Up for long, then down for the last 40 candles, each up to two days long.
    let c = |step: i64| -> Vec<Candle> {
        let price = |i: i64| if i < 260 { 100.0 + i as f64 } else { 620.0 - i as f64 };
        (0..300).map(|i| candle(i * step, price(i), price(i) + 1.0, price(i) - 1.0, price(i))).collect()
    };
    let (up, down) = (c(HOUR), c(4 * HOUR));
    let up = &up[..250];
    let read = |v: serde_json::Value| {
        let risk = RiskSettings::from_saved(Some(&v));
        let i = Input { m15: up, h1: up, h4: &down, d1: up, chart: up, digits: 2, risk, ..Input::default() };
        (analyze(&i), overlays(&i))
    };
    let (usual, drawn) = read(serde_json::json!({}));
    assert_eq!(usual.matrix.iter().map(|r| r.trend).collect::<Vec<_>>()[2], Some(Direction::Down));
    assert_eq!(drawn.averages, [50, 200]);
    let own = serde_json::json!({"reading": {"average": 20, "slow": 100, "steep": 4}});
    let (steep, short) = read(own);
    assert_eq!(short.averages, [20, 100]);
    assert_eq!(short.ema50[19..21], [Some(109.5), Some(110.5)], "the first ones begin as the average of 20");
    assert!(short.ema200[98].is_none() && short.ema200[99].is_some());
    assert_eq!(steep.matrix[0].trend, Some(Direction::Up), "ten candles go further than 4 ranges");
    let flat = read(serde_json::json!({"reading": {"steep": 5, "average": 200}})).0;
    assert_eq!(flat.matrix[2].trend, Some(Direction::Flat));

    let c = path(&[100.0, 104.0, 102.0, 108.0, 105.0, 112.0, 108.0, 116.0, 112.0, 120.0, 116.0, 124.0]);
    let d: Vec<Candle> =
        c.iter().map(|k| candle(k.time, 224.0 - k.open, 224.0 - k.low, 224.0 - k.high, 224.0 - k.close)).collect();
    let led = |lead: Lead| {
        let risk = RiskSettings { reading: Reading { average: 10, lead, ..USUAL }, ..Default::default() };
        analyze(&Input { m15: &c, h1: &c, h4: &d, d1: &d, chart: &c, digits: 2, risk, ..Input::default() }).bias.bias
    };
    assert_eq!(led(Lead::USUAL), Bias::Bearish);
    assert_eq!(led(Lead { m15: true, h1: true, h4: false, d1: false }), Bias::Bullish);
    assert_eq!(led(Lead { h1: true, ..Lead::USUAL }), Bias::Neutral);
    // The momentum is that of the shortest one that leads.
    let momentum = |lead: Lead, h4: &[Candle]| {
        let risk = RiskSettings { reading: Reading { lead, ..USUAL }, ..Default::default() };
        analyze(&Input { m15: &c, h1: &c, h4, d1: &c, chart: &c, digits: 2, risk, ..Input::default() }).bias.momentum
    };
    let of_c = momentum(Lead { h1: true, ..Lead::USUAL }, &[]);
    assert!(of_c.is_some());
    assert_eq!(momentum(Lead::USUAL, &c), of_c);
    assert_eq!(momentum(Lead::USUAL, &[]), None);
}

#[test]
fn leading_timeframes() {
    use Bias::*;
    let cases = [
        (&[][..], Neutral),
        (&[Bullish], Bullish),
        (&[Bullish, Neutral], Bullish),
        (&[Neutral, Bearish, Bearish], Bearish),
        (&[Bullish, Neutral, Bearish], Neutral),
    ];
    for (leading, bias) in cases {
        assert_eq!(crate::lead::together(leading), bias);
    }
    let read = |v: serde_json::Value| RiskSettings::from_saved(Some(&serde_json::json!({"lead": v}))).reading.lead;
    let own = Lead { m15: true, h1: true, h4: false, d1: false };
    assert_eq!(read(serde_json::json!({"m15": true, "h1": true, "h4": false, "d1": false})), own);
    // One has to lead.
    assert_eq!(read(serde_json::json!({"h4": false, "d1": false})), Lead::USUAL);
    assert_eq!(read(serde_json::json!({"h4": 1})), Lead::USUAL);
}

#[test]
fn hours_are_taken_whole_and_beside_the_reading() {
    let read = |v: serde_json::Value| RiskSettings::from_saved(Some(&v)).reading;
    let new_york = Span { from: 1200, to: 120 };
    let own = serde_json::json!({"newYork": {"from": 1200, "to": 120}});
    assert_eq!(read(serde_json::json!({"hours": own})).hours, Hours { new_york, ..Hours::USUAL });
    // One that is wrong does not take the other with it.
    let both = read(serde_json::json!({"hours": own, "reading": {"wing": 0}}));
    assert_eq!(both, Reading { hours: Hours { new_york, ..Hours::USUAL }, ..USUAL });
    for bad in [
        serde_json::json!({"london": {"from": 60, "to": 60}}),
        serde_json::json!({"london": {"from": 60, "to": 1440}}),
        serde_json::json!({"asia": {"from": -1, "to": null}}),
        serde_json::json!({"london": {"from": 60, "to": 90}, "asia": {"from": 5, "to": 5}}),
        serde_json::json!("x"),
    ] {
        assert_eq!(read(serde_json::json!({"hours": bad, "reading": {"wing": 5}})), Reading { wing: 5, ..USUAL });
    }
}

#[test]
fn volume() {
    let mut c: Vec<Candle> = (0..10 * 96).map(|i| candle(i * M15, 10.0, 11.0, 9.0, 10.0)).collect();
    // Always busy at the first candle of a day.
    c.iter_mut().step_by(96).for_each(|k| k.tick_volume = 1000);
    c[9 * 96 + 5].tick_volume = 300;
    let r = ratios(&c);
    assert_eq!((r[0], r[9 * 96], r[9 * 96 + 5]), (None, Some(1.0), Some(3.0)));
    assert_eq!(spike(&c, &r, 2.5).unwrap().time, c[9 * 96 + 5].time);

    let day = [
        Candle { tick_volume: 1, ..candle(0, 9.0, 10.0, 8.0, 9.0) },
        Candle { tick_volume: 3, ..candle(M15, 9.0, 14.0, 12.0, 13.0) },
        Candle { tick_volume: 5, ..candle(DAY, 9.0, 2.0, 2.0, 2.0) },
    ];
    assert_eq!(vwap(&day), [9.0, 12.0, 2.0]);
    assert!(vwap(&day[1..])[0].is_nan(), "the begin of that day is missing");

    let p = profile(&day[..2], 0.01, &USUAL).unwrap();
    assert!((12.0..14.0).contains(&p.poc) && p.val >= 11.9 && p.vah <= 14.0, "{p:?}");
    assert_eq!((p.rows.len(), p.bottom), (60, 8.0));
    // Nothing between the two candles, and the edges are no valley.
    let [low] = p.low[..] else { panic!("{p:?}") };
    assert!((9.8..10.2).contains(&low.bottom) && (11.8..12.2).contains(&low.top), "{p:?}");
    assert!(profile(&[candle(0, 1.0, 1.0, 1.0, 1.0)], 0.01, &USUAL).is_none());
}

fn quote(time: i64, bid: f64, ask: f64) -> Quote {
    Quote { symbol: "X".into(), bid, ask, time, received_at: 0, stale: false }
}

/// Sweeps the low of a swing, turns with a break, and comes back to the zone.
fn reversal() -> Vec<Candle> {
    let mut c = path(&[120.0, 112.0, 116.0, 108.0, 112.0, 104.0, 108.0, 105.0, 107.0]);
    let mut t = c.last().unwrap().time;
    let mut add = |o: f64, h: f64, l: f64, cl: f64| {
        t += M15;
        c.push(candle(t, o, h, l, cl));
    };
    add(107.0, 107.2, 104.0, 104.2);
    add(104.2, 104.4, 103.0, 104.0); // below the low of 103.8 and back
    add(104.0, 107.0, 103.9, 106.8);
    add(106.8, 110.0, 106.7, 109.8);
    add(109.8, 113.0, 109.6, 112.8);
    add(112.8, 113.2, 110.0, 110.2);
    add(110.2, 110.4, 107.0, 107.2);
    add(107.2, 107.4, 104.6, 104.8);
    c
}

fn input<'a>(c: &'a [Candle], q: &'a Quote) -> Input<'a> {
    Input {
        symbol: "X",
        digits: 1,
        timeframe: Some(Timeframe::M15),
        chart: c,
        m15: c,
        quote: Some(q),
        connected: true,
        offset: Some(0),
        now: MONDAY + 13 * HOUR,
        ..Input::default()
    }
}

#[test]
fn setup_after_a_sweep() {
    let c = reversal();
    let q = quote(0, 104.3, 104.35);
    let mut i = input(&c, &q);
    let day = [candle(MONDAY - DAY, 100.0, 118.0, 103.8, 110.0), candle(MONDAY, 1.0, 1.0, 1.0, 1.0)];
    i.d1 = &day;
    let a = analyze(&i);
    assert_eq!(a.setup.side, Some(Side::Buy), "{:#?}", a.setup);
    assert_eq!(a.setup.kind, Some(SetupKind::SweepChochOrderBlock));
    let plan = a.setup.plan.as_ref().unwrap();
    assert!(plan.stop < 103.0 && plan.target > plan.entry && plan.reward >= 1.5, "{plan:?}");
    assert!(plan.stop_distance.atr.unwrap().abs() >= 0.95, "no stop within an ordinary candle: {plan:?}");
    let met = |k| a.setup.checks.iter().find(|c| c.check == k).unwrap().met;
    assert_eq!((met(Check::Sweep), met(Check::Choch), met(Check::Zone)), (Some(true), Some(true), Some(true)));
    assert_eq!((met(Check::HtfBias), met(Check::Session)), (None, Some(true)), "unknown is not missing");
    assert_ne!(a.setup.state, SetupState::NoTrade);
    assert_eq!(a.data.quality, Quality::Live);
    assert!(a.log.iter().any(|n| n.kind == NoteKind::Swept && n.level == Some(LevelKind::PreviousDay)));
    assert!(a.log.windows(2).all(|w| w[0].time >= w[1].time));

    // The same content has the same revision, another price another one.
    assert_eq!(analyze(&i).revision, a.revision);
    let other = quote(0, 104.0, 104.05);
    let b = analyze(&Input { quote: Some(&other), ..i.clone() });
    assert_ne!(b.revision, a.revision);
    let (x, y) = (overlays(&i), overlays(&Input { quote: Some(&other), ..i.clone() }));
    assert_eq!(x.revision, y.revision, "nothing drawn depends on it");

    // Who listens hears of both, but only one of them matters.
    let mut m = crate::service::Market::default();
    let mut news = |x: &Analysis| m.news(Timeframe::M15, x);
    assert_eq!((news(&a), news(&a)), (Some(true), None));
    assert_eq!(news(&Analysis { revision: "other".into(), ..a.clone() }), Some(false));
    let mut wait = a.clone();
    (wait.revision, wait.setup.state) = ("third".into(), SetupState::None);
    assert_eq!(news(&wait), Some(true));

    // One that goes on and off within a candle is one setup.
    let mut m = crate::service::Market::default();
    let at = MONDAY + 13 * HOUR;
    m.note(Note {
        time: at + MINUTE,
        kind: NoteKind::SetupActive,
        timeframe: Some(Timeframe::M15),
        level: None,
        high: None,
        direction: Some(Direction::Up),
        price: None,
    });
    let told = |tf, up, time| m.told_setup(tf, Some(Direction::of(up)), time);
    assert!(told(Timeframe::M15, true, at + 14 * MINUTE));
    assert!(!told(Timeframe::M15, true, at + 15 * MINUTE), "the next candle");
    assert!(!told(Timeframe::M15, false, at + 2 * MINUTE), "the other way");
    assert!(!told(Timeframe::M5, true, at + 2 * MINUTE), "another timeframe");

    // The user decides what counts, and which ideas there are.
    let judged = |change: fn(&mut SetupRules)| {
        let mut risk = RiskSettings::default();
        change(&mut risk.setup);
        analyze(&Input { risk, ..i.clone() }).setup
    };
    let only =
        judged(|r| r.weights = Weights { htf_bias: 0.0, sweep: 3.0, choch: 1.0, zone: 0.0, volume: 0.0, session: 0.0 });
    let parts: Vec<_> = only.checks.iter().map(|c| (c.check, c.weight)).collect();
    assert_eq!((only.score, parts), (10, vec![(Check::Sweep, 7.5), (Check::Choch, 2.5)]));
    assert_ne!(judged(|r| r.kinds.sweep_choch_order_block = false).kind, Some(SetupKind::SweepChochOrderBlock));
    assert!(judged(|r| r.reward = 50.0).plan.is_none(), "no target is worth that much");
    let session = |s: Setup| s.checks.iter().find(|c| c.check == Check::Session).unwrap().met;
    assert_eq!(session(judged(|r| r.sessions = Counted { asia: true, london: false, new_york: false })), Some(false));

    // A wide spread, or no price: hands off.
    let wide = quote(0, 104.3, 106.3);
    let b = analyze(&Input { quote: Some(&wide), ..i.clone() });
    assert_eq!((b.setup.state, b.setup.reasons), (SetupState::NoTrade, vec![Reason::Spread]));
    assert_eq!(b.data.spread_limit, 30.0);
    // Unless the user allows more.
    let risk = RiskSettings { spread_limit: Some(b.data.spread_of_atr.unwrap() + 1.0), ..Default::default() };
    let b = analyze(&Input { quote: Some(&wide), risk, ..i.clone() });
    assert!(!b.setup.reasons.contains(&Reason::Spread) && b.data.spread_light == Some(Light::Yellow));
    let b = analyze(&Input { connected: false, ..i.clone() });
    assert_eq!((b.setup.state, b.data.quality), (SetupState::NoTrade, Quality::Delayed));
}

#[test]
fn spreads_are_remembered_for_four_hours() {
    let mut m = crate::service::Market::default();
    for (minute, spread, ratio) in [(0, 1.0, None), (1, 3.0, Some(3.0)), (2, 2.0, Some(2.0)), (5, 1.0, Some(1.0))] {
        m.remember(minute * 60_000, spread, ratio);
    }
    let seen: Vec<_> = m.past.iter().map(|p| (p.time / 60_000, p.spread, p.ratio)).collect();
    assert_eq!(seen, [(0, 3.0, Some(3.0)), (4, 1.0, Some(1.0))]);
    m.remember(241 * 60_000, 1.0, None);
    assert_eq!(m.past.iter().map(|p| p.time / 60_000).collect::<Vec<_>>(), [4, 240]);
}

#[test]
fn the_running_candle_changes_no_signal() {
    let mut c = reversal();
    let q = quote(0, 104.3, 104.35);
    let before = overlays(&input(&c, &q));
    let last = c.last().unwrap().clone();
    c.push(Candle { closed: false, ..candle(last.time + M15, last.close, 200.0, 50.0, 200.0) });
    let after = overlays(&input(&c, &q));
    assert_eq!((before.breaks, before.swings, before.zones), (after.breaks, after.swings, after.zones));
    assert_eq!(before.ema50, after.ema50);
}

#[test]
fn nothing_known() {
    let a = analyze(&Input { symbol: "EURUSD", digits: 5, ..Input::default() });
    assert_eq!((a.price, a.setup.state, a.structure.state), (None, SetupState::NoTrade, None));
    assert!(!a.data.clock && a.levels.is_empty() && a.risk.daily_left.is_none() && a.tick_volume.delta.is_none());
    assert!(overlays(&Input::default()).ema50.is_empty());
}

#[test]
fn profiles_of_day_and_session() {
    // Asia trades around 10, London since 08:00 UTC around 20.
    let all: Vec<Candle> = (0..12 * 14)
        .map(|i| {
            let p = if i < 12 * 8 { 10.0 } else { 20.0 };
            candle(MONDAY + i * 5 * MINUTE, p, p + 1.0, p - 1.0, p)
        })
        .collect();
    let of = |hours: i64| {
        let m5 = &all[..(hours * 12 + 1) as usize];
        let m15: Vec<Candle> = m5.iter().step_by(3).cloned().collect();
        let before = candle(MONDAY - DAY, 1.0, 1.0, 1.0, 1.0);
        let m15 = [vec![before], m15].concat();
        overlays(&Input { m5, m15: &m15, chart: &m15, offset: Some(0), digits: 1, ..Input::default() })
    };
    let late = of(12);
    let s = late.session_profile.unwrap();
    assert_eq!(s.kind, SessionKind::London);
    assert!((19.0..21.0).contains(&s.profile.poc) && (9.0..11.0).contains(&late.profile.unwrap().poc));
    // London has only just begun.
    assert_eq!(of(8).session_profile.unwrap().kind, SessionKind::Asia);
}

#[test]
fn pips() {
    let of = |s, d| {
        let u = build::Units::of(s, d);
        (u.pip, u.unit)
    };
    assert_eq!(of("EURUSD", 5), (0.0001, Unit::Pips));
    assert_eq!(of("USDJPY.a", 3), (0.01, Unit::Pips));
    assert_eq!(of("XAUUSD", 2), (0.1, Unit::Pips));
    assert_eq!(of("GER40", 1), (1.0, Unit::Points));
}

/// Counts what it is asked for.
struct Fake {
    asked: AtomicU32,
    /// Candles wanted at last.
    count: AtomicU32,
    events: broadcast::Sender<Event>,
}

#[async_trait]
impl Core for Fake {
    async fn accounts(&self) -> Result<Vec<AccountInfo>> {
        Ok(vec![])
    }
    async fn connection(&self, _: &str) -> Result<ConnectionState> {
        Ok(ConnectionState::Connected)
    }
    async fn account(&self, _: &str) -> Result<AccountInfo> {
        unimplemented!()
    }
    async fn symbols(&self, _: &str) -> Result<Vec<SymbolInfo>> {
        Ok(vec![])
    }
    async fn quote(&self, _: &str, _: &str) -> Result<Quote> {
        Ok(quote(0, 104.0, 104.1))
    }
    async fn candles(&self, _: &str, symbol: &str, _: Timeframe, _: Option<i64>, count: u32) -> Result<Vec<Candle>> {
        self.count.store(count, Ordering::Relaxed);
        if symbol != "X" {
            return Err(ApiError::new(ErrorCode::UnknownSymbol, "?"));
        }
        self.asked.fetch_add(1, Ordering::Relaxed);
        Ok(reversal())
    }
    async fn positions(&self, _: &str) -> Result<Vec<Position>> {
        unimplemented!()
    }
    async fn pending_orders(&self, _: &str) -> Result<Vec<PendingOrder>> {
        unimplemented!()
    }
    async fn deals(&self, _: &str, _: i64, _: i64) -> Result<Vec<Deal>> {
        unimplemented!()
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

#[tokio::test]
async fn asks_once_for_candles() {
    let fake = Arc::new(Fake { asked: AtomicU32::new(0), count: AtomicU32::new(0), events: broadcast::channel(1).0 });
    let analyst = Analyst::new(fake.clone());
    let risk = RiskSettings::default();
    let ask = || analyst.analysis("a", "X", Timeframe::M5, &risk, async { None });
    let first = ask().await.unwrap();
    assert_eq!(fake.asked.load(Ordering::Relaxed), 5);
    assert_eq!(ask().await.unwrap().revision, first.revision);
    analyst.overlays("a", "X", Timeframe::M5, &USUAL).await.unwrap();
    assert_eq!(fake.asked.load(Ordering::Relaxed), 5);
    let wrong = analyst.overlays("a", "Y", Timeframe::M5, &USUAL).await;
    assert_eq!(wrong.unwrap_err().code, ErrorCode::UnknownSymbol);
}

#[test]
fn no_plan_has_a_stop_within_an_ordinary_candle() {
    // A range that swings, seen from many places in it.
    let at = |i: usize| 100.0 + 4.0 * (i as f64 / 5.0).sin() + 0.8 * (i as f64 / 1.7).sin();
    let all: Vec<Candle> = (0..400)
        .map(|i| {
            let (open, close) = (at(i), at(i + 1));
            candle(
                MONDAY - 300 * MINUTE * 15 + i as i64 * 15 * MINUTE,
                open,
                open.max(close) + 0.3,
                open.min(close) - 0.3,
                close,
            )
        })
        .collect();
    let (mut ranges, mut plans, mut outer) = (0, 0, 0);
    for end in 100..all.len() {
        let c = &all[..end];
        let last = &c[end - 1];
        let q = quote(last.time + MINUTE, last.close, last.close + 0.02);
        let a = analyze(&Input { now: last.time + MINUTE, digits: 3, ..input(c, &q) });
        let Some(p) = a.setup.plan else { continue };
        plans += 1;
        if a.setup.kind == Some(SetupKind::RangePlay) {
            ranges += 1;
            let mut other = Input { now: last.time + MINUTE, digits: 3, ..input(c, &q) };
            other.risk.setup.edge = 5.0;
            let further = analyze(&other).setup;
            if let Some(o) = further.plan.filter(|_| further.kind == a.setup.kind && further.side == a.setup.side) {
                assert!((o.target - o.entry).abs() >= (p.target - p.entry).abs());
                outer += usize::from(o.entry != p.entry);
            }
        }
        assert!(p.stop_distance.atr.unwrap().abs() >= 0.95 && p.reward >= 1.0, "{p:?}");
    }
    assert!(plans > 0 && ranges > 0 && outer > 0, "{plans} plans, {ranges} in a range, {outer} further out");
}

#[test]
fn a_scan_tells_sweep_trend_and_day() {
    let mut c = reversal();
    let f = examine("X", &c, Timeframe::M15, 7, &USUAL).unwrap();
    let sweep = f.sweep.unwrap();
    assert_eq!((sweep.kind, sweep.up, sweep.price, sweep.ago), (LevelKind::Swing, false, 112.2, 3), "the newest one");
    // Before that, the low of 103.8.
    c.truncate(c.len() - 5);
    let f = examine("X", &c, Timeframe::M15, 7, &USUAL).unwrap();
    let sweep = f.sweep.unwrap();
    assert_eq!((sweep.kind, sweep.up, sweep.price, sweep.ago), (LevelKind::Swing, true, 103.8, 1));
    assert_eq!((f.symbol.as_str(), f.at, f.price, f.above), ("X", 7, 106.8, None));
    assert!(f.rsi.is_some_and(|v| (0.0..=100.0).contains(&v)) && f.trend.is_some());
    assert_eq!(f.change, None, "there is only one day");
    assert_eq!(examine("X", &c[..20], Timeframe::M15, 0, &USUAL), None);

    // The same a day later: against the close of the day before, and only while the sweep is recent.
    let mut two = reversal();
    two.extend((0..30).map(|i| candle(MONDAY + DAY + i * M15, 104.8, 110.0, 104.7, 110.04)));
    let f = examine("X", &two, Timeframe::M15, 0, &USUAL).unwrap();
    assert!((f.change.unwrap() - 5.0).abs() < 1e-9 && f.sweep.is_none_or(|s| s.ago < 30));
}

#[tokio::test(start_paused = true)]
async fn scans_run_one_at_a_time_and_tell_only_what_is_new() {
    let core = Arc::new(Fake { asked: AtomicU32::new(0), count: AtomicU32::new(0), events: broadcast::channel(1).0 });
    let scanner = Scanner::new(core.clone());
    assert_eq!(scanner.read("a", 0, 0).state, ScanState::Idle);
    assert!(
        !scanner.start("a", vec![], Timeframe::H1, USUAL)
            && !scanner.start("a", vec!["X".into()], Timeframe::M1, USUAL)
    );
    assert!(scanner.start("a", ["X", "none", "X"].map(String::from).to_vec(), Timeframe::H1, USUAL));
    let done = async |state| {
        while scanner.read("a", 0, 0).ended.is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(scanner.read("a", 0, 0).state, state);
    };
    done(ScanState::Done).await;
    let all = scanner.read("a", 0, 5);
    assert_eq!((all.total, all.done, all.empty, all.from, all.findings.len()), (3, 3, 1, 0, 2));
    let rest = scanner.read("a", all.id, 1);
    assert_eq!((rest.from, rest.findings.len()), (1, 1));
    assert_eq!(scanner.read("b", all.id, 0).state, ScanState::Idle, "of another account");

    assert!(scanner.start("a", vec!["none".into(); 50], Timeframe::H1, USUAL));
    assert!(scanner.read("a", all.id, 2).id > all.id);
    done(ScanState::Failed).await;
    assert_eq!(scanner.read("a", 0, 0).done, 9);

    assert_eq!(core.count.load(Ordering::Relaxed), 600);
    let short = Reading { slow: 20, ..USUAL };
    scanner.start("a", vec!["X".into(); 50], Timeframe::H1, short);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    scanner.stop();
    done(ScanState::Stopped).await;
    let asked = core.asked.load(Ordering::Relaxed);
    assert_eq!(core.count.load(Ordering::Relaxed), 300, "never less");
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!(core.asked.load(Ordering::Relaxed), asked);
}
