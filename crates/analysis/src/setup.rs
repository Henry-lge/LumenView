//! Which idea the chart offers and how much speaks for it. All of it rests on
//! closed candles, only `Active` also depends on the current price.

use lumenview_api::{Candle, Side};
use serde::Deserialize;

use crate::build::Units;
use crate::lead::together;
use crate::structure::Found;
use crate::types::*;

/// The limit for the spread in percent of the ATR, unless the user set another one.
pub const SPREAD_LIMIT: f64 = 30.0;

/// How setups are judged. All of it is up to the user, this is what it begins with.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SetupRules {
    pub weights: Weights,
    pub kinds: Kinds,
    /// Below this many of 10 points too little speaks for an idea to name it.
    pub watch: u8,
    pub active: u8,
    /// Sweeps and breaks count for this many candles.
    pub recent: usize,
    /// Zones further away do not matter yet, in average true ranges.
    pub near: f64,
    /// Closer than this, in average true ranges, a single ordinary candle reaches the stop.
    pub least_stop: f64,
    /// Targets at a zone have to be worth this many times the risk.
    pub reward: f64,
    /// The same for a range, where the target is its other side.
    pub range_reward: f64,
    /// A range is played from this part of it at each side, in percent.
    pub edge: f64,
    /// Times the usual volume.
    pub volume: f64,
    pub sessions: Counted,
}

/// How much each check counts against the others. With 0 it is left out.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Weights {
    pub htf_bias: f64,
    pub sweep: f64,
    pub choch: f64,
    pub zone: f64,
    pub volume: f64,
    pub session: f64,
}

/// Which ideas are looked for.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Kinds {
    pub sweep_choch_order_block: bool,
    pub fvg_retest: bool,
    pub range_play: bool,
}

/// The sessions in which the check of the session is met.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Counted {
    pub asia: bool,
    pub london: bool,
    pub new_york: bool,
}

impl Default for SetupRules {
    fn default() -> Self {
        Self {
            weights: Weights::default(),
            kinds: Kinds::default(),
            watch: 4,
            active: 7,
            recent: 60,
            near: 1.0,
            least_stop: 1.0,
            reward: 1.5,
            range_reward: 1.0,
            edge: 25.0,
            volume: 1.2,
            sessions: Counted::default(),
        }
    }
}

impl Default for Weights {
    fn default() -> Self {
        Self { htf_bias: 2.5, sweep: 2.0, choch: 2.0, zone: 2.0, volume: 0.75, session: 0.75 }
    }
}

impl Default for Kinds {
    fn default() -> Self {
        Self { sweep_choch_order_block: true, fvg_retest: true, range_play: true }
    }
}

impl Default for Counted {
    fn default() -> Self {
        Self { asia: false, london: true, new_york: true }
    }
}

impl SetupRules {
    /// Takes what the interface stored under `setup`. If any of it makes no
    /// sense, all of it counts as not set: half of the rules would be other rules.
    pub fn from_saved(saved: Option<&serde_json::Value>) -> Self {
        let own = saved.and_then(|v| v.get("setup")).and_then(|v| Self::deserialize(v).ok());
        own.filter(Self::valid).unwrap_or_default()
    }

    fn valid(&self) -> bool {
        (1..=10).contains(&self.watch)
            && (self.watch..=10).contains(&self.active)
            && (5..=500).contains(&self.recent)
            && self.weights.all().iter().all(|w| (0.0..=10.0).contains(w))
            && self.weights.sum() > 0.0
            && (0.0..=20.0).contains(&self.near)
            && (0.0..=20.0).contains(&self.least_stop)
            && (0.1..=50.0).contains(&self.reward)
            && (0.1..=50.0).contains(&self.range_reward)
            && (1.0..=50.0).contains(&self.edge)
            && (0.1..=20.0).contains(&self.volume)
    }
}

impl Weights {
    fn all(&self) -> [f64; 6] {
        [self.htf_bias, self.sweep, self.choch, self.zone, self.volume, self.session]
    }

    fn sum(&self) -> f64 {
        self.all().iter().sum()
    }

    fn of(&self, c: Check) -> f64 {
        match c {
            Check::HtfBias => self.htf_bias,
            Check::Sweep => self.sweep,
            Check::Choch => self.choch,
            Check::Zone => self.zone,
            Check::Volume => self.volume,
            Check::Session => self.session,
        }
    }
}

impl Counted {
    fn has(self, s: SessionKind) -> bool {
        match s {
            SessionKind::Asia => self.asia,
            SessionKind::London => self.london,
            SessionKind::NewYork => self.new_york,
            SessionKind::Overlap => self.london || self.new_york,
        }
    }
}

