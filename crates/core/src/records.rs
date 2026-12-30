//! What the user and an AI see of the archive, and what they can change.

use std::collections::BTreeSet;
use std::sync::Arc;

use lumenview_api::{ErrorCode, Recording, Result, Timeframe, Unfinished};
use lumenview_archive::{Archive, Clock, Day, Gap, HISTDATA, Limits, Problem, Rule, Span};
use serde::Serialize;

use crate::api::{error, from_mt5, to_mt5};
use crate::app::{App, Asked, known};
use crate::candles::Source;

/// Candles in one question to the broker.
const PAGE: i64 = 5000;
/// Questions in one call of [`App::refill`].
const PAGES: usize = 10;
const HOUR: i64 = 3_600_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Records {
    pub limits: Limits,
    /// Of all brokers and accounts together.
    pub bytes: u64,
    pub problem: Option<Problem>,
    /// Of the broker that is logged in. `None`: not known yet.
    pub clock: Option<BrokerClock>,
    /// Those of the account that is logged in come first.
    pub symbols: Vec<Record>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrokerClock {
    /// How far it is ahead of UTC now.
    pub offset_minutes: i64,
    /// It was measured lately, and does not only follow from earlier times.
    pub certain: bool,
    /// When it changes to summer time, as far as the measurements tell.
    pub summer: Option<Rule>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    /// Names server and account, for [`App::delete_record`].
    pub source: String,
    /// It belongs to the account that is logged in.
    pub own: bool,
    pub symbol: String,
    /// Its ticks are recorded now. Without a connection as soon as there is one.
    pub recording: bool,
    /// What the user chose. `None`: recorded whenever something else needs its prices.
    pub choice: Option<bool>,
    pub bytes: u64,
    /// Begin of the first and of the last day with ticks on the broker's clock.
    pub ticks: Option<Span>,
    pub tick_days: usize,
    /// Time of the first candle of any timeframe.
    pub candles: Option<i64>,
    pub timeframes: Vec<Timeframe>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Refilled {
    /// Milliseconds of the time asked for that are still not known. 0: done.
    pub left: i64,
}

/// What there is of a symbol in files that the user imported. They are not from the broker and never mix with its
/// ticks. Their clock is UTC, so all times here are converted to the one of the broker that is logged in.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    /// False: there are some, but the broker's clock was never measured, so nobody knows where they belong.
    pub placed: bool,
    /// False: for a part of it the clock follows from the summer time that fits what was measured.
    pub certain: bool,
    /// The times without a gap, their ends exclusive.
    pub spans: Vec<Span>,
}

/// Imported ticks on the broker's clock. `at` stays the time in UTC.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedTicks {
    pub placed: bool,
    #[serde(flatten)]
    pub recording: Recording,
}

/// The times of days in a row that have no gap, their ends exclusive.
fn spans(days: &[Day]) -> Vec<Span> {
    let mut out = Vec::new();
    let Some(mut from) = days.first().map(|d| d.first) else { return out };
    for gap in days.iter().flat_map(|d| &d.gaps) {
        if gap.from >= from {
            out.push((from, gap.from + 1));
        }
        from = gap.to;
    }
    out.push((from, days[days.len() - 1].last + 1));
    out
}

/// Where a time on the broker's clock lies in UTC. Without an end stays without one.
fn utc(clock: &Clock, broker: i64) -> Option<i64> {
    const FAR: i64 = 1 << 52;
    if (0..FAR).contains(&broker) { Some(clock.at_broker(broker)?.utc) } else { Some(broker.clamp(0, FAR)) }
}

fn unreadable() -> lumenview_api::ApiError {
    error(ErrorCode::Internal, "the archive cannot be read or written")
}

impl App {
    /// Everything that was recorded. For what blocks, see [`App::in_archive`].
    pub fn archive(&self) -> &Archive {
        &self.0.archive
    }

