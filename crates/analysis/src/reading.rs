//! From what size on something in the candles counts: swings, zones, levels and
//! the volume profile. One set for charts, setups, studies, the log and the
//! screener, so that all of them speak of the same swings and zones.

use serde::Deserialize;

use crate::hours::Hours;
use crate::lead::Lead;

/// All of it is up to the user, this is what it begins with.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Reading {
    /// Candles on each side that a swing has to exceed. It is known only after them.
    pub wing: usize,
    /// After so many candles without a break, swings decide whether the trend goes on.
    pub quiet: usize,
    /// How much of the range around its middle is neither premium nor discount, in percent.
    pub middle: f64,
    /// Order blocks and gaps in the chart, at most so many of each.
    pub zones: usize,
    /// Smaller gaps are noise, in average true ranges.
    pub gap: f64,
    /// Swings this close to each other count as equal, in average true ranges.
    pub equal: f64,
    /// A sweep has to close back within so many candles, and as many closes beyond break a level.
    pub back: usize,
    /// Single swings among the levels, on each side.
    pub swings: usize,
    /// The part of the volume between VAL and VAH, in percent.
    pub area: f64,
    /// Rows of a volume profile.
    pub rows: usize,
    /// Times the usual volume.
    pub spike: f64,
    /// Candles of the average (EMA) that tells the trend, also the short one in the chart.
    pub average: usize,
    /// How far it has to move in ten candles to be no longer flat, in average true ranges.
    pub steep: f64,
    /// Candles of the long average, in the chart and the screener.
    pub slow: usize,
    /// Candles of the RSI in divergences and the screener.
    pub rsi: usize,
    /// The zone of the optimal trade entry, in percent of the last move that is taken back.
    pub ote_from: f64,
    pub ote_middle: f64,
    pub ote_to: f64,
    /// Absorption: at least so many times the usual ticks.
    pub effort: f64,
    /// And at most this range, in average true ranges.
    pub result: f64,
    /// Bubbles are the busiest places, this many percent of all.
    pub busy: f64,
    /// Divergence of the volume: at the second high or low at most this many percent of that at the first.
    pub fade: f64,
    /// Divergence of the RSI: at least so many points.
    pub points: f64,
    /// A valley of a volume profile has less than this many percent of the lower one of the peaks around it.
    pub valley: f64,
    /// Imbalance in a footprint: one side has at least so many times the ticks of the other,
    pub outweigh: f64,
    /// and at least so many.
    pub outweigh_from: u32,
    /// Stored beside the others, under a name of its own.
    #[serde(skip)]
    pub hours: Hours,
    /// Like the hours.
    #[serde(skip)]
    pub lead: Lead,
}

impl Default for Reading {
    fn default() -> Self {
        Self::USUAL
    }
}

impl Reading {
    pub const USUAL: Self = Self {
        wing: 3,
        quiet: 30,
        middle: 10.0,
        zones: 5,
        gap: 0.15,
        equal: 0.1,
        back: 3,
        swings: 4,
        area: 70.0,
        rows: 60,
        spike: 2.5,
        average: 50,
        steep: 0.25,
        slow: 200,
        rsi: 14,
        ote_from: 62.0,
        ote_middle: 70.5,
        ote_to: 79.0,
        effort: 2.0,
        result: 0.8,
        busy: 10.0,
        fade: 80.0,
        points: 2.0,
        valley: 40.0,
        outweigh: 3.0,
        outweigh_from: 10,
        hours: Hours::USUAL,
        lead: Lead::USUAL,
    };

    /// Takes what the interface stored under `reading`. If any of it makes no
    /// sense, all of it counts as not set, like the rules of the setup. The hours
    /// and the leading timeframes stand on their own.
    pub fn from_saved(saved: Option<&serde_json::Value>) -> Self {
        let own = saved.and_then(|v| v.get("reading")).and_then(|v| Self::deserialize(v).ok());
        let read = own.filter(Self::valid).unwrap_or_default();
        Self { hours: Hours::from_saved(saved), lead: Lead::from_saved(saved), ..read }
    }

    fn valid(&self) -> bool {
        (1..=50).contains(&self.wing)
            && (5..=500).contains(&self.quiet)
            && (0.0..=90.0).contains(&self.middle)
            && (1..=50).contains(&self.zones)
            && (0.0..=10.0).contains(&self.gap)
            && (0.0..=5.0).contains(&self.equal)
            && (1..=50).contains(&self.back)
            && self.swings <= 50
            && (10.0..=99.0).contains(&self.area)
            && (10..=300).contains(&self.rows)
            && (1.0..=50.0).contains(&self.spike)
            && (5..=200).contains(&self.average)
            && (0.0..=5.0).contains(&self.steep)
            && (10..=250).contains(&self.slow)
            && (2..=100).contains(&self.rsi)
            && 1.0 <= self.ote_from
            && self.ote_from < self.ote_middle
            && self.ote_middle < self.ote_to
            && self.ote_to <= 99.0
            && (1.0..=50.0).contains(&self.effort)
            && (0.1..=10.0).contains(&self.result)
            && (1.0..=100.0).contains(&self.busy)
            && (1.0..=100.0).contains(&self.fade)
            && (0.0..=50.0).contains(&self.points)
            && (1.0..=100.0).contains(&self.valley)
            && (1.0..=50.0).contains(&self.outweigh)
            && (1..=10_000).contains(&self.outweigh_from)
    }
}
