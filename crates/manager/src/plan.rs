//! What the user wants to happen with a position, and what follows from that
//! at a price. Nothing here sends anything or knows the time.

use lumenview_api::Side;
use lumenview_core::{Contract, Held};
use serde::{Deserialize, Serialize};

/// More would only be hard to survey.
pub const MAX_TARGETS: usize = 5;

/// Moves the stop loss to the opening price. All values are differences of
/// prices, not pips.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BreakEven {
    /// Once the price is this far in profit.
    pub at: Option<f64>,
    /// Once the first target was reached.
    #[serde(default)]
    pub after_target: bool,
    /// How far beyond the opening price, to cover costs.
    #[serde(default)]
    pub plus: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Trail {
    /// Between the market and the stop loss.
    pub distance: f64,
    /// Begins once the price is this far in profit.
    #[serde(default)]
    pub from: f64,
    /// The stop loss only moves by this much or more.
    #[serde(default)]
    pub step: f64,
}

/// A part of the position to be closed at a price.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Goal {
    pub price: f64,
    /// Of the volume that the position had at first.
    pub percent: f64,
}

/// What the user chooses.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rules {
    #[serde(default)]
    pub break_even: Option<BreakEven>,
    #[serde(default)]
    pub trail: Option<Trail>,
    #[serde(default)]
    pub targets: Vec<Goal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "is")]
pub enum Progress {
    Waiting,
    /// Written down before it is sent. It stays until the outcome is certain,
    /// so that no part is ever closed twice.
    Sending {
        /// The volume of the position before.
        before: f64,
        lots: f64,
    },
    Done {
        lots: f64,
    },
    /// The part or the rest would have been smaller than the broker allows.
    Skipped,
}

/// Why nothing happens until the user has looked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "why")]
pub enum Paused {
    /// Nobody knows whether a part was closed.
    Unclear,
    /// The server or the program refused several times.
    Refused { retcode: Option<u32> },
    /// Somebody else moved the stop loss.
    Changed,
    /// The server does not tell the stops. Ends by itself once it does.
    UnknownStops,
    /// The position is gone right after a part of it was closed. The rest may
    /// have got another ticket.
    Lost,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Of a position, or of the pending order that will become one.
    pub ticket: String,
    pub symbol: String,
    pub rules: Rules,
    /// One for each target.
    pub progress: Vec<Progress>,
    /// `None` while the order waits.
    pub volume: Option<f64>,
    /// The stop loss that nobody but this plan has changed since.
    pub stop: Option<f64>,
    pub paused: Option<Paused>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// To this price, closer to the market than before.
    Stop(f64),
    /// Of this target. `None` closes everything that is left.
    Close {
        target: usize,
        lots: Option<f64>,
    },
    Skip {
        target: usize,
    },
}

/// The smallest difference that counts, far below any price step.
const TINY: f64 = 1e-9;

fn way(side: Side) -> f64 {
    if side == Side::Buy { 1.0 } else { -1.0 }
}

/// The lots of a share, `None` if the broker does not allow the part or what
/// is left. `Some(None)` means all of it.
#[allow(clippy::option_option)]
pub fn part(volume: f64, now: f64, percent: f64, c: &Contract) -> Option<Option<f64>> {
    let (min, step) = (c.volume_min?, c.volume_step?);
    let lots = ((volume * percent / 100.0 / step) + 1e-6).floor() * step;
    let lots = (lots * 1e8).round() / 1e8;
    if lots < min - TINY {
        return None;
    }
    if lots >= now - TINY {
        return Some(None);
    }
    (now - lots >= min - TINY).then_some(Some(lots))
}

/// A price on the grid of the broker, never closer to the market than asked.
fn to_tick(price: f64, side: Side, tick: f64) -> f64 {
    let steps = price / tick;
    let steps = if side == Side::Buy { (steps + 1e-6).floor() } else { (steps - 1e-6).ceil() };
    // Ticks like 0.00001 are not exact in binary.
    (steps * tick * 1e10).round() / 1e10
}

impl Rules {
    pub fn is_empty(&self) -> bool {
        self.break_even.is_none() && self.trail.is_none() && self.targets.is_empty()
    }

