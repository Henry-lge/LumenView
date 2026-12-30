//! Where an account stands, and whether a new order may go out.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use lumenview_api::{Deal, OrderKind, OrderRequest, PendingOrder, Position, Quote, Side, SymbolInfo};

use crate::clock::{Clock, MINUTE};
use crate::history::{Past, past};
use crate::judge::{Judge, Limit};
use crate::profile::{Base, Follows, Profile, Unlock, types};

/// How soon after a reset an equity still counts as that of the reset.
const AT_RESET: i64 = MINUTE;
/// After this long without a look the highest equity may have been missed.
const GAP: i64 = MINUTE;
const MOST_LOG: usize = 200;
const MOST_DAYS: usize = 400;

types! {
    /// A limit that broke. It stays until its day is over or the user restarts
    /// the account, whatever happens to the rules meanwhile.
    #[derive(Copy)]
    struct Break {
        pub limit: Limit,
        /// Unix milliseconds, UTC.
        pub at: i64,
        pub equity: f64,
        pub floor: f64,
        /// `None`: until the user restarts the account.
        pub until: Option<i64>,
        /// The user wanted it to stop new orders.
        pub locks: bool,
        /// The rules of that moment let the user end it before its time.
        pub may_lift: bool,
        /// It was counted from something that was not certain, see [`Record::correct`].
        pub approximate: bool,
        /// The user has let new orders out again.
        pub lifted: bool,
    }

    #[serde(tag = "kind")]
    enum What {
        Warned { limit: Limit },
        Broken { limit: Limit },
        /// An order that was not sent.
        Refused { symbol: String, volume: f64, side: Side, problems: Vec<Problem> },
        Lifted,
        /// The user set the first rules of the account.
        Created,
        /// The user set other rules.
        Changed,
        /// The user entered what the program could not know.
        Corrected,
        Restarted,
    }

    struct Event {
        pub at: i64,
        #[serde(flatten)]
        pub what: What,
    }

    /// What has to be remembered between two starts, as no server tells it.
    #[derive(Default)]
    #[serde(default)]
    struct Record {
        /// The equity at a reset at which something was open, by day.
        pub equities: BTreeMap<i64, f64>,
        /// What the user entered as the base of a day.
        pub base: Option<(i64, f64)>,
        /// The highest that was seen.
        pub peak: Option<f64>,
        /// The highest equity may be missing here.
        pub missed: bool,
        /// Until when somebody looked.
        pub looked: Option<i64>,
        pub breaks: Vec<Break>,
        /// Until when a warning was already told, by limit.
        pub warned: Vec<(Limit, i64)>,
        /// The oldest first.
        pub log: Vec<Event>,
    }

    #[derive(Copy, Eq)]
    enum Level { Fine, Warn, Broken, Unknown }

    struct LimitStatus {
        pub level: Level,
        /// The loss that is allowed.
        pub limit: f64,
        /// What it is counted from.
        pub from: f64,
        /// `from` is only the best that is known: the user should check it.
        pub approximate: bool,
        /// Equity at or below this breaks the rule.
        pub floor: f64,
        /// `None`: the equity is not known.
        pub left: Option<f64>,
        /// In percent, at least 0.
        pub used: Option<f64>,
    }

    struct TargetStatus {
        pub target: f64,
        /// With closed trades.
        pub gained: f64,
        pub left: f64,
        pub reached: bool,
    }

    /// Of days that are over. Today is told apart, as it can still change.
    struct DayCount {
        pub needed: u32,
        pub done: u32,
        pub today: bool,
        /// What a day has to earn.
        pub gain: Option<f64>,
    }

    struct BestDay {
        /// The best day's part of the whole profit in percent. `None`: there is no profit yet.
        pub percent: Option<f64>,
        pub limit: f64,
        pub kept: bool,
    }

    /// A number with an upper end.
    struct Count {
        pub now: f64,
        pub limit: f64,
        pub kept: bool,
    }

    struct SymbolLots {
        pub symbol: String,
        pub volume: f64,
    }

    /// One day of the rules, for a chart.
    struct Day {
        pub begin: i64,
        /// At its begin.
        pub balance: f64,
        pub result: f64,
        /// Positions that were opened.
        pub opened: usize,
        /// It earned enough to count.
        pub gained: bool,
        /// The floor of the whole account at its end, today that of now. Highs
        /// of open positions are only in the one of today.
        pub floor: Option<f64>,
    }

    struct Status {
        /// When this was found, Unix milliseconds in UTC like all times here.
        pub at: i64,
        pub balance: f64,
        pub equity: Option<f64>,
        /// When the running day began, and when the next one begins.
        pub day_begin: i64,
        pub next_reset: i64,
        /// Of the trades that were closed today.
        pub today: f64,
        pub daily: Option<LimitStatus>,
        pub max: Option<LimitStatus>,
        pub target: Option<TargetStatus>,
        pub trading_days: Option<DayCount>,
        pub gain_days: Option<DayCount>,
        pub best_day: Option<BestDay>,
        /// `None` here and below: no rule, or it is not known what is open.
        pub lots: Option<Count>,
        /// Symbols with more lots than allowed.
        pub too_many_lots: Vec<SymbolLots>,
        pub open_trades: Option<Count>,
        /// Symbols that are bought and sold at once, although that is forbidden.
        pub hedged: Vec<String>,
        /// Something is open at the weekend, although that is forbidden.
        pub open_at_weekend: bool,
        /// The limit that stops all new orders.
        pub locked: Option<Limit>,
        pub locked_until: Option<i64>,
        /// The user may end the lock before.
        pub may_lift: bool,
        /// Pending orders. A lock does not stop them.
        pub waiting: usize,
        /// The balance is not the starting balance with all results: a deposit,
        /// a withdrawal, or a wrong starting balance or begin.
        pub mismatch: Option<f64>,
        /// The oldest first.
        pub days: Vec<Day>,
    }

    #[derive(Copy, Eq)]
    enum Problem {
        /// A limit is broken.
        Locked,
        /// Something that has to be known for this order is not known now.
        Unknown,
        /// Without a stop loss there is no telling what it can lose.
        NoStop,
        DailyLoss,
        MaxLoss,
        LotsPerOrder,
        LotsPerSymbol,
        LotsTotal,
        OpenTrades,
        Hedging,
        News,
        Weekend,
    }

    /// An order held against the rules, before it is sent.
    struct Verdict {
        /// What it loses at its stop loss. `None`: no stop loss, or not known.
        pub loss: Option<f64>,
        /// The same for everything that is open or pending and has a stop loss.
        pub others: Option<f64>,
        /// Some of the others have no stop loss.
        pub unlimited: bool,
        /// Empty: it breaks nothing.
        pub problems: Vec<Problem>,
        /// Whether it would not be sent.
        pub refused: bool,
    }
}

