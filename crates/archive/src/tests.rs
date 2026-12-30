use super::*;

const NOW: i64 = 1_798_500_000_000;
const SERVER: &str = "Broker-Demo";

fn tick(time: i64) -> Tick {
    Tick { time, at: time - 7_200_000, bid: 1.08523, ask: 1.08531, last: None, volume: None, gap: None }
}

fn candle(time: i64, close: f64) -> Candle {
    Candle { time, open: 1.0, high: 2.0, low: 0.5, close, tick_volume: 9, closed: true }
}

/// Without a thread, so that only the test decides when something is written.
fn open(dir: &Path) -> Archive {
    Archive(Arc::new(Inner { files: Files::Disk(dir.into()), disk: Mutex::default(), state: Mutex::default() }))
}

fn times(t: &Recording) -> Vec<i64> {
    t.ticks.iter().map(|t| t.time).collect()
}

#[test]
fn ticks_survive_a_restart_with_a_mark() {
    let dir = tempfile::tempdir().unwrap();
    let a = open(dir.path());
    let read = |a: &Archive, from, to, most| a.ticks(SERVER, "EURUSD", from, to, most).unwrap();
    let midnight = NOW.div_euclid(DAY) * DAY + DAY;
    for t in [midnight - 2000, midnight - 1000, midnight] {
        a.tick(SERVER, "EURUSD", 5, tick(t));
    }
    a.tick(SERVER, "eurusd", 5, tick(midnight));
    let before = read(&a, 0, i64::MAX, 10);
    assert_eq!(times(&before), [midnight - 2000, midnight - 1000, midnight], "not written yet");
    a.flush();
    assert_eq!(read(&a, 0, i64::MAX, 10), before);
    drop(a);

    let a = open(dir.path());
    a.tick(SERVER, "EURUSD", 5, tick(midnight + 5000));
    a.tick(SERVER, "EURUSD", 5, tick(midnight + 6000));
    a.interrupt("other");
    a.tick(SERVER, "EURUSD", 5, tick(midnight + 7000));
    a.follow(SERVER, |s| s == "GBPUSD");
    a.tick(SERVER, "EURUSD", 5, tick(midnight + 8000));
    let all = read(&a, i64::MIN, i64::MAX, 100);
    assert!(!all.more && !all.damaged);
    assert_eq!(
        all.ticks.iter().map(|t| t.gap).collect::<Vec<_>>(),
        [Some(Missed::Closed), None, None, Some(Missed::Closed), None, None, Some(Missed::NotFollowed)]
    );
    let gap = Gap { from: midnight, to: midnight + 5000, kind: GapKind::NotRecorded(Missed::Closed) };
    assert_eq!(unrecorded(&all.ticks)[0], gap);

    let newest = read(&a, 0, i64::MAX, 2);
    assert_eq!((times(&newest), newest.more), (vec![midnight + 7000, midnight + 8000], true));
    assert_eq!(times(&read(&a, midnight - 1000, midnight + 5000, 9)), [midnight - 1000, midnight]);
    assert_eq!(read(&a, 0, 1, 9).ticks, []);
}

#[test]
fn missing_values_are_never_zero() {
    let a = Archive::open(None);
    a.tick(SERVER, "X", 2, Tick { last: Some(0.0), volume: Some(0.0), ..tick(NOW) });
    a.tick(SERVER, "X", 2, Tick { ask: 0.0, ..tick(NOW) });
    a.tick(SERVER, "X", 2, Tick { last: Some(1.5), ..tick(NOW) });
    let all = a.ticks(SERVER, "X", 0, i64::MAX, 9).unwrap().ticks;
    assert_eq!(all.iter().map(|t| (t.last, t.volume)).collect::<Vec<_>>(), [(None, None), (Some(1.5), None)]);
}