    /// Whether the numbers make sense for a position that opened at `open`.
    /// `now` is where it could be closed right now: a target that is reached
    /// already would close at once, which nobody means.
    pub fn check(
        &self,
        side: Side,
        open: f64,
        now: Option<f64>,
        volume: f64,
        c: &Contract,
    ) -> Result<(), &'static str> {
        let size = |v: f64| v.is_finite() && v >= 0.0;
        if self.is_empty() {
            return Err("there is nothing to do");
        }
        if let Some(b) = &self.break_even {
            if b.at.is_none() && !b.after_target {
                return Err("the break-even needs a moment");
            }
            if b.after_target && self.targets.is_empty() {
                return Err("the break-even waits for a target, but there is none");
            }
            if !size(b.plus) || b.at.is_some_and(|at| !size(at) || at <= b.plus) {
                return Err("the break-even must begin farther away than the stop loss is moved to");
            }
        }
        if let Some(t) = &self.trail
            && (!size(t.distance)
                || !size(t.from)
                || !size(t.step)
                || t.distance <= 0.0
                || t.distance < c.stops_distance)
        {
            return Err("the distance of the trailing stop is too small");
        }
        if self.targets.len() > MAX_TARGETS {
            return Err("too many targets");
        }
        let mut last = now.map_or(open, |now| if (now - open) * way(side) > 0.0 { now } else { open });
        let (mut left, mut percent) = (volume, 0.0);
        for t in &self.targets {
            if !t.price.is_finite() || (t.price - last) * way(side) <= 0.0 {
                return Err("each target must be farther in profit than the one before, and than the market");
            }
            if !t.percent.is_finite() || t.percent <= 0.0 {
                return Err("each target needs a share");
            }
            percent += t.percent;
            let lots = part(volume, left, t.percent, c).ok_or("a part or the rest would be too small")?;
            left -= lots.unwrap_or(left);
            last = t.price;
        }
        if percent > 100.0 + 1e-6 {
            return Err("the shares are more than the position");
        }
        Ok(())
    }
}

impl Plan {
    /// What to do at these prices. The stop loss only ever gets closer.
    pub fn next(&self, held: &Held, bid: f64, ask: f64, c: &Contract) -> Option<Step> {
        // Every change sends stop loss and take profit again.
        if self.paused.is_some() || held.unknown.sl || held.unknown.tp {
            return None;
        }
        if self.progress.iter().any(|p| matches!(p, Progress::Sending { .. })) {
            return None;
        }
        let p = &held.position;
        let way = way(p.side);
        // Where the position can be closed. Its stops trigger there, too.
        let now = if p.side == Side::Buy { bid } else { ask };
        if !now.is_finite() || now <= 0.0 {
            return None;
        }
        for (target, (goal, progress)) in self.rules.targets.iter().zip(&self.progress).enumerate() {
            if *progress == Progress::Waiting && (now - goal.price) * way >= -TINY {
                let part = part(self.volume.unwrap_or(p.volume), p.volume, goal.percent, c);
                return Some(part.map_or(Step::Skip { target }, |lots| Step::Close { target, lots }));
            }
        }
        let (tick, profit) = (c.tick_size.filter(|t| *t > 0.0)?, (now - p.open_price) * way);
        // How much better than the present stop loss a new one is.
        let gain = |to: f64| p.sl.map_or(f64::INFINITY, |sl| (to - sl) * way);
        let mut best: Option<f64> = None;
        let mut offer = |price: f64, least: f64| {
            let to = to_tick(price, p.side, tick);
            let allowed = to > 0.0 && (now - to) * way >= c.stops_distance.max(tick) - TINY;
            if allowed && gain(to) >= least.max(tick) - TINY && best.is_none_or(|b| (to - b) * way > 0.0) {
                best = Some(to);
            }
        };
        if let Some(b) = &self.rules.break_even {
            let reached = b.after_target && matches!(self.progress.first(), Some(Progress::Done { .. }));
            if reached || b.at.is_some_and(|at| profit >= at - TINY) {
                offer(p.open_price + b.plus * way, 0.0);
            }
        }
        if let Some(t) = self.rules.trail.as_ref().filter(|t| profit >= t.from - TINY) {
            offer(now - t.distance * way, t.step);
        }
        best.map(Step::Stop)
    }