/// What is known about the account right now.
#[derive(Debug, Clone, Copy)]
pub struct Now<'a> {
    pub clock: Clock,
    /// Without credit, like the equity.
    pub balance: f64,
    pub equity: Option<f64>,
    /// The equity comes from prices of this moment, and fits to `balance` and
    /// `deals`. Only then it can break a limit.
    pub certain: bool,
    /// Ascending, at least those since the begin of the account and up to now.
    pub deals: &'a [Deal],
    /// `None`: nobody knows for certain.
    pub open: Option<Open<'a>>,
}

#[derive(Debug, Clone, Copy)]
pub struct Open<'a> {
    pub positions: &'a [Position],
    pub orders: &'a [PendingOrder],
}

/// What an order has to be held against besides the account.
#[derive(Debug, Clone, Copy)]
pub struct Market<'a> {
    pub symbols: &'a HashMap<String, SymbolInfo>,
    pub quotes: &'a HashMap<String, Quote>,
    /// Important news for the symbol are near. `None`: the calendar is not known.
    pub news: Option<bool>,
}

fn cents(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn lots(v: f64) -> f64 {
    (v * 1e8).round() / 1e8
}

impl Open<'_> {
    fn all(&self) -> impl Iterator<Item = (&str, Side, f64)> {
        let positions = self.positions.iter().map(|p| (p.symbol.as_str(), p.side, p.volume));
        positions.chain(self.orders.iter().map(|o| (o.symbol.as_str(), o.side, o.volume)))
    }

    fn volume(&self, symbol: Option<&str>) -> f64 {
        lots(self.all().filter(|(s, ..)| symbol.is_none_or(|x| x == *s)).map(|(.., v)| v).fold(0.0, |a, v| a + v))
    }
}

impl Break {
    /// Whether it is still about this day.
    pub fn holds(&self, now: i64) -> bool {
        self.until.is_none_or(|end| now < end)
    }
}

