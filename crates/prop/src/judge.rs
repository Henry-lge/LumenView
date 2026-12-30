//! The limits themselves. The account that is logged in, its past and invented
//! futures (Monte Carlo) all go through the same steps here.

use crate::profile::{Base, Follows, Profile, types};

types! {
    /// The rules that lock an account.
    #[derive(Copy, Eq)]
    enum Limit { Daily, Max }
}

/// Follows balance and equity through the days.
#[derive(Debug, Clone, Copy)]
pub struct Judge<'a> {
    profile: &'a Profile,
    /// What today's loss is counted from.
    pub base: f64,
    /// The high that the largest drawdown is counted from.
    pub peak: f64,
}

impl<'a> Judge<'a> {
    /// On the first day, with nothing but the starting balance.
    pub fn new(profile: &'a Profile) -> Self {
        Self { profile, base: profile.start_balance, peak: profile.start_balance }
    }

    /// A reset, with what the account had at this moment.
    pub fn begin_day(&mut self, balance: f64, equity: f64) {
        self.base = match self.profile.daily.map(|d| d.base) {
            Some(Base::Equity) => equity,
            Some(Base::Higher) => balance.max(equity),
            Some(Base::Balance) | None => balance,
        };
        if self.follows() == Follows::DayEnd {
            self.peak = self.peak.max(balance);
        }
    }

    fn follows(&self) -> Follows {
        self.profile.max.map_or(Follows::Nothing, |m| m.follows)
    }

    /// The balance has changed.
    pub fn booked(&mut self, balance: f64) {
        if self.follows() == Follows::Balance {
            self.peak = self.peak.max(balance);
        }
    }

    /// The account had this equity. Tells the limit that it broke, or came as
    /// close to as the user wants to stop.
    pub fn seen(&mut self, equity: f64) -> Option<Limit> {
        let early = self.profile.early();
        let below = |floor: Option<f64>| floor.is_some_and(|f| equity <= f + early);
        let broken =
            if below(self.max_floor()) { Some(Limit::Max) } else { below(self.daily_floor()).then_some(Limit::Daily) };
        if self.follows() == Follows::Equity {
            self.peak = self.peak.max(equity);
        }
        broken
    }

    /// The equity at which the limit of the day is broken.
    pub fn daily_floor(&self) -> Option<f64> {
        let d = self.profile.daily?;
        Some(self.base - d.limit.money(self.profile.start_balance))
    }

    pub fn max_floor(&self) -> Option<f64> {
        let (m, start) = (self.profile.max?, self.profile.start_balance);
        let from = if m.follows == Follows::Nothing { start } else { self.peak };
        let floor = from - m.limit.money(start);
        Some(if m.stops_at_start { floor.min(start) } else { floor })
    }
}
