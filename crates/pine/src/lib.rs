//! Pine Script indicators for LumenView: a small layer over Opentern's
//! engine that takes candles and returns what the script draws, in the
//! shapes of `web/src/pine/protocol.ts`.
//!
//! All times are Unix milliseconds on the broker server's clock. The engine
//! takes that clock for UTC, so `hour`, sessions and new days are the ones
//! MT5 shows.

mod job;
mod names;
mod result;
mod tested;

pub use job::{InputSpec, Inspected, Market, Outcome, Prepared, SeriesKey, Variable};
pub use names::Name;
pub use result::RunResult;
pub use tested::Tested;

use jiff::tz::TimeZone;
use job::{Fault, Job, Provided, Run};
use opentern_core::{Bar, Timeframe};
use opentern_pine::{Env, Kind, PineStudy, Script, Want};
use opentern_series::study::{Instance, sessions};
use std::sync::Arc;

/// Numbers per candle: time, open, high, low, close, tick volume.
pub const BAR_FIELDS: usize = 6;

/// The timeframes a broker's server has candles for.
const SERVED: [&str; 9] = ["1", "5", "15", "30", "60", "240", "1D", "1W", "1M"];

/// How many compiled scripts to keep.
const KEPT: usize = 8;

/// Runs scripts, and remembers the last ones it compiled.
#[derive(Default)]
pub struct Engine {
    compiled: Vec<(String, Market, Script, Env)>,
}

