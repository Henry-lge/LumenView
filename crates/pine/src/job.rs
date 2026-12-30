//! What the page asks for, and what it gets back.

use crate::names::Name;
use crate::result::{RunResult, color};
use crate::tested::Summary;
use opentern_engine::Props;
use opentern_pine::{Kind, Script};
use opentern_series::Rgba;
use opentern_series::study::{Format, InputKind, Inputs, Meta, Placement, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Market {
    pub symbol: String,
    pub description: String,
    pub mintick: f64,
    /// As Pine writes it: "1", "60", "1D".
    pub timeframe: String,
    /// Of the chart, as #rrggbb. Pine's own if missing.
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub foreground: Option<String>,
}

impl Default for Market {
    fn default() -> Self {
        Market {
            symbol: "SYMBOL".into(),
            description: String::new(),
            mintick: 0.00001,
            timeframe: "60".into(),
            background: None,
            foreground: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeriesKey {
    pub symbol: String,
    pub timeframe: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Job {
    Prepare { source: String, market: Option<Market> },
    Run(Run),
    Names,
}

#[derive(Deserialize)]
pub(crate) struct Run {
    pub source: String,
    pub market: Market,
    /// The server's clock, in Unix milliseconds.
    pub now: f64,
    pub inputs: BTreeMap<String, serde_json::Value>,
    /// The user's changes to a strategy's [`Prepared::properties`].
    #[serde(default)]
    pub properties: serde_json::Map<String, serde_json::Value>,
    /// How many candles the chart has.
    pub bars: usize,
    pub series: Vec<Provided>,
    /// Only how a strategy did, for trying many settings.
    #[serde(default)]
    pub brief: bool,
    /// Only the values of the script's variables at the candle of this time.
    #[serde(default)]
    pub inspect: Option<f64>,
}

#[derive(Deserialize)]
pub(crate) struct Provided {
    pub key: SeriesKey,
    /// How many candles it has.
    pub bars: usize,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Outcome {
    Prepared { prepared: Prepared },
    Result { result: Box<RunResult> },
    Scored { summary: Box<Summary> },
    Inspected { inspected: Inspected },
    Names { names: Vec<Name> },
    Needs { series: Vec<SeriesKey> },
    Fault { fault: Fault },
}

/// What a script held once it had run for a candle.
#[derive(Serialize)]
pub struct Inspected {
    /// Of the candle. The script may have stopped at an earlier one than asked for.
    pub time: i64,
    /// As the script writes them.
    pub variables: Vec<Variable>,
    /// Why the script stopped at this candle.
    pub fault: Option<Fault>,
}

#[derive(Serialize)]
pub struct Variable {
    pub name: String,
    pub line: usize,
    pub value: String,
    /// At the candle before, nothing at the first one.
    pub before: Option<String>,
}

/// A mistake in the script, with its line (0: unknown).
#[derive(Serialize)]
pub struct Fault {
    pub line: usize,
    pub message: String,
}

impl Outcome {
    pub(crate) fn fault(line: usize, message: impl Into<String>) -> Outcome {
        Outcome::Fault { fault: Fault { line, message: message.into() } }
    }
}

#[derive(Serialize)]
pub struct Prepared {
    pub title: &'static str,
    pub shorttitle: &'static str,
    pub overlay: bool,
    pub precision: Option<u8>,
    pub strategy: bool,
    /// What `strategy(...)` declares, with Pine's defaults for the rest.
    pub properties: Option<serde_json::Value>,
    pub inputs: Vec<InputSpec>,
}

impl Prepared {
    pub(crate) fn of(script: &Script) -> Prepared {
        let meta = script.meta();
        Prepared {
            title: meta.name,
            shorttitle: meta.short,
            overlay: meta.placement == Placement::Overlay,
            precision: match meta.format {
                Format::Fixed(d) | Format::Percent(d) => Some(d),
                Format::Volume => Some(0),
                Format::Price => None,
            },
            strategy: script.kind() == Kind::Strategy,
            properties: script.strategy_props().map(|p| Props::from_json(p, 0.0, 0.0).to_json()),
            inputs: meta.inputs.iter().map(InputSpec::of).collect(),
        }
    }
}

#[derive(Serialize)]
pub struct InputSpec {
    pub key: &'static str,
    pub title: &'static str,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub defval: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<&'static [&'static str]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<&'static str>,
}

impl InputSpec {
    fn of(spec: &opentern_series::study::InputSpec) -> InputSpec {
        // The engine has a very large number for "no limit".
        let limit = |x: f64| (x.abs() < 1e12).then_some(x);
        let (mut min, mut max, mut step, mut options) = (None, None, None, None);
        let kind = match spec.kind {
            InputKind::Int { min: a, max: b, step: s } => {
                (min, max, step) = (limit(a as f64), limit(b as f64), Some(s as f64));
                "int"
            }
            InputKind::Float { min: a, max: b, step: s } => {
                (min, max, step) = (limit(a), limit(b), Some(s));
                "float"
            }
            InputKind::Price { min: a, max: b, step: s } => {
                (min, max, step) = (limit(a), limit(b), Some(s));
                "price"
            }
            InputKind::Choice(list) | InputKind::NumericChoice { options: list, .. } => {
                options = Some(list);
                "string"
            }
            InputKind::Timeframe { options: list, .. } => {
                options = list;
                "timeframe"
            }
            InputKind::Session { options: list } => {
                options = list;
                "session"
            }
            InputKind::Bool => "bool",
            InputKind::Source => "source",
            InputKind::Text => "string",
            InputKind::TextArea => "text_area",
            InputKind::Time => "time",
            InputKind::Color => "color",
            InputKind::Symbol => "symbol",
        };
        let defval = match (&spec.default, kind) {
            (Value::Text(t), "time") => {
                opentern_pine::parse_input_time(t, &jiff::tz::TimeZone::UTC).unwrap_or(0).into()
            }
            (Value::Text(t), "color") => color(parse_color(t).unwrap_or(0)).into(),
            (Value::Text(t), _) => t.as_str().into(),
            (Value::Int(x), _) => (*x).into(),
            (Value::Float(x), _) => (*x).into(),
            (Value::Bool(x), _) => (*x).into(),
        };
        InputSpec {
            key: spec.id,
            title: spec.title,
            kind,
            defval,
            min,
            max,
            step,
            options,
            group: spec.group,
            inline: spec.presentation.inline,
            tooltip: spec.presentation.tooltip,
        }
    }
}

/// "#rrggbb" or "#rrggbbaa" as 0xRRGGBBAA.
fn parse_color(text: &str) -> Option<u32> {
    let hex = text.trim().strip_prefix('#')?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(Rgba::hex(n).0),
        8 => Some(n),
        _ => None,
    }
}

/// The page's values as the engine wants them. It ignores what doesn't fit.
pub(crate) fn inputs(meta: &Meta, given: &BTreeMap<String, serde_json::Value>) -> Inputs {
    let mut out = meta.default_inputs();
    for spec in &meta.inputs {
        let Some(value) = given.get(spec.id) else { continue };
        let value = match (&spec.kind, value) {
            (InputKind::Bool, serde_json::Value::Bool(b)) => Value::Bool(*b),
            (InputKind::Int { .. }, v) => match v.as_f64() {
                Some(x) => Value::Int(x as i64),
                None => continue,
            },
            (InputKind::Float { .. } | InputKind::Price { .. }, v) => match v.as_f64() {
                Some(x) => Value::Float(x),
                None => continue,
            },
            (InputKind::Color, serde_json::Value::String(s)) => match parse_color(s) {
                Some(c) => Value::Text(format!("#{c:08X}")),
                None => continue,
            },
            (_, serde_json::Value::String(s)) => Value::Text(s.clone()),
            (InputKind::Time, serde_json::Value::Number(n)) => Value::Text(n.to_string()),
            _ => continue,
        };
        out.set(spec.id, value);
    }
    out
}
