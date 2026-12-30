//! Commitments of Traders: who holds how many futures, by the CFTC.
//!
//! The older of its reports, without options. It has the same three groups for
//! currencies, metals, oil and indices.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::time::millis;
use crate::{DAY, Failure, Figure, Id, Published, get};

pub(crate) const ADDRESS: &str = "https://publicreporting.cftc.gov/resource/6dca-aqww.json";
/// Reports this old are kept from the beginning.
const SINCE: &str = "2010-01-01";
/// Newer ones are asked for again, they can be corrected.
const AGAIN: i64 = 60 * DAY;
/// So much later at most the source itself noted when it was published.
/// What was loaded into its database long after says nothing about that.
const TOLD: i64 = 60 * DAY;
const MOST: &str = "50000";

/// A future.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Market {
    /// The currency or thing that it is about: EUR, XAU, US500.
    pub id: &'static str,
    /// By the CFTC.
    pub code: &'static str,
    /// As the CFTC calls it.
    pub name: &'static str,
}

const fn market(id: &'static str, code: &'static str, name: &'static str) -> Market {
    Market { id, code, name }
}

/// All against the US dollar.
pub const MARKETS: [Market; 17] = [
    market("EUR", "099741", "EURO FX"),
    market("GBP", "096742", "BRITISH POUND"),
    market("JPY", "097741", "JAPANESE YEN"),
    market("CHF", "092741", "SWISS FRANC"),
    market("CAD", "090741", "CANADIAN DOLLAR"),
    market("AUD", "232741", "AUSTRALIAN DOLLAR"),
    market("NZD", "112741", "NZ DOLLAR"),
    market("MXN", "095741", "MEXICAN PESO"),
    market("USD", "098662", "USD INDEX"),
    market("XAU", "088691", "GOLD"),
    market("XAG", "084691", "SILVER"),
    market("OIL", "067651", "WTI-PHYSICAL"),
    market("US500", "13874A", "E-MINI S&P 500"),
    market("NAS100", "209742", "NASDAQ MINI"),
    market("US30", "124603", "DJIA x $5"),
    market("US2000", "239742", "RUSSELL E-MINI"),
    market("BTC", "133741", "BITCOIN"),
];

/// The futures behind a symbol: one for EURUSD, both sides for EURGBP, none if
/// it is not clear. Endings such as `EURUSD.a` do not matter.
pub fn markets_of(symbol: &str) -> Vec<&'static Market> {
    let symbol = symbol.to_uppercase();
    let base = symbol.split(['.', '_', '-', '#']).find(|s| !s.is_empty()).unwrap_or_default();
    let of = |id: &str| MARKETS.iter().find(|m| m.id == id && m.id != "USD");
    if let Some(m) = of(base).filter(|m| m.id.starts_with("US") || m.id.starts_with("NAS")) {
        return vec![m];
    }
    let (Some(first), Some(second)) = (base.get(..3), base.get(3..6)) else { return vec![] };
    // Something longer is no pair, unless a small letter of the broker follows.
    if base.len() > 7 {
        return vec![];
    }
    match (of(first), of(second)) {
        (Some(m), None) if second == "USD" => vec![m],
        (None, Some(m)) if first == "USD" => vec![m],
        (Some(a), Some(b)) => vec![a, b],
        _ => vec![],
    }
}

/// Contracts of one group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sides {
    pub long: i64,
    pub short: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// The id of one of [`MARKETS`].
    pub market: String,
    /// The day it is about, in Unix milliseconds. Mostly a Tuesday.
    pub as_of: i64,
    pub published: Published,
    pub open_interest: i64,
    /// Non-commercial: funds and other large speculators.
    pub speculators: Sides,
    /// Commercial: whoever hedges a business.
    pub hedgers: Sides,
    /// Too small to have to report.
    pub small: Sides,
}

impl Figure for Report {
    const ID: Id = Id::Cot;
    const FILE: &'static str = "cot.json";
    const ORIGIN: &'static str = "U.S. Commodity Futures Trading Commission (CFTC)";
    const PAGE: &'static str = "https://www.cftc.gov/MarketReports/CommitmentsofTraders/index.htm";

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
        self.as_of == other.as_of && self.market == other.market
    }

    fn fetch(address: &str, known: &[Self]) -> Result<Vec<Self>, Failure> {
        // All markets, whatever the user looks at.
        let codes: Vec<String> = MARKETS.iter().map(|m| format!("'{}'", m.code)).collect();
        let codes = codes.join(",");
        let newest = known.last().map(|r| r.as_of);
        let all = format!("cftc_contract_market_code in({codes}) and report_date_as_yyyy_mm_dd >= '{SINCE}'");
        let raw = get(address, &[("$select", SELECT), ("$where", &all), ("$order", ORDER), ("$limit", page(newest))])?;
        let rows: Vec<Map<String, Value>> = serde_json::from_slice(&raw).map_err(|_| Failure::Unreadable)?;
        let reports: Vec<Self> = rows.iter().filter_map(report).collect();
        // One without all figures is no reason to doubt the others, but none at all is.
        if reports.is_empty() { Err(Failure::Unreadable) } else { Ok(reports) }
    }
}

const ORDER: &str = "report_date_as_yyyy_mm_dd DESC";
const SELECT: &str = ":created_at,report_date_as_yyyy_mm_dd,cftc_contract_market_code,open_interest_all,\
noncomm_positions_long_all,noncomm_positions_short_all,comm_positions_long_all,comm_positions_short_all,\
nonrept_positions_long_all,nonrept_positions_short_all";

/// The newest rows are enough if the rest is there.
fn page(newest: Option<i64>) -> &'static str {
    // Seventeen markets and, in a hurry, two reports a week.
    if newest.is_some_and(|n| crate::now() - n < AGAIN) { "400" } else { MOST }
}

fn report(row: &Map<String, Value>) -> Option<Report> {
    let text = |name: &str| row.get(name)?.as_str();
    let count = |name: &str| text(name)?.parse::<i64>().ok().filter(|n| *n >= 0);
    let sides = |group: &str| {
        let side = |s: &str| count(&format!("{group}_positions_{s}_all"));
        Some(Sides { long: side("long")?, short: side("short")? })
    };
    let code = text("cftc_contract_market_code")?;
    let as_of = millis(text("report_date_as_yyyy_mm_dd")?)?;
    let created = text(":created_at").and_then(millis).filter(|t| (as_of..as_of + TOLD).contains(t));
    // Usually on Friday, after a holiday on Monday.
    let published = Published { at: created.unwrap_or(as_of + 7 * DAY), certain: created.is_some() };
    Some(Report {
        market: MARKETS.iter().find(|m| m.code == code)?.id.into(),
        as_of,
        published,
        open_interest: count("open_interest_all")?,
        speculators: sides("noncomm")?,
        hedgers: sides("comm")?,
        small: sides("nonrept")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn futures_of_a_symbol() {
        let ids = |s: &str| markets_of(s).iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids("EURUSD"), ["EUR"]);
        assert_eq!(ids("eurusd.a"), ["EUR"]);
        assert_eq!(ids("USDJPY"), ["JPY"]);
        assert_eq!(ids("EURGBP"), ["EUR", "GBP"]);
        assert_eq!(ids("XAUUSD"), ["XAU"]);
        assert_eq!(ids("US500"), ["US500"]);
        assert_eq!(ids("BTCUSD"), ["BTC"]);
        for none in ["GER40", "EURSEK", "USD", "", "#AAPL.US", "ÄÖÜUSD", "USOIL"] {
            assert_eq!(ids(none), [""; 0], "{none}");
        }
    }
}