    /// Whether it still waits for something.
    pub fn is_done(&self) -> bool {
        let targets = self.progress.iter().all(|p| matches!(p, Progress::Done { .. } | Progress::Skipped));
        targets && self.rules.trail.is_none() && self.rules.break_even.is_none()
    }
}

#[cfg(test)]
mod tests {
    use lumenview_api::Position;
    use lumenview_core::Unknown;

    use super::*;

    fn contract() -> Contract {
        Contract {
            tick_size: Some(0.00001),
            volume_min: Some(0.01),
            volume_max: Some(10.0),
            volume_step: Some(0.01),
            unit_value: None,
            contract_size: None,
            leverage: None,
            stops_distance: 0.0001,
            can_buy: true,
            can_sell: true,
        }
    }

    fn held(side: Side, volume: f64, sl: Option<f64>) -> Held {
        let position = Position {
            ticket: "1".into(),
            symbol: "EURUSD".into(),
            side,
            volume,
            open_price: 1.1,
            open_time: 0,
            sl,
            tp: None,
            profit: None,
            swap: None,
            magic: None,
            comment: None,
        };
        Held { position, unit_value: None, unknown: Unknown::default() }
    }

    fn plan(rules: Rules) -> Plan {
        Plan {
            ticket: "1".into(),
            symbol: "EURUSD".into(),
            progress: vec![Progress::Waiting; rules.targets.len()],
            rules,
            volume: Some(0.1),
            stop: None,
            paused: None,
        }
    }

    fn trail(distance: f64, from: f64, step: f64) -> Plan {
        plan(Rules { trail: Some(Trail { distance, from, step }), ..Rules::default() })
    }

    #[test]
    fn a_trailing_stop_only_gets_closer() {
        let c = contract();
        let p = trail(0.001, 0.0005, 0.0002);
        let at = |sl, bid| p.next(&held(Side::Buy, 0.1, sl), bid, bid + 0.0001, &c);
        assert_eq!(at(Some(1.09), 1.1004), None, "not yet begun");
        assert_eq!(at(Some(1.09), 1.1005), Some(Step::Stop(1.0995)));
        assert_eq!(at(None, 1.1005), Some(Step::Stop(1.0995)));
        assert_eq!(at(Some(1.0995), 1.1006), None, "less than a step");
        assert_eq!(at(Some(1.0995), 1.1007), Some(Step::Stop(1.0997)));
        assert_eq!(at(Some(1.0997), 1.1005), None, "never back");
        // What the user has set closer stays.
        assert_eq!(at(Some(1.1004), 1.1007), None);
        // A sale is closed at the ask.
        let at = |sl, ask: f64| p.next(&held(Side::Sell, 0.1, sl), ask - 0.0001, ask, &c);
        assert_eq!(at(Some(1.11), 1.0995), Some(Step::Stop(1.1005)));
        assert_eq!(at(Some(1.1005), 1.0999), None);
        assert_eq!(at(Some(1.1005), 1.0993), Some(Step::Stop(1.1003)));
    }

    #[test]
    fn break_even_waits_for_its_moment() {
        let c = contract();
        let own = |at, after_target, targets: Vec<Goal>| {
            plan(Rules { break_even: Some(BreakEven { at, after_target, plus: 0.0001 }), targets, ..Rules::default() })
        };
        let p = own(Some(0.002), false, vec![]);
        let at = |p: &Plan, sl, bid| p.next(&held(Side::Buy, 0.1, sl), bid, bid, &c);
        assert_eq!(at(&p, Some(1.09), 1.1019), None);
        assert_eq!(at(&p, Some(1.09), 1.102), Some(Step::Stop(1.1001)));
        assert_eq!(at(&p, Some(1.1001), 1.105), None);
        assert_eq!(at(&p, Some(1.103), 1.105), None);
        let mut p = own(None, true, vec![Goal { price: 1.103, percent: 50.0 }]);
        assert_eq!(at(&p, None, 1.1029), None);
        p.progress[0] = Progress::Done { lots: 0.05 };
        assert_eq!(at(&p, None, 1.102), Some(Step::Stop(1.1001)));
        // The broker would refuse it so close to the market.
        assert_eq!(at(&p, None, 1.10015), None);
    }