#[test]
fn candles_know_what_was_never_asked() {
    const H: i64 = 3_600_000;
    let dir = tempfile::tempdir().unwrap();
    let a = open(dir.path());
    let year = 1_798_761_600_000; // 2027-01-01
    let told = |from: i64, to: i64, close| {
        let all = (from..to).map(|i| candle(year + i * H, close)).collect();
        a.told(SERVER, "XAUUSD", Timeframe::H1, 2, (year + from * H, year + to * H), all);
    };
    let read = |from: i64, to: i64| a.candles(SERVER, "XAUUSD", Timeframe::H1, year + from * H, year + to * H).unwrap();
    told(-3, 2, 1.1);
    told(4, 6, 1.2);
    let got = read(-5, 7);
    assert_eq!(got.candles.len(), 7);
    assert_eq!(got.missing, [(-5, -3), (2, 4), (6, 7)].map(|(a, b)| (year + a * H, year + b * H)));
    // The server's last word counts, and the same again takes no room.
    told(1, 3, 1.3);
    assert_eq!(
        read(1, 3),
        Candles { candles: vec![candle(year + H, 1.3), candle(year + 2 * H, 1.3)], missing: vec![] }
    );
    let size = a.overview().unwrap().bytes;
    told(1, 3, 1.3);
    told(1, 3, 1.300_000_000_01);
    assert_eq!(a.overview().unwrap().bytes, size);
    let last = a.candles_before(SERVER, "XAUUSD", Timeframe::H1, year + H, 3).unwrap();
    assert_eq!(last.iter().map(|k| (k.time - year) / H).collect::<Vec<_>>(), [-2, -1, 0]);
    // Many changes do not pile up.
    for i in 0..250 {
        told(4, 5, 1.0 + f64::from(i) / 100.0);
        read(4, 5);
    }
    assert_eq!(read(4, 5).candles[0].close, 3.49);
    assert!(a.overview().unwrap().bytes < size + 5000);
    let gaps = a.candle_gaps(SERVER, "XAUUSD", Timeframe::H1, year, year + 7 * H).unwrap();
    assert_eq!(
        gaps,
        [(3, 4), (6, 7)].map(|(a, b)| Gap { from: year + a * H, to: year + b * H, kind: GapKind::NotStored })
    );
}

#[test]
fn damaged_candles_are_asked_for_again() {
    let dir = tempfile::tempdir().unwrap();
    let a = open(dir.path());
    let month = chunk(Timeframe::M1, NOW).1;
    let known = (month.0 - 60_000, month.0 + 120_000);
    let all = || vec![candle(month.0 - 60_000, 1.0), candle(month.0, 1.0), candle(month.0 + 60_000, 1.0)];
    a.told(SERVER, "X", Timeframe::M1, 2, known, all());
    a.flush();
    let path = dir.path().join("+broker-+demo/candles/+x/M1-202612.lvc");
    let mut raw = std::fs::read(&path).unwrap();
    *raw.last_mut().unwrap() ^= 1;
    std::fs::write(&path, raw).unwrap();
    let read = || a.candles(SERVER, "X", Timeframe::M1, known.0, known.1).unwrap();
    assert_eq!((read().candles.len(), read().missing), (1, vec![(month.0, known.1)]));
    a.told(SERVER, "X", Timeframe::M1, 2, known, all());
    assert_eq!(read(), Candles { candles: all(), missing: vec![] });
    assert_eq!(read().missing, [], "the file is whole again");
}