    /// Works with files on a thread where that disturbs nobody.
    async fn in_archive<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Archive) -> std::io::Result<T> + Send + 'static,
    ) -> Result<T> {
        let archive = self.0.archive.clone();
        let busy = Unfinished::new();
        let work = move || {
            let _busy = busy;
            work(&archive)
        };
        let done = tokio::task::spawn_blocking(work).await;
        done.map_err(|_| unreadable())?.map_err(|_| unreadable())
    }

    /// The archive's name for the account that is logged in. The symbol must exist there.
    fn recorded_as(&self, symbol: &str) -> Result<String> {
        let shared = self.shared();
        let s = shared.session.as_ref().ok_or_else(|| error(ErrorCode::NotConnected, "not logged in"))?;
        known(&s.client, symbol)?;
        Ok(s.source.to_string())
    }

    pub async fn records(&self) -> Result<Records> {
        let (own, wanted) = match &self.shared().session {
            Some(s) => (Some(s.source.clone()), self.wanted(s)),
            None => (None, BTreeSet::<Arc<str>>::new()),
        };
        self.in_archive(move |archive| {
            let all = archive.overview()?;
            let chosen = own.as_ref().map(|o| archive.chosen(o)).unwrap_or_default();
            let on = |name: &str| all.limits.on && wanted.contains(name) && chosen.get(name) != Some(&false);
            let is_own = |source: &str| own.as_deref() == Some(source);
            let mut symbols: Vec<Record> = all
                .holdings
                .into_iter()
                .map(|h| {
                    let own = is_own(&h.source);
                    Record {
                        own,
                        recording: own && on(&h.symbol),
                        choice: chosen.get(&h.symbol).copied().filter(|_| own),
                        source: h.source,
                        symbol: h.symbol,
                        bytes: h.bytes,
                        ticks: h.ticks,
                        tick_days: h.tick_days,
                        candles: h.candles,
                        timeframes: h.timeframes,
                    }
                })
                .collect();
            // Also those that nothing came of yet.
            if let Some(source) = &own {
                let there: BTreeSet<String> = symbols.iter().filter(|r| r.own).map(|r| r.symbol.clone()).collect();
                let names: BTreeSet<&str> = wanted.iter().map(|w| &**w).chain(chosen.keys().map(|c| &**c)).collect();
                symbols.extend(names.into_iter().filter(|n| !there.contains(*n)).map(|n| Record {
                    source: source.to_string(),
                    own: true,
                    symbol: n.into(),
                    recording: on(n),
                    choice: chosen.get(n).copied(),
                    bytes: 0,
                    ticks: None,
                    tick_days: 0,
                    candles: None,
                    timeframes: vec![],
                }));
            }
            symbols.sort_by(|a, b| (!a.own, &a.source, &a.symbol).cmp(&(!b.own, &b.source, &b.symbol)));
            let clock = own.and_then(|o| {
                let clock = archive.clock(&o);
                let now = crate::app::now_ms();
                // It is told once a minute.
                let lately = clock.latest(now - 2 * 60_000);
                let offset = lately.or_else(|| clock.at_utc(now).map(|m| m.broker - m.utc))?;
                let certain = lately.is_some();
                Some(BrokerClock { offset_minutes: offset / 60_000, certain, summer: clock.summer() })
            });
            Ok(Records { limits: all.limits, bytes: all.bytes, problem: all.problem, clock, symbols })
        })
        .await
    }

    /// Ticks of a symbol day by day, with what was missed. Days without any are left out.
    pub async fn record_days(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<Day>> {
        let (source, symbol) = (self.recorded_as(symbol)?, symbol.to_owned());
        self.in_archive(move |a| a.days(&source, &symbol, from, to)).await
    }

    /// What the user imported of a symbol, as far as it touches this time on the broker's clock.
    pub async fn imported(&self, symbol: &str, from: i64, to: i64) -> Result<Imported> {
        let (source, symbol) = (self.recorded_as(symbol)?, symbol.to_owned());
        self.in_archive(move |a| {
            let clock = a.clock(&source);
            let none = |placed| Imported { placed, certain: true, spans: vec![] };
            let (Some(begin), Some(end)) = (utc(&clock, from), utc(&clock, to)) else {
                return Ok(none(a.days(HISTDATA, &symbol, 0, i64::MAX)?.is_empty()));
            };
            let mut out = none(true);
            for (from, to) in spans(&a.days(HISTDATA, &symbol, begin, end)?) {
                let (from, to) = (from.max(begin), to.min(end));
                if from >= to {
                    continue;
                }
                let (Some(first), Some(last)) = (clock.at_utc(from), clock.at_utc(to)) else { return Ok(none(false)) };
                out.certain &= first.certain && last.certain;
                out.spans.push((first.broker, last.broker));
            }
            Ok(out)
        })
        .await
    }

    /// The newest `most` imported ticks with `from <= time < to` on the broker's clock.
    pub async fn imported_ticks(&self, symbol: &str, from: i64, to: i64, most: usize) -> Result<ImportedTicks> {
        let (source, symbol) = (self.recorded_as(symbol)?, symbol.to_owned());
        self.in_archive(move |a| {
            let clock = a.clock(&source);
            let unknown = || -> std::io::Result<ImportedTicks> {
                let placed = a.days(HISTDATA, &symbol, 0, i64::MAX)?.is_empty();
                Ok(ImportedTicks { placed, recording: Recording { ticks: vec![], more: false, damaged: false } })
            };
            let (Some(begin), Some(end)) = (utc(&clock, from), utc(&clock, to)) else { return unknown() };
            let mut recording = a.ticks(HISTDATA, &symbol, begin, end, most)?;
            // Clocks change at a full hour only.
            for hour in recording.ticks.chunk_by_mut(|a, b| a.time.div_euclid(HOUR) == b.time.div_euclid(HOUR)) {
                let Some(m) = clock.at_utc(hour[0].time) else { return unknown() };
                let ahead = m.broker - m.utc;
                hour.iter_mut().for_each(|t| t.time += ahead);
            }
            // An hour that the clock had twice is told once, or time would go back. Markets rest then.
            recording.ticks.retain(|t| (from..to).contains(&t.time));
            Ok(ImportedTicks { placed: true, recording })
        })
        .await
    }

    pub async fn candle_gaps(&self, symbol: &str, tf: Timeframe, from: i64, to: i64) -> Result<Vec<Gap>> {
        let (source, symbol) = (self.recorded_as(symbol)?, symbol.to_owned());
        self.in_archive(move |a| a.candle_gaps(&source, &symbol, tf, from, to)).await
    }

    /// Records a symbol even if nothing shows it, or never. `None`: whenever its prices come anyway.
    pub async fn record_symbol(&self, symbol: &str, on: Option<bool>) -> Result<()> {
        let (source, symbol) = (self.recorded_as(symbol)?, symbol.to_owned());
        let stored = self.in_archive(move |a| Ok(a.choose(&source, &symbol, on))).await?;
        self.resubscribe(&self.shared());
        if stored { Ok(()) } else { Err(unreadable()) }
    }

    /// Only for the user: smaller limits delete at once.
    pub async fn set_record_limits(&self, limits: Limits) -> Result<()> {
        if !limits.sensible() {
            return Err(error(ErrorCode::InvalidArgument, "limits that keep nothing"));
        }
        let stored = self.in_archive(move |a| Ok(a.set_limits(limits))).await?;
        if stored { Ok(()) } else { Err(unreadable()) }
    }

    /// Only for the user. Deletes ticks and candles of a symbol for good.
    pub async fn delete_record(&self, source: &str, symbol: &str) -> Result<()> {
        let (source, symbol) = (source.to_owned(), symbol.to_owned());
        self.in_archive(move |a| a.delete(&source, &symbol)).await
    }

    /// Asks the broker for candles since `from` that the archive has never asked for, the newest first and only
    /// some at once. To be called again until nothing is left.
    pub async fn refill(&self, symbol: &str, tf: Timeframe, from: i64) -> Result<Refilled> {
        let source = self.recorded_as(symbol)?;
        let client = self.client().map_err(|_| error(ErrorCode::NotConnected, "not logged in"))?;
        let own = to_mt5(tf);
        // Closed ones only: the running candle is never known.
        let Some((_, clock)) = self.source(&client) else {
            return Err(error(ErrorCode::NotConnected, "not logged in"));
        };
        let end = (clock - own.seconds()) * 1000;
        let missing = async || {
            let (source, symbol) = (source.clone(), symbol.to_owned());
            self.in_archive(move |a| Ok(a.candles(&source, &symbol, tf, from.max(0), end)?.missing)).await
        };
        let page = PAGE * own.seconds() * 1000;
        let (mut left, mut asked) = (missing().await?, 0);
        while let Some(&(begin, to)) = left.last().filter(|_| asked < PAGES) {
            let begin = begin.max(to - page);
            let asks = Asked { app: self, client: &client, symbol, tf: own };
            // Whole seconds that hold all of it.
            asks.fetch(begin.div_euclid(1000), (to - 1).div_euclid(1000)).await.map_err(from_mt5)?;
            asked += 1;
            let now = missing().await?;
            if now == left {
                // Nothing is recorded, for example because the archive is full.
                return Err(unreadable());
            }
            left = now;
        }
        Ok(Refilled { left: left.iter().map(|s| s.1 - s.0).sum() })
    }
}