impl Record {
    /// The same refusal again only moves on, so that a program that keeps
    /// trying does not push everything else out.
    pub fn note(&mut self, at: i64, what: What) {
        if let Some(last) = self.log.last_mut().filter(|e| matches!(what, What::Refused { .. }) && e.what == what) {
            last.at = at;
            return;
        }
        self.log.push(Event { at, what });
        self.log.drain(..self.log.len().saturating_sub(MOST_LOG));
    }

    /// The limit that stops new orders. The one that lasts longer first.
    pub fn lock(&self, now: i64) -> Option<Break> {
        let all = self.breaks.iter().filter(|b| b.locks && !b.lifted && b.holds(now));
        all.min_by_key(|b| b.until.is_some()).copied()
    }

    /// Lets orders out again after the daily limit. `false`: that is not possible.
    pub fn lift(&mut self, now: i64) -> bool {
        if !self.lock(now).is_some_and(|l| l.may_lift) {
            return false;
        }
        self.breaks.iter_mut().filter(|b| b.may_lift).for_each(|b| b.lifted = true);
        self.note(now, What::Lifted);
        true
    }

    /// The user has set other rules. What broke stays broken, but highs from
    /// before another begin no longer count.
    pub fn changed(&mut self, old: Option<&Profile>, new: &Profile, now: i64) {
        if old.is_none_or(|o| o.since != new.since || o.start_balance != new.start_balance) {
            let (breaks, log) = (std::mem::take(&mut self.breaks), std::mem::take(&mut self.log));
            *self = Self { breaks, log, ..Self::default() };
        }
        self.note(now, if old.is_none() { What::Created } else { What::Changed });
    }

    /// Begins anew, for a new phase of the account. Only the log stays.
    pub fn restart(&mut self, now: i64) {
        *self = Self { log: std::mem::take(&mut self.log), ..Self::default() };
        self.note(now, What::Restarted);
    }

    /// What the user reads elsewhere, for the running day. The next look at the
    /// account counts with it. A limit that only broke because of a wrong guess
    /// did not break.
    pub fn correct(&mut self, profile: &Profile, clock: Clock, base: Option<f64>, peak: Option<f64>) {
        if let Some(base) = base {
            self.base = Some((clock.day(profile.reset, clock.now), base));
        }
        if let Some(peak) = peak {
            (self.peak, self.missed, self.looked) = (Some(peak), false, Some(clock.now));
        }
        let start = profile.start_balance;
        let mut judge = Judge::new(profile);
        (judge.base, judge.peak) = (base.unwrap_or(start), peak.unwrap_or(start));
        self.breaks.retain(|b| {
            let entered = if b.limit == Limit::Daily { base } else { peak };
            !(b.approximate && entered.is_some() && judge.seen(b.equity).is_none_or(|l| l != b.limit))
        });
        self.note(clock.now, What::Corrected);
    }

    fn add(&mut self, new: Break) {
        if self.breaks.iter().any(|b| b.limit == new.limit && b.holds(new.at)) {
            return;
        }
        self.breaks.push(new);
        self.note(new.at, What::Broken { limit: new.limit });
    }
}

/// How much the balance differs from the starting balance with all results.
/// A new difference right after a trade only means that not all is here yet.
pub fn mismatch(profile: &Profile, clock: Clock, balance: f64, deals: &[Deal]) -> f64 {
    let since = deals.iter().filter(|d| clock.utc(d.time) >= profile.since);
    balance - profile.start_balance - since.map(|d| d.profit + d.commission + d.swap).sum::<f64>()
}

