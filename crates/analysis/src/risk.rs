//! The user's own rules, only shown. What an AI may do is up to the guard.

use lumenview_api::{AccountInfo, Deal};
use lumenview_prop::{Profile, Status};
use serde::{Deserialize, Serialize};

use crate::reading::Reading;
use crate::setup::SetupRules;
use crate::types::{LotsProblem, Plan, Risk, round};

/// What one symbol's lots are worth, from the broker's contract.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contract {
    /// What one lot earns if the price moves by 1, in the account's currency.
    pub unit_value: Option<f64>,
    pub volume_min: Option<f64>,
    pub volume_max: Option<f64>,
    pub volume_step: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub value: f64,
    /// Percent of the starting balance, otherwise money.
    pub percent: bool,
}

/// The rules of an account and how it stands, `None` if that is not known.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountRules {
    pub profile: Profile,
    pub status: Option<Status>,
}

/// Nothing is set until the user does it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RiskSettings {
    /// Of the equity, for one trade.
    pub percent: Option<f64>,
    /// Counted from the balance at midnight on the broker's clock.
    pub daily: Option<Limit>,
    /// Counted from the starting balance, does not move up with profits.
    pub max: Option<Limit>,
    pub start_balance: Option<f64>,
    /// The spread from which on trading makes no sense, in percent of the ATR.
    pub spread_limit: Option<f64>,
    /// Instead of `daily`, `max` and `start_balance`, if the account has rules.
    #[serde(skip)]
    pub rules: Option<AccountRules>,
    /// How setups are judged. Stored beside `risk`, not in it.
    #[serde(skip)]
    pub setup: SetupRules,
    /// What counts as a swing, a zone and so on. Stored beside `risk` as well.
    #[serde(skip)]
    pub reading: Reading,
}

impl RiskSettings {
    /// Takes what the interface stored under `risk`. What makes no sense
    /// counts as not set.
    pub fn from_saved(saved: Option<&serde_json::Value>) -> Self {
        let mut s: Self = saved.and_then(|v| v.get("risk")).and_then(|v| Self::deserialize(v).ok()).unwrap_or_default();
        let good = |v: &f64| v.is_finite() && *v > 0.0;
        let limit = |l: &Limit| good(&l.value) && (!l.percent || l.value <= 100.0);
        s.percent = s.percent.filter(|p| good(p) && *p <= 100.0);
        s.daily = s.daily.filter(limit);
        s.max = s.max.filter(limit);
        s.start_balance = s.start_balance.filter(good);
        s.spread_limit = s.spread_limit.filter(|p| good(p) && *p <= 100.0);
        s.setup = SetupRules::from_saved(saved);
        s.reading = Reading::from_saved(saved);
        s
    }
}

/// `deals`: those since midnight, `None` if they are not known.
pub fn assess(
    settings: &RiskSettings,
    account: Option<&AccountInfo>,
    deals: Option<&[Deal]>,
    contract: Option<&Contract>,
    plan: Option<&Plan>,
) -> Risk {
    let equity = account.and_then(|a| a.equity);
    let amount = |l: Limit, base: Option<f64>| if l.percent { Some(l.value / 100.0 * base?) } else { Some(l.value) };
    let midnight = account
        .and_then(|a| a.balance)
        .zip(deals)
        .map(|(balance, deals)| balance - deals.iter().map(|d| d.profit + d.commission + d.swap).sum::<f64>());
    let daily_limit = settings.daily.and_then(|l| amount(l, settings.start_balance.or(midnight)));
    let max_limit = settings.max.and_then(|l| amount(l, settings.start_balance));
    let left = |limit: Option<f64>, from: Option<f64>| Some(round((limit? - (from? - equity?)).max(0.0), 2));
    let daily_left = left(daily_limit, midnight);
    let max_left = left(max_limit, settings.start_balance);
    let lots = lots(settings.percent, equity, contract, plan);
    let money = lots.as_ref().ok().and_then(|lots| {
        let plan = plan?;
        Some(round((plan.entry - plan.stop).abs() * contract?.unit_value? * lots, 2))
    });
    let risk = Risk {
        currency: account.map_or_else(String::new, |a| a.currency.clone()),
        percent: settings.percent,
        money,
        lots: lots.as_ref().ok().copied(),
        lots_problem: lots.err(),
        daily_left,
        daily_set: settings.daily.is_some(),
        daily_limit: daily_limit.map(|l| round(l, 2)),
        daily_from: midnight.filter(|_| settings.daily.is_some()).map(|m| round(m, 2)),
        max_left,
        max_set: settings.max.is_some(),
        max_limit: max_limit.map(|l| round(l, 2)),
    };
    let Some(AccountRules { profile, status }) = &settings.rules else { return risk };
    let (daily, max) = status.as_ref().map_or((None, None), |s| (s.daily.as_ref(), s.max.as_ref()));
    let left = |l: Option<f64>| l.map(|l| round(l.max(0.0), 2));
    Risk {
        daily_left: left(daily.and_then(|l| l.left)),
        daily_set: profile.daily.is_some(),
        daily_limit: daily.map(|l| round(l.limit, 2)),
        daily_from: daily.map(|l| round(l.from, 2)),
        max_left: left(max.and_then(|l| l.left)),
        max_set: profile.max.is_some(),
        max_limit: max.map(|l| round(l.limit, 2)),
        ..risk
    }
}