    #[test]
    fn parts_are_closed_once_and_in_steps() {
        let c = contract();
        let goals = vec![Goal { price: 1.101, percent: 33.0 }, Goal { price: 1.102, percent: 67.0 }];
        let mut p = plan(Rules { targets: goals, ..Rules::default() });
        let at = |p: &Plan, volume, bid| p.next(&held(Side::Buy, volume, None), bid, bid, &c);
        assert_eq!(at(&p, 0.1, 1.1009), None);
        assert_eq!(at(&p, 0.1, 1.103), Some(Step::Close { target: 0, lots: Some(0.03) }));
        p.progress[0] = Progress::Sending { before: 0.1, lots: 0.03 };
        assert_eq!(at(&p, 0.1, 1.103), None);
        p.progress[0] = Progress::Done { lots: 0.03 };
        assert_eq!(at(&p, 0.07, 1.103), Some(Step::Close { target: 1, lots: Some(0.06) }));
        // The user has closed some of it meanwhile.
        assert_eq!(at(&p, 0.05, 1.103), Some(Step::Close { target: 1, lots: None }));
        assert_eq!(part(0.1, 0.1, 9.0, &c), None);
        assert_eq!(part(0.1, 0.1, 95.0, &c), Some(Some(0.09)));
        assert_eq!(part(0.1, 0.1, 95.0, &Contract { volume_min: Some(0.02), ..c }), None);
    }

    #[test]
    fn nothing_happens_without_certainty() {
        let c = contract();
        let p = trail(0.001, 0.0, 0.0);
        let mut h = held(Side::Buy, 0.1, None);
        h.unknown.tp = true;
        assert_eq!(p.next(&h, 1.2, 1.2, &c), None);
        let h = held(Side::Buy, 0.1, None);
        assert!(p.next(&h, 1.2, 1.2, &c).is_some());
        assert_eq!(p.next(&h, 0.0, 0.0, &c), None);
        assert_eq!(p.next(&h, 1.2, 1.2, &Contract { tick_size: None, ..c.clone() }), None);
        assert_eq!(Plan { paused: Some(Paused::Unclear), ..p }.next(&h, 1.2, 1.2, &c), None);
    }

    #[test]
    fn senseless_rules_are_refused() {
        let c = contract();
        let check = |r: Rules| r.check(Side::Buy, 1.1, Some(1.101), 0.1, &c).is_ok();
        let goals = |all: &[(f64, f64)]| Rules {
            targets: all.iter().map(|(price, percent)| Goal { price: *price, percent: *percent }).collect(),
            ..Rules::default()
        };
        assert!(!check(Rules::default()));
        assert!(check(goals(&[(1.102, 50.0), (1.103, 50.0)])));
        assert!(!check(goals(&[(1.1005, 50.0)])), "reached already");
        assert!(!check(goals(&[(1.103, 50.0), (1.102, 50.0)])));
        assert!(!check(goals(&[(1.102, 60.0), (1.103, 50.0)])));
        assert!(!check(goals(&[(1.102, 5.0)])) && !check(goals(&[(f64::NAN, 50.0)])));
        let trail = |distance| Rules { trail: Some(Trail { distance, from: 0.0, step: 0.0 }), ..Rules::default() };
        assert!(check(trail(0.0001)) && !check(trail(0.00005)) && !check(trail(f64::INFINITY)));
        let even = |at, after_target, plus| Rules {
            break_even: Some(BreakEven { at, after_target, plus }),
            ..Rules::default()
        };
        assert!(check(even(Some(0.001), false, 0.0001)));
        assert!(
            !check(even(None, false, 0.0)) && !check(even(None, true, 0.0)) && !check(even(Some(0.001), false, 0.001))
        );
    }
}