pub struct Facts<'a> {
    pub rules: &'a SetupRules,
    /// Closed ones only, of the timeframe on the chart.
    pub candles: &'a [Candle],
    pub ratios: &'a [Option<f64>],
    pub found: &'a Found,
    pub range: Option<&'a Range>,
    pub zones: &'a [Zone],
    pub levels: &'a [Level],
    /// Of the leading timeframes that have one.
    pub leading: &'a [Bias],
    pub clock: bool,
    pub open: &'a [SessionKind],
    pub price: Option<f64>,
    pub spread: f64,
    pub atr: Option<f64>,
    pub units: Units,
    pub reasons: Vec<Reason>,
}

struct Idea {
    kind: Option<SetupKind>,
    score: f64,
    checks: Vec<Checked>,
    plan: Option<Plan>,
    at_entry: bool,
}

pub fn judge(f: Facts) -> Setup {
    let (long, short) = (idea(&f, true), idea(&f, false));
    // At a tie neither side has an advantage, and only what holds for both counts.
    let common = long.checks.iter().zip(&short.checks);
    let common = common.map(|(l, s)| Checked { met: l.met.filter(|_| l.met == s.met), ..*l }).collect();
    let better = match long.score.total_cmp(&short.score) {
        std::cmp::Ordering::Greater => Some((Side::Buy, long)),
        std::cmp::Ordering::Less => Some((Side::Sell, short)),
        std::cmp::Ordering::Equal => None,
    };
    let refused = !f.reasons.is_empty();
    let Some((side, idea)) = better else {
        let state = if refused { SetupState::NoTrade } else { SetupState::None };
        return Setup { state, reasons: f.reasons, side: None, kind: None, score: 0, checks: common, plan: None };
    };
    let score = idea.score.round() as u8;
    let state = if refused {
        SetupState::NoTrade
    } else if idea.kind.is_some() && idea.plan.is_some() && idea.at_entry && score >= f.rules.active {
        SetupState::Active
    } else if score >= f.rules.watch {
        SetupState::Watch
    } else {
        SetupState::None
    };
    let weak = score < f.rules.watch;
    let (kind, plan) = if weak { (None, None) } else { (idea.kind, idea.plan) };
    Setup { state, reasons: f.reasons, side: Some(side), kind, score, checks: idea.checks, plan }
}

fn idea(f: &Facts, up: bool) -> Idea {
    let (wanted, rules) = (Direction::of(up), f.rules);
    let recent = f.candles.len().checked_sub(rules.recent).map_or(i64::MIN, |i| f.candles[i].time);

    let agrees = if up { Bias::Bullish } else { Bias::Bearish };
    let higher = (!f.leading.is_empty()).then(|| together(f.leading) == agrees);

    // A long idea begins where stops below a low were taken.
    let sweeps = f.levels.iter().filter(|l| l.high != up && l.state == LevelState::Swept);
    let sweep = sweeps.filter_map(|l| l.reached).filter(|t| *t >= recent).max();

    let turn = f.found.breaks.iter().rev().map(|b| &b.info).take_while(|b| b.time >= recent);
    let choch = turn.clone().find(|b| b.kind == BreakKind::Choch);
    let last_break = turn.clone().next().filter(|b| b.direction == wanted);
    let turned = choch.filter(|b| b.direction == wanted);

    let near = |kind: Option<ZoneKind>| {
        let (price, atr) = (f.price?, f.atr?);
        let zones = f.zones.iter().filter(|z| z.direction == wanted && kind.is_none_or(|k| k == z.kind));
        let away = |z: &Zone| if up { price - z.top } else { z.bottom - price };
        let inside = |z: &Zone| if up { price >= z.bottom } else { price <= z.top };
        zones.filter(|z| inside(z) && away(z) <= rules.near * atr).max_by_key(|z| z.strength)
    };
    let zone = near(None);

    let at_break = last_break.and_then(|b| f.ratios[f.candles.partition_point(|c| c.time < b.time)]);
    let volume = at_break.or_else(|| f.ratios.last().copied().flatten());
    let session = f.clock.then_some(f.open.iter().any(|s| rules.sessions.has(*s)));

    let total = rules.weights.sum();
    let checks: Vec<Checked> = [
        (Check::HtfBias, higher),
        (Check::Sweep, Some(sweep.is_some())),
        (Check::Choch, Some(turned.is_some())),
        (Check::Zone, f.price.and(f.atr).map(|_| zone.is_some())),
        (Check::Volume, volume.map(|v| v >= rules.volume)),
        (Check::Session, session),
    ]
    .into_iter()
    .filter(|(check, _)| rules.weights.of(*check) > 0.0)
    .map(|(check, met)| Checked { check, met, weight: round(10.0 * rules.weights.of(check) / total, 6) })
    .collect();
    let score = checks.iter().filter(|c| c.met == Some(true)).map(|c| c.weight).sum();

    let trend = if up { StructureState::Bullish } else { StructureState::Bearish };
    let edge = if up { Location::Discount } else { Location::Premium };
    let (block, gap) = (near(Some(ZoneKind::OrderBlock)), near(Some(ZoneKind::FairValueGap)));
    let after = sweep.zip(turned).filter(|(s, b)| b.time >= *s).map(|(s, _)| s);
    let (kind, plan) = if let (true, Some(swept), Some(z)) = (rules.kinds.sweep_choch_order_block, after, block) {
        (Some(SetupKind::SweepChochOrderBlock), from_zone(f, up, z, Some(swept)))
    } else if let (true, Some(z), true) = (rules.kinds.fvg_retest, gap, f.found.state == Some(trend)) {
        (Some(SetupKind::FvgRetest), from_zone(f, up, z, None))
    } else if rules.kinds.range_play
        && f.found.state == Some(StructureState::Ranging)
        && f.range.and_then(|r| r.location) == Some(edge)
    {
        (Some(SetupKind::RangePlay), in_range(f, up))
    } else {
        (None, None)
    };
    let at_entry = match (&plan, f.price, f.atr) {
        (Some(p), Some(price), Some(atr)) => (price - p.entry).abs() <= 0.25 * atr,
        _ => false,
    };
    Idea { kind, score, checks, plan, at_entry }
}

