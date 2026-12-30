//! What all open positions together bet on.

use std::collections::BTreeMap;

use lumenview_api::{Position, Side, SymbolInfo};

use super::{Basis, Caveat, Source};
use crate::types::{round, types};

const CURRENCIES: [&str; 32] = [
    "USD", "EUR", "GBP", "JPY", "CHF", "CAD", "AUD", "NZD", "SEK", "NOK", "DKK", "PLN", "CZK", "HUF", "TRY", "ZAR",
    "MXN", "SGD", "HKD", "CNH", "CNY", "THB", "ILS", "RON", "BRL", "INR", "KRW", "TWD", "XAU", "XAG", "XPT", "XPD",
];

types! {
    struct CurrencyExposure {
        /// Also XAU and the like for metals.
        pub currency: String,
        /// In the account's currency. Above 0: gains if this currency rises.
        pub net: f64,
        pub long: f64,
        pub short: f64,
    }

    /// Something that is no pair of currencies, such as an index.
    struct AssetExposure {
        pub symbol: String,
        /// In the account's currency. Which currency it is priced in is not known here.
        pub net: f64,
    }

    struct Exposure {
        pub basis: Basis,
        pub currency: String,
        /// The largest first.
        pub currencies: Vec<CurrencyExposure>,
        pub assets: Vec<AssetExposure>,
        /// What it costs if every stop loss is hit at its price, without swap and commission.
        pub stop_risk: Option<f64>,
        /// Positions without a stop loss, or whose stop loss is not known. Their risk is not in `stop_risk`.
        pub without_stop: Vec<String>,
        /// Symbols whose value the broker does not tell. They are in none of the sums.
        pub not_computable: Vec<String>,
    }
}

/// The two currencies in a name like `EURUSD` or `EURUSD.a`. Brokers do not
/// tell them in what the core offers, and add endings of their own.
pub fn currencies(symbol: &str) -> Option<(&'static str, &'static str)> {
    let known = |part: Option<&str>| CURRENCIES.into_iter().find(|c| part.is_some_and(|p| p.eq_ignore_ascii_case(c)));
    let (base, quote) = (known(symbol.get(..3))?, known(symbol.get(3..6))?);
    // `EURUSDX` could be anything, `EURUSD.x` and `EURUSDm` are endings.
    let ending = symbol[6..].chars().next().is_none_or(|c| !c.is_ascii_uppercase() && !c.is_ascii_digit());
    (base != quote && ending).then_some((base, quote))
}

/// What one lot earns if the price moves by 1, in the account's currency.
pub(crate) fn unit_value(s: &SymbolInfo) -> Option<f64> {
    s.tick_value.zip(s.tick_size).map(|(v, t)| v / t).filter(|v| v.is_finite() && *v > 0.0)
}

pub fn exposure(positions: &[Position], symbols: &[SymbolInfo], account_currency: &str) -> Exposure {
    let mut by_currency: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
    let mut assets: BTreeMap<&str, f64> = BTreeMap::new();
    let (mut risk, mut without_stop, mut unknown) = (0.0, vec![], vec![]);
    for p in positions {
        let info = symbols.iter().find(|s| s.name == p.symbol);
        let Some(unit) = info.and_then(unit_value) else {
            if !unknown.contains(&p.symbol) {
                unknown.push(p.symbol.clone());
            }
            continue;
        };
        let way = if p.side == Side::Buy { 1.0 } else { -1.0 };
        let value = way * unit * p.volume * p.open_price;
        match p.sl {
            // A stop beyond the entry secures a profit and costs nothing.
            Some(sl) => risk += ((p.open_price - sl) * way * unit * p.volume).max(0.0),
            None => without_stop.push(p.ticket.clone()),
        }
        if let Some((base, quote)) = currencies(&p.symbol) {
            for (currency, v) in [(base, value), (quote, -value)] {
                let sums = by_currency.entry(currency).or_default();
                if v > 0.0 { sums.0 += v } else { sums.1 -= v }
            }
        } else {
            *assets.entry(&p.symbol).or_default() += value;
        }
    }
    let r = |v| round(v, 2);
    let mut currencies: Vec<_> = by_currency
        .iter()
        .map(|(c, (long, short))| CurrencyExposure {
            currency: (*c).into(),
            net: r(long - short),
            long: r(*long),
            short: r(*short),
        })
        .collect();
    currencies.sort_by(|a, b| b.net.abs().total_cmp(&a.net.abs()));
    let known = positions.len() > without_stop.len() && unknown.is_empty();
    Exposure {
        basis: Basis {
            source: Source::Positions,
            timeframe: None,
            from: None,
            to: None,
            count: positions.len(),
            caveats: if currencies.is_empty() { vec![] } else { vec![Caveat::FromName] },
        },
        currency: account_currency.into(),
        currencies,
        assets: assets.into_iter().map(|(s, v)| AssetExposure { symbol: s.into(), net: r(v) }).collect(),
        stop_risk: (known || positions.is_empty()).then(|| r(risk)),
        without_stop,
        not_computable: unknown,
    }
}