/// Rounded down, so that it never risks more than wanted.
fn lots(
    percent: Option<f64>,
    equity: Option<f64>,
    contract: Option<&Contract>,
    plan: Option<&Plan>,
) -> Result<f64, LotsProblem> {
    let (percent, plan) = percent.zip(plan).ok_or(LotsProblem::Missing)?;
    let known = |v: Option<f64>| v.filter(|v| v.is_finite() && *v > 0.0).ok_or(LotsProblem::NotComputable);
    let c = contract.ok_or(LotsProblem::NotComputable)?;
    let (unit, min, max, step) =
        (known(c.unit_value)?, known(c.volume_min)?, known(c.volume_max)?, known(c.volume_step)?);
    let wanted = known(equity)? * percent / 100.0 / ((plan.entry - plan.stop).abs() * unit);
    if !wanted.is_finite() {
        return Err(LotsProblem::NotComputable);
    }
    let lots = round((wanted.min(max) / step + 1e-6).floor() * step, 8);
    if lots + 1e-9 < min { Err(LotsProblem::TooSmall) } else { Ok(lots) }
}

#[cfg(test)]
mod tests {
    use lumenview_api::{DealEntry, Side};
    use serde_json::json;

    use super::*;
    use crate::types::Distance;

    fn account(balance: f64, equity: f64) -> AccountInfo {
        AccountInfo {
            account_id: "a".into(),
            server: "s".into(),
            is_demo: Some(true),
            simulation: true,
            margin_mode: None,
            currency: "EUR".into(),
            leverage: 30,
            balance: Some(balance),
            credit: Some(0.0),
            equity: Some(equity),
            margin: None,
            free_margin: None,
            server_utc_offset_minutes: Some(120),
        }
    }

    fn lost(profit: f64) -> Deal {
        Deal {
            ticket: "1".into(),
            order: "1".into(),
            position: "1".into(),
            symbol: "EURUSD".into(),
            side: Side::Sell,
            entry: DealEntry::Out,
            volume: 1.0,
            price: 1.0,
            profit,
            commission: -1.0,
            swap: 0.0,
            time: 0,
            magic: None,
            comment: None,
        }
    }

    fn plan() -> Plan {
        let d = Distance { pips: 20.0, atr: None };
        Plan { entry: 1.1, stop: 1.098, target: 1.104, stop_distance: d, target_distance: d, reward: 2.0 }
    }

    fn contract() -> Contract {
        Contract { unit_value: Some(90_000.0), volume_min: Some(0.01), volume_max: Some(50.0), volume_step: Some(0.01) }
    }

    #[test]
    fn volume_never_risks_more() {
        let s = RiskSettings { percent: Some(1.0), ..Default::default() };
        let a = account(10_000.0, 10_000.0);
        let r = assess(&s, Some(&a), None, Some(&contract()), Some(&plan()));
        // 100 / (0.002 * 90000) = 0.555
        assert_eq!((r.lots, r.money, r.lots_problem), (Some(0.55), Some(99.0), None));
        let problem =
            |a: &AccountInfo, c: Option<&Contract>, p: Option<&Plan>| assess(&s, Some(a), None, c, p).lots_problem;
        assert_eq!(problem(&a, Some(&contract()), None), Some(LotsProblem::Missing));
        assert_eq!(problem(&a, None, Some(&plan())), Some(LotsProblem::NotComputable));
        let unknown = Contract { unit_value: None, ..contract() };
        assert_eq!(problem(&a, Some(&unknown), Some(&plan())), Some(LotsProblem::NotComputable));
        assert_eq!(problem(&account(100.0, 100.0), Some(&contract()), Some(&plan())), Some(LotsProblem::TooSmall));
    }

    #[test]
    fn what_the_limits_leave() {
        let s = RiskSettings {
            daily: Some(Limit { value: 5.0, percent: true }),
            max: Some(Limit { value: 1000.0, percent: false }),
            start_balance: Some(10_000.0),
            ..Default::default()
        };
        // Began the day with 9800, lost 201 and 100 more are open.
        let a = account(9599.0, 9499.0);
        let r = assess(&s, Some(&a), Some(&[lost(-200.0)]), None, None);
        assert_eq!((r.daily_left, r.max_left), (Some(199.0), Some(499.0)));
        assert_eq!((r.daily_limit, r.max_limit, r.daily_from), (Some(500.0), Some(1000.0), Some(9800.0)));
        let r = assess(&s, Some(&a), None, None, None);
        assert_eq!((r.daily_left, r.daily_set), (None, true), "without the deals it is unknown");
        let r = assess(&RiskSettings { start_balance: None, ..s }, Some(&a), Some(&[]), None, None);
        assert_eq!((r.max_left, r.max_set), (None, true));
    }

    #[test]
    fn odd_settings_count_as_missing() {
        let read = |v| RiskSettings::from_saved(Some(&v));
        assert_eq!(read(json!({"risk": {"percent": -1, "daily": {"value": 5, "percent": true}}})).percent, None);
        assert_eq!(read(json!({"risk": {"percent": 0.5}})).percent, Some(0.5));
        assert_eq!(read(json!({"risk": {"spreadLimit": 0}})).spread_limit, None);
        assert_eq!(read(json!({"risk": {"spreadLimit": 45}})).spread_limit, Some(45.0));
        assert_eq!(read(json!({"risk": "x"})), RiskSettings::default());
        assert_eq!(RiskSettings::from_saved(None), RiskSettings::default());
    }
}
