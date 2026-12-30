//! What the user sets. There are no presets: every number is the user's own.

use serde::{Deserialize, Serialize};

use crate::clock::Reset;

macro_rules! types {
    ($($(#[$meta:meta])* $kind:ident $name:ident $body:tt)*) => {$(
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        $(#[$meta])*
        pub $kind $name $body
    )*};
}
pub(crate) use types;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Amount {
    pub value: f64,
    /// Percent of the starting balance, otherwise money.
    pub percent: bool,
}

types! {
    /// From what a day's loss is counted, as of the last reset.
    #[derive(Copy, Eq)]
    enum Base { Balance, Equity, Higher }

    #[derive(Copy)]
    #[serde(deny_unknown_fields)]
    struct Daily {
        pub limit: Amount,
        pub base: Base,
    }

    /// What moves the lowest allowed equity up.
    #[derive(Copy, Eq)]
    enum Follows {
        /// It stays where it was at the start.
        Nothing,
        /// Every new high of the equity.
        Equity,
        /// Every new high of the balance.
        Balance,
        /// New highs of the balance, looked at only at each reset.
        DayEnd,
    }

    #[derive(Copy)]
    #[serde(deny_unknown_fields)]
    struct Max {
        pub limit: Amount,
        pub follows: Follows,
        /// It never moves above the starting balance.
        pub stops_at_start: bool,
    }

    /// Days that earned at least `gain`, with closed trades.
    #[derive(Copy)]
    #[serde(deny_unknown_fields)]
    struct GainDays {
        pub count: u32,
        pub gain: Amount,
    }

    /// Open and pending together. `None`: no limit.
    #[derive(Copy, Default)]
    #[serde(deny_unknown_fields)]
    struct Lots {
        pub per_order: Option<f64>,
        pub per_symbol: Option<f64>,
        pub total: Option<f64>,
    }

    /// Something that nobody can compute, for the user to tick off.
    #[serde(deny_unknown_fields)]
    struct Own {
        pub name: String,
        pub text: String,
        pub done: bool,
    }

    /// When a broken daily limit lets new orders out again.
    #[derive(Copy, Eq)]
    enum Unlock {
        NextDay,
        /// Then too, or before if the user says so.
        Confirmed,
    }

    /// The rules of one account. What is `None` is not checked.
    #[serde(deny_unknown_fields)]
    struct Profile {
        /// What the user calls the rules.
        pub name: String,
        pub start_balance: f64,
        /// When the account, or this phase of it, began. Unix milliseconds, UTC.
        pub since: i64,
        pub reset: Reset,
        pub daily: Option<Daily>,
        pub max: Option<Max>,
        /// The profit to reach, with closed trades.
        pub target: Option<Amount>,
        /// Days on which a position was opened, at least.
        pub trading_days: Option<u32>,
        pub gain_days: Option<GainDays>,
        /// The best day may be at most this part of the whole profit, in percent.
        pub best_day: Option<f64>,
        pub lots: Lots,
        /// Positions and pending orders at a time.
        pub open_trades: Option<u32>,
        /// Buying and selling the same symbol at once is forbidden.
        pub no_hedging: bool,
        /// Every new order needs a stop loss. Only written when it is on, for
        /// an older version refuses rules with a field that it does not know.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub require_stop: bool,
        /// No new orders this many minutes before and after important news.
        pub news: Option<u32>,
        /// Nothing may be open at the weekend, and no new orders this many
        /// minutes before.
        pub weekend: Option<u32>,
        pub own: Vec<Own>,
        /// From which part of a limit on to warn, in percent.
        pub warn_at: Option<f64>,
        /// Orders that break a rule are refused, and all new ones once a limit
        /// is broken. Otherwise the rules only tell.
        pub lock: bool,
        /// So much money before a limit it already locks.
        pub early: f64,
        pub unlock: Unlock,
    }
}

impl Amount {
    pub fn money(self, start: f64) -> f64 {
        if self.percent { self.value / 100.0 * start } else { self.value }
    }
}

const MOST_OWN: usize = 20;

impl Profile {
    /// Without a lock nothing happens before a limit is reached.
    pub(crate) fn early(&self) -> f64 {
        if self.lock { self.early } else { 0.0 }
    }

    /// Says what is wrong with it.
    pub fn validate(&self) -> Result<(), &'static str> {
        let good = |v: f64| v.is_finite() && v > 0.0;
        let amount = |a: Amount, most: f64| good(a.value) && (!a.percent || a.value <= most);
        let days = |n: u32| (1..=365).contains(&n);
        let check = |ok: bool, why| if ok { Ok(()) } else { Err(why) };
        check(good(self.start_balance), "the starting balance must be above 0")?;
        check(self.since > 0, "the begin is missing")?;
        check(self.name.chars().count() <= 60, "the name is too long")?;
        check(self.early.is_finite() && self.early >= 0.0, "the distance to the limit makes no sense")?;
        check(self.reset.minutes < 24 * 60, "the reset must be a time of the day")?;
        check(self.daily.is_none_or(|d| amount(d.limit, 100.0)), "the daily limit makes no sense")?;
        check(self.max.is_none_or(|m| amount(m.limit, 100.0)), "the largest drawdown makes no sense")?;
        check(self.target.is_none_or(|a| amount(a, 1000.0)), "the target makes no sense")?;
        check(self.trading_days.is_none_or(days), "the trading days make no sense")?;
        let gain = |d: GainDays| days(d.count) && amount(d.gain, 100.0);
        check(self.gain_days.is_none_or(gain), "the days with a gain make no sense")?;
        check(self.best_day.is_none_or(|p| good(p) && p <= 100.0), "the best day makes no sense")?;
        let l = self.lots;
        check([l.per_order, l.per_symbol, l.total].into_iter().flatten().all(good), "the lots make no sense")?;
        check(self.open_trades.is_none_or(|n| n > 0), "the number of open trades makes no sense")?;
        check([self.news, self.weekend].into_iter().flatten().all(|m| m <= 24 * 60), "the minutes make no sense")?;
        let own = |o: &Own| !o.name.trim().is_empty() && o.name.chars().count() <= 60 && o.text.chars().count() <= 500;
        check(self.own.len() <= MOST_OWN && self.own.iter().all(own), "an own rule makes no sense")?;
        check(self.warn_at.is_none_or(|w| good(w) && w < 100.0), "the warning must be above 0 and below 100 percent")
    }
}
