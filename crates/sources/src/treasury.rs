//! The yield of ten-year US government bonds, once a day by the US Treasury.
//!
//! It is the par yield curve of the end of the day, not a price of the market.

use serde::{Deserialize, Serialize};

use crate::time::{millis, year};
use crate::{DAY, Failure, Figure, Id, Published, get, now};

pub(crate) const ADDRESS: &str = "https://home.treasury.gov/resource-center/data-chart-center/interest-rates/pages/xml";
/// Years to read the first time, one request each.
const YEARS: i64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Yield {
    /// The day it is about, in Unix milliseconds.
    pub as_of: i64,
    pub published: Published,
    /// Percent a year for ten years.
    pub ten_years: f64,
}

impl Figure for Yield {
    const ID: Id = Id::Treasury;
    const FILE: &'static str = "treasury.json";
    const ORIGIN: &'static str = "U.S. Department of the Treasury";
    const PAGE: &'static str = "https://home.treasury.gov/resource-center/data-chart-center/interest-rates/TextView?type=daily_treasury_yield_curve";

    fn as_of(&self) -> i64 {
        self.as_of
    }
    fn published(&self) -> Published {
        self.published
    }
    fn set_published(&mut self, published: Published) {
        self.published = published;
    }
    fn is_same(&self, other: &Self) -> bool {
        self.as_of == other.as_of
    }

    fn fetch(address: &str, known: &[Self]) -> Result<Vec<Self>, Failure> {
        let this = year(now());
        let first = known.last().map_or(this - YEARS + 1, |y| year(y.as_of));
        let mut all = Vec::new();
        for y in first..=this {
            let y = y.to_string();
            let query = [("data", "daily_treasury_yield_curve"), ("field_tdr_date_value", y.as_str())];
            let raw = get(address, &query)?;
            let text = String::from_utf8(raw).map_err(|_| Failure::Unreadable)?;
            // In the first days of a year there is none yet, but it is still this feed.
            if !text.contains("DailyTreasuryYieldCurveRateData") {
                return Err(Failure::Unreadable);
            }
            all.extend(yields(&text));
        }
        if all.is_empty() { Err(Failure::Unreadable) } else { Ok(all) }
    }
}

/// The text of the first element with this name. The feed is flat and has
/// neither comments nor CDATA, so it needs no whole XML parser.
fn element<'a>(entry: &'a str, name: &str) -> Option<&'a str> {
    let begin = entry
        .match_indices(name)
        .find(|(at, _)| entry[..*at].ends_with('<') && entry[at + name.len()..].starts_with(['>', ' ']))?;
    let rest = &entry[begin.0..];
    let rest = &rest[rest.find('>')? + 1..];
    Some(rest[..rest.find('<')?].trim())
}

fn yields(feed: &str) -> impl Iterator<Item = Yield> {
    feed.split("<entry>").skip(1).filter_map(|entry| {
        let as_of = millis(element(entry, "d:NEW_DATE")?)?;
        // Empty on days without one. That is not 0.
        let ten_years: f64 = element(entry, "d:BC_10YEAR")?.parse().ok()?;
        // It changes when the source rebuilds old entries, so only the time of the same day tells something.
        let updated = element(entry, "updated").and_then(millis).filter(|t| (as_of..as_of + DAY).contains(t));
        let published = Published { at: updated.unwrap_or(as_of + DAY), certain: updated.is_some() };
        (ten_years.is_finite() && (-5.0..50.0).contains(&ten_years)).then_some(Yield { as_of, published, ten_years })
    })
}