/// Looks at the account and remembers what must not be forgotten.
pub fn evaluate(profile: &Profile, record: &mut Record, now: &Now) -> Status {
    let (clock, at, reset) = (now.clock, now.clock.now, profile.reset);
    let day = clock.day(reset, at);
    let (begin, next) = (clock.begin(reset, day), clock.begin(reset, day + 1));
    let equity = now.equity.filter(|e| e.is_finite());
    let sure = equity.filter(|_| now.certain && now.open.is_some());

    if let Some(e) = sure {
        // Of a day that is not the first, and only if this is really its begin.
        if begin > profile.since && at - begin <= AT_RESET {
            record.equities.entry(day).or_insert(e);
        }
        while record.equities.len() > MOST_DAYS {
            record.equities.pop_first();
        }
    }
    let tickets: Vec<&str> = now.open.iter().flat_map(|o| o.positions).map(|p| p.ticket.as_str()).collect();
    let past = past(profile, clock, now.balance, now.deals, &tickets, |d| record.equities.get(&d).copied());
    let today = past.days.last().expect("there is always a day");
    let first = past.days.len() == 1;

    let mut judge = Judge::new(profile);
    if !first {
        let noted = record.equities.get(&day).copied().filter(|_| !today.flat);
        judge.begin_day(today.balance, noted.unwrap_or(today.balance));
    }
    let entered = record.base.filter(|(d, _)| *d == day).map(|(_, base)| base);
    judge.base = entered.unwrap_or(judge.base);
    judge.peak = past.peak.max(record.peak.unwrap_or(f64::MIN));
    if now.certain {
        judge.booked(now.balance);
    }

    // Who did not look may have missed a high.
    if equity.is_some() && now.open.is_some() {
        let looked = record.looked.unwrap_or(profile.since);
        let traded = || now.deals.iter().any(|d| clock.utc(d.time) >= looked);
        if at - looked > GAP && (!tickets.is_empty() || traded()) {
            record.missed = true;
        }
        record.looked = Some(at);
    }

    let sure_base = match profile.daily.map(|d| d.base) {
        Some(Base::Balance) => past.mismatch.is_none(),
        _ => past.mismatch.is_none() && (today.flat || record.equities.contains_key(&day)),
    };
    let guessed_base = entered.is_none() && !sure_base;
    let guessed_peak = match profile.max.map_or(Follows::Nothing, |m| m.follows) {
        Follows::Nothing => false,
        Follows::Equity => record.missed || past.mismatch.is_some(),
        Follows::Balance | Follows::DayEnd => past.mismatch.is_some(),
    };
    let new = |limit, at, equity, floor| {
        let daily = limit == Limit::Daily;
        Break {
            limit,
            at,
            equity,
            floor,
            until: daily.then_some(next),
            locks: profile.lock,
            may_lift: daily && profile.unlock == Unlock::Confirmed,
            approximate: if daily { guessed_base } else { guessed_peak },
            lifted: false,
        }
    };
    for b in &past.breaks {
        // A day that is over is no longer of interest.
        if b.limit == Limit::Max || b.day == day {
            record.add(new(b.limit, b.at, b.equity, b.floor));
        }
    }
    let (daily_floor, max_floor) = (judge.daily_floor(), judge.max_floor());
    if let Some(e) = sure
        && let Some(limit) = judge.seen(e)
    {
        let floor = if limit == Limit::Daily { daily_floor } else { max_floor };
        record.add(new(limit, at, e, floor.unwrap_or_default()));
    }
    if judge.peak > record.peak.unwrap_or(profile.start_balance) {
        record.peak = Some(judge.peak);
    }

    let start = profile.start_balance;
    let status = |limit: Limit, allowed: f64, from: f64, floor: f64, approximate: bool| {
        let left = equity.map(|e| e - floor);
        let used = left.map(|l| ((allowed - l) / allowed * 100.0).max(0.0));
        let broken = record.breaks.iter().any(|b| b.limit == limit && b.holds(at));
        let level = match used {
            _ if broken => Level::Broken,
            None => Level::Unknown,
            Some(u) if u >= 100.0 => Level::Broken,
            Some(u) if profile.warn_at.is_some_and(|w| u >= w) => Level::Warn,
            Some(_) => Level::Fine,
        };
        LimitStatus {
            level,
            limit: cents(allowed),
            from: cents(from),
            approximate,
            floor: cents(floor),
            left: left.map(cents),
            used: used.map(|u| (u * 10.0).round() / 10.0),
        }
    };
    let daily = profile
        .daily
        .zip(judge.daily_floor())
        .map(|(d, floor)| status(Limit::Daily, d.limit.money(start), judge.base, floor, guessed_base));
    let max = profile.max.zip(judge.max_floor()).map(|(m, floor)| {
        let from = if m.follows == Follows::Nothing { start } else { judge.peak };
        status(Limit::Max, m.limit.money(start), from, floor, guessed_peak)
    });
    for (limit, s, until) in [(Limit::Daily, &daily, next), (Limit::Max, &max, i64::MAX)] {
        let warns = s.as_ref().is_some_and(|s| s.level == Level::Warn);
        record.warned.retain(|(_, end)| at < *end);
        // Told once a day, and once for the whole account.
        if warns && !record.warned.iter().any(|(l, _)| *l == limit) {
            record.warned.push((limit, until));
            record.note(at, What::Warned { limit });
        }
    }

    let gain = profile.gain_days.map(|g| g.gain.money(start));
    let gained = |d: f64| gain.is_some_and(|g| d >= g - 1e-9);
    let lock = record.lock(at);
    let (volumes, hedged) = now.open.map_or_else(Default::default, |o| together(&o));
    let count = |now: f64, limit: f64| Count { now, limit, kept: now <= limit + 1e-9 };
    Status {
        at,
        balance: cents(now.balance),
        equity: equity.map(cents),
        day_begin: begin,
        next_reset: next,
        today: cents(today.result),
        daily,
        max,
        target: profile.target.map(|t| {
            let (target, gained) = (t.money(start), now.balance - start);
            let left = (target - gained).max(0.0);
            TargetStatus { target: cents(target), gained: cents(gained), left: cents(left), reached: left < 1e-9 }
        }),
        trading_days: profile.trading_days.map(|needed| days(&past, needed, None, |d| d.opened > 0)),
        gain_days: profile.gain_days.map(|g| days(&past, g.count, gain.map(cents), |d| gained(d.result))),
        best_day: profile.best_day.map(|limit| best_day(&past, limit)),
        lots: profile.lots.total.zip(now.open).map(|(limit, o)| count(o.volume(None), limit)),
        too_many_lots: volumes
            .into_iter()
            .filter(|(_, v)| profile.lots.per_symbol.is_some_and(|limit| *v > limit + 1e-9))
            .map(|(symbol, volume)| SymbolLots { symbol, volume })
            .collect(),
        open_trades: profile.open_trades.zip(now.open).map(|(limit, o)| count(o.all().count() as f64, limit.into())),
        hedged: if profile.no_hedging { hedged } else { vec![] },
        open_at_weekend: profile.weekend.is_some() && !tickets.is_empty() && clock.weekend(0),
        locked: lock.map(|l| l.limit),
        locked_until: lock.and_then(|l| l.until),
        may_lift: lock.is_some_and(|l| l.may_lift),
        waiting: now.open.map_or(0, |o| o.orders.len()),
        mismatch: past.mismatch.map(cents),
        days: past
            .days
            .iter()
            .skip(past.days.len().saturating_sub(MOST_DAYS))
            .map(|d| Day {
                begin: clock.begin(reset, d.day).max(profile.since),
                balance: cents(d.balance),
                result: cents(d.result),
                opened: d.opened,
                gained: gained(d.result),
                floor: if d.day == day { max_floor } else { d.floor }.map(cents),
            })
            .collect(),
    }
}