#[test]
fn keeps_to_its_limits() {
    let dir = tempfile::tempdir().unwrap();
    let a = open(dir.path());
    let now = utc();
    for days in 0..40 {
        // Not all the same, or it needs no room.
        for i in 0..2000 {
            a.tick(SERVER, "X", 5, tick(now - days * DAY + i));
        }
    }
    let old = now - 800 * DAY;
    a.told(SERVER, "X", Timeframe::M1, 5, (old, old + 60_000), vec![candle(old, 1.0)]);
    a.told(SERVER, "X", Timeframe::D1, 5, (old, old + DAY), vec![candle(old, 1.0)]);
    let limits = Limits { tick_days: Some(10), ..Limits::default() };
    a.flush();
    assert!(a.set_limits(limits));
    let held = &a.overview().unwrap().holdings[0];
    assert!((10..=12).contains(&held.tick_days), "{}", held.tick_days);
    assert_eq!(held.timeframes, [Timeframe::M1, Timeframe::D1]);
    assert!(held.candles.is_some());
    a.set_limits(Limits { candle_days: Some(30), ..limits });
    assert_eq!(a.overview().unwrap().holdings[0].timeframes, [Timeframe::D1]);
    // Otherwise it would look as if the broker had none.
    assert_eq!(a.candles(SERVER, "X", Timeframe::M1, old, old + 1).unwrap().missing, [(old, old + 1)]);
    assert!(!a.set_limits(Limits { megabytes: 0, ..limits }));
    assert_eq!(open(dir.path()).limits(), Limits::default(), "read by `Archive::open` only");
    assert_eq!(Archive::open(Some(dir.path())).limits(), Limits { candle_days: Some(30), ..limits });

    // Too little even for the present.
    let tight = Limits { megabytes: 0, ..limits };
    lock(&a.0.state).limits = tight;
    a.0.tidy();
    assert_eq!(a.overview().unwrap().problem, Some(Problem::Full));
    let count = |a: &Archive| a.ticks(SERVER, "X", 0, i64::MAX, usize::MAX).unwrap().ticks.len();
    let before = count(&a);
    assert!(before > 0 && before <= 4000);
    a.tick(SERVER, "X", 5, tick(now));
    assert_eq!(count(&a), before);
}

#[test]
fn a_disk_that_fails_loses_nothing_at_once() {
    let dir = tempfile::tempdir().unwrap();
    // A file where the folder should be.
    let place = dir.path().join("archive");
    std::fs::write(&place, "").unwrap();
    let a = open(&place);
    a.tick(SERVER, "X", 5, tick(NOW));
    a.flush();
    assert_eq!(lock(&a.0.state).problem, Some(Problem::Write));
    a.tick(SERVER, "X", 5, tick(NOW + 1000));
    std::fs::remove_file(&place).unwrap();
    a.flush();
    assert_eq!(times(&a.ticks(SERVER, "X", 0, i64::MAX, 9).unwrap()), [NOW, NOW + 1000]);
    assert_eq!(a.overview().unwrap().problem, None);
}

#[test]
fn deletes_one_symbol_only() {
    let a = Archive::open(None);
    for s in ["EURUSD", "EURUSD.a"] {
        a.tick(SERVER, s, 5, tick(NOW));
        a.told(SERVER, s, Timeframe::H1, 5, (0, 3_600_000), vec![candle(0, 1.0)]);
    }
    a.delete(SERVER, "EURUSD").unwrap();
    let held = a.overview().unwrap().holdings;
    assert_eq!(held.iter().map(|h| h.symbol.as_str()).collect::<Vec<_>>(), ["EURUSD.a"]);
    assert_eq!(a.candles(SERVER, "EURUSD", Timeframe::H1, 0, 1).unwrap().missing, [(0, 1)]);
}

#[test]
fn the_clock_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let a = open(dir.path());
    a.measured_at(SERVER, NOW, 7_200_000);
    a.measured_at(SERVER, NOW + 60_000, 7_200_000);
    drop(a);
    let clock = open(dir.path()).clock(SERVER);
    assert!(clock.at_utc(NOW + 30_000).unwrap().certain);
    assert_eq!(open(dir.path()).clock("other"), Clock::default());
}

#[test]
fn files_and_their_times() {
    for day in (0..40_000).step_by(17) {
        let file = day_file("s", "x", day * DAY + 5);
        assert_eq!(day_of(file.rsplit('/').next().unwrap()), Some(day * DAY));
    }
    assert_eq!((day_of("20260230.lvt"), day_of("x.lvt")), (None, None));
    for tf in [Timeframe::M1, Timeframe::H1] {
        for t in (0..800).map(|i| NOW + i * DAY) {
            let (part, span) = chunk(tf, t);
            assert!((span.0..span.1).contains(&t));
            for t in [span.0, span.1 - 1] {
                assert_eq!(chunk(tf, t), (part.clone(), span));
            }
            assert_ne!(chunk(tf, span.1).0, part);
        }
    }
}

