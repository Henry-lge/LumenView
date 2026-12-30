use lumenview_api::{ApiError, ErrorCode, Result};
use serde::{Deserialize, Deserializer, Serialize};

/// What an AI may do on one account. Money is in the account's currency.
///
/// A limit is only there if the user has set it. `None` is no limit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Policy {
    /// `false`: the AI may only read.
    pub enabled: bool,
    /// The only symbols the AI may trade, by exact name.
    #[serde(default)]
    pub symbols: Option<Vec<String>>,
    /// Orders need a stop loss, and the AI may not remove it. Limits of the
    /// loss need one anyway.
    #[serde(default)]
    pub require_stop_loss: bool,
    /// Lots per order.
    #[serde(default)]
    pub max_volume: Option<f64>,
    /// The most one order may lose if its stop loss is hit.
    #[serde(default)]
    pub max_risk_per_order: Option<f64>,
    /// The most margin one order may bind.
    #[serde(default)]
    pub max_margin_per_order: Option<f64>,
    /// Open positions and pending orders of the AI together.
    #[serde(default)]
    pub max_open: Option<u32>,
    /// Today's realised loss plus everything that would be lost if all stop
    /// losses of the AI were hit. The day is that of the broker's clock.
    #[serde(default)]
    pub max_daily_loss: Option<f64>,
    #[serde(default)]
    pub max_deviation_points: Option<u32>,
}

impl Policy {
    pub(crate) fn validate(&self) -> Result<()> {
        let limits = [self.max_volume, self.max_risk_per_order, self.max_margin_per_order, self.max_daily_loss];
        if limits.iter().flatten().any(|v| !v.is_finite() || *v <= 0.0) {
            return Err(ApiError::new(ErrorCode::InvalidArgument, "every limit must be a positive number"));
        }
        Ok(())
    }

    pub(crate) fn needs_stop_loss(&self) -> bool {
        self.require_stop_loss || self.max_risk_per_order.is_some() || self.max_daily_loss.is_some()
    }
}

/// Reads a policy from the log. Until December 2026 every limit had a value, and
/// `allowRealMoney` was among them. What still has the value of that time was
/// not chosen by the user, so it is no limit any more.
pub(crate) fn logged<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Policy, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Old {
        enabled: bool,
        #[serde(rename = "allowRealMoney")]
        _allow_real_money: bool,
        symbols: Vec<String>,
        max_volume: f64,
        max_risk_per_order: f64,
        max_margin_per_order: f64,
        max_open: u32,
        max_daily_loss: f64,
        max_deviation_points: u32,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Logged {
        Old(Old),
        New(Policy),
    }
    fn chosen<T: PartialEq>(value: T, default: T) -> Option<T> {
        (value != default).then_some(value)
    }
    Ok(match Logged::deserialize(d)? {
        Logged::New(policy) => policy,
        Logged::Old(old) => Policy {
            enabled: old.enabled,
            symbols: chosen(old.symbols, Vec::new()),
            require_stop_loss: false,
            max_volume: chosen(old.max_volume, 0.01),
            max_risk_per_order: chosen(old.max_risk_per_order, 10.0),
            max_margin_per_order: chosen(old.max_margin_per_order, 40.0),
            max_open: chosen(old.max_open, 1),
            max_daily_loss: chosen(old.max_daily_loss, 20.0),
            max_deviation_points: chosen(old.max_deviation_points, 30),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_presets_are_no_limits_but_what_the_user_chose_stays() {
        #[derive(Deserialize)]
        struct Line(#[serde(deserialize_with = "logged")] Policy);
        let read = |json: &str| serde_json::from_str::<Line>(json).unwrap().0;
        let old = r#"{"enabled":true,"allowRealMoney":false,"symbols":["EURUSD"],"maxVolume":0.05,"maxRiskPerOrder":10.0,
            "maxMarginPerOrder":40.0,"maxOpen":1,"maxDailyLoss":20.0,"maxDeviationPoints":30}"#;
        let kept =
            Policy { enabled: true, symbols: Some(vec!["EURUSD".into()]), max_volume: Some(0.05), ..Policy::default() };
        assert_eq!(read(old), kept);
        // Chosen now, the same values are limits.
        let new = Policy { max_volume: Some(0.01), max_open: Some(1), max_daily_loss: Some(20.0), ..kept };
        assert_eq!(read(&serde_json::to_string(&new).unwrap()), new);
        assert_eq!(read(r#"{"enabled":false}"#), Policy::default());
    }
}