/// Lots by symbol, and symbols with open positions in both directions.
fn together(open: &Open) -> (BTreeMap<String, f64>, Vec<String>) {
    let mut volumes = BTreeMap::new();
    for (symbol, _, volume) in open.all() {
        let v: &mut f64 = volumes.entry(symbol.to_owned()).or_default();
        *v = lots(*v + volume);
    }
    let of = |side| open.positions.iter().filter(move |p| p.side == side).map(|p| p.symbol.clone());
    let bought: BTreeSet<_> = of(Side::Buy).collect();
    let sold: BTreeSet<_> = of(Side::Sell).collect();
    (volumes, bought.intersection(&sold).cloned().collect())
}

fn days(past: &Past, needed: u32, gain: Option<f64>, counts: impl Fn(&crate::history::PastDay) -> bool) -> DayCount {
    let (today, before) = past.days.split_last().expect("there is always a day");
    DayCount { needed, done: before.iter().filter(|d| counts(d)).count() as u32, today: counts(today), gain }
}

fn best_day(past: &Past, limit: f64) -> BestDay {
    let all: f64 = past.days.iter().map(|d| d.result).sum();
    let best = past.days.iter().map(|d| d.result).fold(0.0, f64::max);
    let percent = (all > 0.0).then(|| (best / all * 1000.0).round() / 10.0);
    BestDay { percent, limit, kept: percent.is_some_and(|p| p <= limit) }
}

/// What a move between two prices is worth, 0 if it is no loss.
fn loss(s: Option<&SymbolInfo>, side: Side, from: f64, to: f64, volume: f64) -> Option<f64> {
    let s = s?;
    let (size, value) = (s.tick_size.filter(|v| *v > 0.0)?, s.tick_value.filter(|v| *v > 0.0)?);
    let way = if side == Side::Buy { from - to } else { to - from };
    Some((way / size * value * volume).max(0.0)).filter(|v| v.is_finite())
}