impl Engine {
    /// Answers a job written as JSON. `numbers` holds the candles of the
    /// chart and then those of each further series.
    pub fn answer(&mut self, job: &str, numbers: &[f64]) -> String {
        let outcome = match serde_json::from_str(job) {
            Ok(Job::Prepare { source, market }) => self.prepare(&source, &market.unwrap_or_default()),
            Ok(Job::Run(run)) => self.run(&run, numbers),
            Ok(Job::Names) => Outcome::Names { names: names::all() },
            Err(e) => Outcome::fault(0, format!("invalid job: {e}")),
        };
        serde_json::to_string(&outcome)
            .unwrap_or_else(|e| format!(r#"{{"kind":"fault","fault":{{"line":0,"message":"{e}"}}}}"#))
    }

    fn compile(&mut self, source: &str, market: &Market) -> Result<(Script, Env), Outcome> {
        if let Some(at) = self.compiled.iter().position(|(s, m, ..)| s == source && m == market) {
            let known = self.compiled.remove(at);
            let found = (known.2.clone(), known.3.clone());
            self.compiled.push(known);
            return Ok(found);
        }
        let plain = Env::default();
        let env = Env {
            background: market.background.as_deref().and_then(solid).unwrap_or(plain.background),
            foreground: market.foreground.as_deref().and_then(solid).unwrap_or(plain.foreground),
            tickerid: format!("MT5:{}", market.symbol),
            description: market.description.clone(),
            mintick: market.mintick,
            // Anything Pine knows better, such as "forex", would count days
            // from New York's clock instead of the server's.
            kind: "cfd".into(),
            currency: String::new(),
            timezone: "UTC".into(),
            // Pine counts units, and brokers trade fractions of most of them.
            min_qty: 1e-6,
            ..plain
        };
        let script =
            opentern_pine::compile(source, "script", env.clone()).map_err(|e| Outcome::fault(e.line, e.message))?;
        if script.kind() == Kind::Library {
            return Err(Outcome::fault(0, "This is a library, not an indicator."));
        }
        if self.compiled.len() >= KEPT {
            self.compiled.remove(0);
        }
        self.compiled.push((source.into(), market.clone(), script.clone(), env.clone()));
        Ok((script, env))
    }

    fn prepare(&mut self, source: &str, market: &Market) -> Outcome {
        match self.compile(source, market) {
            Ok((script, _)) => Outcome::Prepared { prepared: Prepared::of(&script) },
            Err(fault) => fault,
        }
    }

    fn run(&mut self, run: &Run, numbers: &[f64]) -> Outcome {
        let Some(tf) = opentern_pine::parse_timeframe(&run.market.timeframe) else {
            return Outcome::fault(0, format!("unknown timeframe {}", run.market.timeframe));
        };
        let counts = std::iter::once(run.bars).chain(run.series.iter().map(|s| s.bars));
        let Some(mut series) = split(numbers, counts) else {
            return Outcome::fault(0, "the candles don't match the job");
        };
        let bars = series.remove(0);
        let (script, env) = match self.compile(&run.source, &run.market) {
            Ok(found) => found,
            Err(fault) => return fault,
        };
        let script = match script.kind() {
            Kind::Strategy => {
                let mut properties = run.properties.clone();
                // The engine is more lenient by default.
                properties.insert("margin_calls".into(), "strict".into());
                script.with_props(&properties.into())
            }
            _ => script,
        };
        if let Ok(mut feeds) = env.feeds.write() {
            feeds.clear();
            for (Provided { key, .. }, bars) in run.series.iter().zip(series) {
                // Without older candles of its own symbol a script starts
                // with the chart, which is better than starting with none.
                if bars.is_empty() && key.symbol == env.tickerid {
                    continue;
                }
                if let Some(tf) = opentern_pine::parse_timeframe(&key.timeframe) {
                    feeds.insert(opentern_pine::feed_key(&key.symbol, tf), Arc::new(bars));
                }
            }
        }

        opentern_core::set_now(run.now as i64);
        let inputs = job::inputs(script.meta(), &run.inputs);
        let mut study = Instance::with_factory(script.meta(), &inputs, script.factory());
        let starts = sessions(&bars, tf, &TimeZone::UTC);
        if let Some(time) = run.inspect {
            return inspect(&mut study, &bars, &starts, tf, run, time as i64);
        }
        study.recompute(&bars, &starts, tf);

        let state = study.latest_state().and_then(|s| s.downcast_ref::<PineStudy>());
        let mut warnings = Vec::new();
        let mut tested = None;
        let mut alerts = Vec::new();
        let mut logs = Vec::new();
        if let Some(state) = state {
            if let Some(e) = state.error() {
                return Outcome::fault(e.line, e.message.clone());
            }
            let missing = missing(state, run);
            if !missing.is_empty() {
                return Outcome::Needs { series: missing };
            }
            if !state.prints().is_empty() {
                warnings.push("request.footprint: MT5 has no such data.".to_string());
            }
            if run.brief {
                return match state.broker() {
                    Some(b) => Outcome::Scored { summary: Box::new(tested::Summary::of(b, &bars)) },
                    None => Outcome::fault(0, "This is not a strategy."),
                };
            }
            tested = state.broker().map(|b| Tested::of(b, &bars));
            alerts = tested::alerts(state, &bars);
            logs = state.logs().to_vec();
        }
        let mut result = RunResult::of(&study, &bars, warnings);
        (result.tested, result.alerts, result.logs) = (tested, alerts, logs);
        Outcome::Result { result: Box::new(result) }
    }
}

/// Runs until the candle of `time`, or the last one before it, and tells what
/// the script's variables hold then.
fn inspect(study: &mut Instance, bars: &[Bar], starts: &[bool], tf: Timeframe, run: &Run, time: i64) -> Outcome {
    let Some(at) = bars.iter().rposition(|b| b.time <= time).or((!bars.is_empty()).then_some(0)) else {
        return Outcome::fault(0, "There are no candles.");
    };
    let mut before = None;
    let mut found = None;
    let stop = std::sync::atomic::AtomicBool::new(false);
    study.recompute_watched(bars, starts, tf, true, &stop, &mut |i, study| {
        let Some(state) = study.as_any().and_then(|s| s.downcast_ref::<PineStudy>()) else { return false };
        if i + 1 == at {
            before = Some(state.values());
        }
        if i < at && state.error().is_none() {
            return true;
        }
        let missing = missing(state, run);
        if !missing.is_empty() {
            found = Some(Outcome::Needs { series: missing });
            return false;
        }
        // Where it stopped, the candle before is not the one asked for.
        let before = if i == at { before.take() } else { None };
        let fault = state.error().map(|e| Fault { line: e.line, message: e.message.clone() });
        let variables = state.variables().into_iter().zip(state.values()).enumerate();
        let variables = variables
            .map(|(n, ((name, line), value))| Variable {
                name,
                line,
                value,
                before: before.as_ref().and_then(|all: &Vec<String>| all.get(n).cloned()),
            })
            .collect();
        found = Some(Outcome::Inspected { inspected: Inspected { time: bars[i].time, variables, fault } });
        false
    });
    found.unwrap_or_else(|| Outcome::fault(0, "The script did not run."))
}

/// The series a script asked for and didn't get yet.
fn missing(state: &PineStudy, run: &Run) -> Vec<SeriesKey> {
    let key = |w: &Want| SeriesKey { symbol: w.symbol.clone(), timeframe: opentern_pine::timeframe_string(w.tf, 6) };
    // The script can do without older candles, so ask only where there are some.
    let older = state.older().iter().map(key).filter(|k| SERVED.contains(&k.timeframe.as_str()));
    let mut out: Vec<SeriesKey> = Vec::new();
    for key in state.wanted().iter().map(key).chain(older) {
        if !out.contains(&key) && !run.series.iter().any(|s| s.key == key) {
            out.push(key);
        }
    }
    out
}

/// The candles of each series, given how many each has. Nothing if there
/// are more or fewer numbers than that.
fn split(numbers: &[f64], counts: impl Iterator<Item = usize>) -> Option<Vec<Vec<Bar>>> {
    let mut rest = numbers;
    let mut out = Vec::new();
    for count in counts {
        let (these, after) = rest.split_at_checked(count.checked_mul(BAR_FIELDS)?)?;
        rest = after;
        out.push(these.as_chunks().0.iter().map(bar).collect());
    }
    rest.is_empty().then_some(out)
}

fn bar(n: &[f64; BAR_FIELDS]) -> Bar {
    Bar { time: n[0] as i64, open: n[1], high: n[2], low: n[3], close: n[4], volume: n[5], quote_volume: None }
}

/// `#rrggbb` as the engine keeps colors.
fn solid(color: &str) -> Option<u32> {
    let hex = color.strip_prefix('#').filter(|h| h.len() == 6)?;
    Some(u32::from_str_radix(hex, 16).ok()? << 8 | 0xFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn answer(source: &str, inspect: Option<i64>) -> Value {
        let numbers: Vec<f64> =
            (0..10).flat_map(|i| [(i * 3_600_000) as f64, 1.0, 2.0, 0.5, 1.0 + i as f64, 5.0]).collect();
        let job = json!({
            "kind": "run", "source": format!("//@version=6\nindicator(\"t\")\n{source}\n"), "now": 0, "inputs": {}, "bars": 10,
            "series": [], "inspect": inspect,
            "market": { "symbol": "X", "description": "", "mintick": 0.01, "timeframe": "60" },
        });
        serde_json::from_str(&Engine::default().answer(&job.to_string(), &numbers)).unwrap()
    }

    #[test]
    fn scripts_know_the_colors_of_the_chart() {
        let ask = |market: Value| {
            let source = "//@version=6\nindicator(\"t\")\nr = color.r(chart.bg_color)\nb = color.b(chart.fg_color)\nplot(r + b)\n";
            let job = json!({ "kind": "run", "source": source, "now": 0, "inputs": {}, "bars": 1, "series": [], "inspect": 0, "market": market });
            let answer = Engine::default().answer(&job.to_string(), &[0.0, 1.0, 2.0, 0.5, 1.0, 5.0]);
            let found: Value = serde_json::from_str(&answer).unwrap();
            [0, 1].map(|i| found["inspected"]["variables"][i]["value"].clone())
        };
        let plain = json!({ "symbol": "X", "description": "", "mintick": 0.01, "timeframe": "60" });
        let mut light = plain.clone();
        light["background"] = "#fafbfc".into();
        light["foreground"] = "#15191c".into();
        assert_eq!(ask(plain), ["19", "255"]);
        assert_eq!(ask(light), ["250", "28"]);
        assert_eq!(solid("#15191c"), Some(0x15191CFF));
        assert_eq!((solid("15191c"), solid("#15191"), solid("#zzzzzz")), (None, None, None));
    }

    #[test]
    fn a_look_inside_shows_the_variables_at_a_candle() {
        let source = "var n = 0\nn += 1\ntwice = close * 2\nplot(twice)";
        let at = |time| answer(source, Some(time))["inspected"].clone();
        // Any time within a candle means that one.
        let got = at(3 * 3_600_000 + 5);
        assert_eq!(got["time"], 3 * 3_600_000);
        assert_eq!(got["fault"], Value::Null);
        assert_eq!(got["variables"][0], json!({ "name": "n", "line": 3, "value": "4", "before": "3" }));
        assert_eq!(got["variables"][1], json!({ "name": "twice", "line": 5, "value": "8", "before": "6" }));
        assert_eq!(at(0)["variables"][0]["before"], Value::Null);
        assert_eq!(at(i64::MAX)["variables"][0]["value"], "10");
        assert_eq!(at(-5)["time"], 0);
    }

    #[test]
    fn it_stops_where_the_script_does() {
        let source = "n = bar_index\nif n == 4\n    runtime.error(\"no\")\nplot(n)";
        let got = answer(source, Some(8 * 3_600_000))["inspected"].clone();
        assert_eq!((got["time"].as_i64(), got["fault"]["line"].as_i64()), (Some(4 * 3_600_000), Some(5)));
        assert_eq!(got["variables"][0]["value"], "4");
        assert_eq!(answer(source, Some(3 * 3_600_000))["inspected"]["fault"], Value::Null);
    }

    #[test]
    fn a_result_brings_the_log() {
        let got = answer("if bar_index == 2\n    log.warning(\"at {0}\", close)\nplot(close)", None);
        assert_eq!(got["result"]["logs"], json!(["[1970-01-01 02:00] warning: at 3"]));
    }
}