#[test]
fn the_user_chooses_symbols() {
    let dir = tempfile::tempdir().unwrap();
    let a = open(dir.path());
    a.tick(SERVER, "X", 5, tick(NOW));
    assert!(a.choose(SERVER, "X", Some(false)) && a.choose(SERVER, "Y", Some(true)));
    a.tick(SERVER, "X", 5, tick(NOW + 1));
    a.interrupt(SERVER);
    assert_eq!(open(dir.path()).chosen(SERVER), BTreeMap::from([("X".into(), false), ("Y".into(), true)]));
    a.choose(SERVER, "X", None);
    a.tick(SERVER, "X", 5, tick(NOW + 2));
    let got = a.ticks(SERVER, "X", 0, i64::MAX, 9).unwrap();
    assert_eq!(times(&got), [NOW, NOW + 2]);
    assert_eq!(got.ticks[1].gap, Some(Missed::NotFollowed), "the first reason counts");
}

#[test]
fn days_tell_what_was_missed() {
    let dir = tempfile::tempdir().unwrap();
    let a = open(dir.path());
    let midnight = NOW.div_euclid(DAY) * DAY + DAY;
    a.tick(SERVER, "EURUSD", 5, tick(midnight - 1000));
    a.flush();
    drop(a);
    let a = open(dir.path());
    a.tick(SERVER, "EURUSD", 5, tick(midnight + 5000));
    a.tick(SERVER, "EURUSD", 5, tick(midnight + 6000));
    let gap = Gap::between(midnight - 1000, midnight + 5000, Missed::Closed);
    let today =
        Day { day: midnight, count: 2, first: midnight + 5000, last: midnight + 6000, gaps: vec![gap], damaged: false };
    // The gap began before the time asked for.
    assert_eq!(a.days(SERVER, "EURUSD", midnight, i64::MAX).unwrap(), std::slice::from_ref(&today));
    let both = a.days(SERVER, "EURUSD", 0, i64::MAX).unwrap();
    assert_eq!((both.len(), both[0].gaps.len(), &both[1]), (2, 0, &today));
    // Not what was true a moment ago.
    a.interrupt(SERVER);
    a.tick(SERVER, "EURUSD", 5, tick(midnight + 9000));
    let now = a.days(SERVER, "EURUSD", midnight, i64::MAX).unwrap().remove(0);
    assert_eq!((now.count, now.gaps.len(), now.last), (3, 2, midnight + 9000));
    assert_eq!(a.days(SERVER, "GBPUSD", 0, i64::MAX).unwrap(), []);
}

#[test]
fn limits_that_cannot_be_read_delete_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let a = open(dir.path());
    // Older than the limit of a new archive.
    let old = utc() - 400 * DAY;
    a.tick(SERVER, "EURUSD", 5, tick(old));
    a.flush();
    drop(a);
    let limits = dir.path().join(LIMITS);
    let unreadable: [&dyn Fn(); 2] = [&|| std::fs::write(&limits, "{").unwrap(), &|| {
        std::fs::remove_file(&limits).unwrap();
        std::fs::create_dir(&limits).unwrap();
    }];
    for break_it in unreadable {
        break_it();
        let a = Archive::open(Some(dir.path()));
        assert!(!a.limits().on);
        a.tick(SERVER, "EURUSD", 5, tick(utc()));
        a.0.tidy();
        assert_eq!(times(&a.ticks(SERVER, "EURUSD", 0, i64::MAX, 10).unwrap()), [old]);
        assert_eq!(a.overview().unwrap().problem, Some(Problem::Read));
    }
}