fn from_zone(f: &Facts, up: bool, z: &Zone, swept: Option<i64>) -> Option<Plan> {
    let (price, atr) = (f.price?, f.atr?);
    let entry = if up { price.min(z.top) } else { price.max(z.bottom) };
    let mut stop = if up { z.bottom } else { z.top };
    // Behind the extreme of the sweep, if that lies further out.
    if let Some(from) = swept {
        for c in &f.candles[f.candles.partition_point(|c| c.time < from)..] {
            stop = if up { stop.min(c.low) } else { stop.max(c.high) };
        }
    }
    let cushion = 0.1 * atr + f.spread;
    stop = if up {
        (stop - cushion).min(entry - f.rules.least_stop * atr)
    } else {
        (stop + cushion).max(entry + f.rules.least_stop * atr)
    };
    let ahead = |v: f64| if up { v - entry } else { entry - v };
    let risk = -ahead(stop);
    let mut targets: Vec<f64> =
        f.levels.iter().filter(|l| l.high == up && l.state == LevelState::Open).map(|l| l.price).collect();
    targets.extend(f.range.map(|r| if up { r.high } else { r.low }));
    targets.retain(|t| ahead(*t) >= f.rules.reward * risk);
    let target = targets.into_iter().min_by(|a, b| ahead(*a).total_cmp(&ahead(*b)))?;
    plan(f, entry, stop, target, 0.0)
}

fn in_range(f: &Facts, up: bool) -> Option<Plan> {
    let (price, atr, r) = (f.price?, f.atr?, f.range?);
    let edge = f.rules.edge / 100.0 * (r.high - r.low);
    let entry = if up { price.min(r.low + edge) } else { price.max(r.high - edge) };
    let cushion = 0.25 * atr + f.spread;
    let least = f.rules.least_stop * atr;
    let (stop, target) = if up {
        ((r.low - cushion).min(entry - least), r.high)
    } else {
        ((r.high + cushion).max(entry + least), r.low)
    };
    plan(f, entry, stop, target, f.rules.range_reward)
}

fn plan(f: &Facts, entry: f64, stop: f64, target: f64, least: f64) -> Option<Plan> {
    let u = &f.units;
    let [entry, stop, target] = [entry, stop, target].map(|p| round(p, u.digits));
    let (risk, gain) = (entry - stop, target - entry);
    // Both on the right side, and worth it.
    if risk == 0.0 || gain / risk <= 0.0 || gain / risk < least {
        return None;
    }
    Some(Plan {
        entry,
        stop,
        target,
        stop_distance: u.distance(stop, entry, f.atr),
        target_distance: u.distance(target, entry, f.atr),
        reward: round(gain / risk, 1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_as_stored() {
        let read = |v: serde_json::Value| SetupRules::from_saved(Some(&serde_json::json!({ "setup": v })));
        assert_eq!(SetupRules::from_saved(None), SetupRules::default());
        let own = read(serde_json::json!({ "weights": { "sweep": 0 }, "kinds": { "rangePlay": false }, "active": 9 }));
        assert_eq!((own.weights.sweep, own.weights.choch, own.active, own.watch), (0.0, 2.0, 9, 4));
        assert!(!own.kinds.range_play && own.kinds.fvg_retest);
        let none = serde_json::json!({ "htfBias": 0, "sweep": 0, "choch": 0, "zone": 0, "volume": 0, "session": 0 });
        for bad in [
            serde_json::json!({ "weights": none }),
            serde_json::json!({ "watch": 8 }),
            serde_json::json!({ "weights": { "sweep": -1 } }),
            serde_json::json!({ "recent": 1, "active": 9 }),
            serde_json::json!("x"),
        ] {
            assert_eq!(read(bad), SetupRules::default());
        }
    }
}