/// Holds a new order against the rules. `status` has to be of this moment.
pub fn judge_order(profile: &Profile, status: &Status, now: &Now, market: &Market, order: &OrderRequest) -> Verdict {
    let mut problems = Vec::new();
    let mut found = |problem: Problem, is: bool| {
        if is && !problems.contains(&problem) {
            problems.push(problem);
        }
    };
    found(Problem::Locked, status.locked.is_some());

    let symbol = |name: &str| market.symbols.get(name);
    let quote = |name: &str| market.quotes.get(name).filter(|q| q.bid > 0.0 && q.ask > 0.0);
    let entry = match order.kind {
        OrderKind::Market => quote(&order.symbol).map(|q| if order.side == Side::Buy { q.ask } else { q.bid }),
        OrderKind::StopLimit => order.stop_limit_price,
        _ => order.price,
    };
    let at_stop = |sl: f64| loss(symbol(&order.symbol), order.side, entry?, sl, order.volume);
    let lost = order.sl.and_then(at_stop);

    let mut others = now.open.map(|_| 0.0);
    let mut unlimited = false;
    let mut add = |sl: Option<f64>, loss: &dyn Fn(f64) -> Option<f64>| match sl {
        Some(sl) => others = others.zip(loss(sl)).map(|(a, b)| a + b),
        None => unlimited = true,
    };
    for p in now.open.iter().flat_map(|o| o.positions) {
        // From the price of now, as the equity has the loss until here.
        let price = quote(&p.symbol).map(|q| if p.side == Side::Buy { q.bid } else { q.ask });
        add(p.sl, &|sl| loss(symbol(&p.symbol), p.side, price?, sl, p.volume));
    }
    for o in now.open.iter().flat_map(|o| o.orders) {
        let entry = o.stop_limit_price.unwrap_or(o.price);
        add(o.sl, &|sl| loss(symbol(&o.symbol), o.side, entry, sl, o.volume));
    }

    found(Problem::NoStop, profile.require_stop && order.sl.is_none());
    if profile.daily.is_some() || profile.max.is_some() {
        found(Problem::Unknown, status.equity.is_none() || others.is_none() || order.sl.is_some() && lost.is_none());
        // What an order without a stop loss can lose is not known. It counts as
        // nothing, so that such an order passes wherever the smallest one with
        // a stop loss would, and is refused once the others can use up the rest.
        let least = lost.unwrap_or(0.0) + others.unwrap_or(0.0);
        let beyond =
            |s: &Option<LimitStatus>| s.as_ref().and_then(|s| s.left).is_some_and(|l| least >= l - profile.early());
        found(Problem::DailyLoss, beyond(&status.daily));
        found(Problem::MaxLoss, beyond(&status.max));
    }

    let more = |limit: Option<f64>, volume: f64| limit.is_some_and(|l| volume > l + 1e-9);
    let l = profile.lots;
    found(Problem::LotsPerOrder, more(l.per_order, order.volume));
    let needs_open = l.per_symbol.is_some() || l.total.is_some() || profile.open_trades.is_some() || profile.no_hedging;
    match now.open {
        None => found(Problem::Unknown, needs_open),
        Some(open) => {
            found(Problem::LotsPerSymbol, more(l.per_symbol, open.volume(Some(&order.symbol)) + order.volume));
            found(Problem::LotsTotal, more(l.total, open.volume(None) + order.volume));
            found(Problem::OpenTrades, profile.open_trades.is_some_and(|n| open.all().count() >= n as usize));
            // A pending order in the other direction would become a hedge.
            let sides: HashSet<Side> = open.all().filter(|(s, ..)| *s == order.symbol).map(|(_, s, _)| s).collect();
            found(Problem::Hedging, profile.no_hedging && sides.iter().any(|s| *s != order.side));
        }
    }
    if profile.news.is_some() {
        found(Problem::News, market.news == Some(true));
        found(Problem::Unknown, market.news.is_none());
    }
    let before = |minutes: u32| i64::from(minutes) * MINUTE;
    found(Problem::Weekend, profile.weekend.is_some_and(|m| now.clock.weekend(before(m))));

    Verdict {
        loss: lost.map(cents),
        others: others.map(cents),
        unlimited,
        refused: status.locked.is_some() || profile.lock && !problems.is_empty(),
        problems,
    }
}
