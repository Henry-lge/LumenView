//! What the editor offers while you type.

use serde::Serialize;

#[derive(Serialize)]
pub struct Name {
    pub name: String,
    /// What a function takes, nothing for a value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Vec<&'static str>>,
}

/// The functions the engine's compiler handles itself, so that its own list
/// leaves them out. The parameters are in its order.
#[rustfmt::skip]
const COMPILED: &[(&str, &[&str])] = &[
    ("indicator", &["title", "shorttitle", "overlay", "format", "precision", "scale", "max_bars_back", "timeframe",
        "timeframe_gaps", "explicit_plot_zorder", "max_lines_count", "max_labels_count", "max_boxes_count"]),
    ("strategy", &["title", "shorttitle", "overlay", "format", "precision", "scale", "pyramiding", "calc_on_order_fills",
        "calc_on_every_tick", "max_bars_back", "backtest_fill_limits_assumption", "default_qty_type", "default_qty_value",
        "initial_capital", "currency", "slippage", "commission_type", "commission_value", "process_orders_on_close",
        "close_entries_rule", "margin_long", "margin_short"]),
    ("plot", &["series", "title", "color", "linewidth", "style", "trackprice", "histbase", "offset", "join", "editable",
        "show_last", "display"]),
    ("plotshape", &["series", "title", "style", "location", "color", "offset", "text", "textcolor", "editable", "size",
        "show_last", "display"]),
    ("plotchar", &["series", "title", "char", "location", "color", "offset", "text", "textcolor", "editable", "size",
        "show_last", "display"]),
    ("plotarrow", &["series", "title", "colorup", "colordown", "offset", "minheight", "maxheight", "editable",
        "show_last", "display"]),
    ("plotcandle", &["open", "high", "low", "close", "title", "color", "wickcolor", "editable", "show_last",
        "bordercolor", "display"]),
    ("plotbar", &["open", "high", "low", "close", "title", "color", "editable", "show_last", "display"]),
    ("hline", &["price", "title", "color", "linestyle", "linewidth", "editable", "display"]),
    ("fill", &["plot1", "plot2", "color", "title", "editable", "show_last", "fillgaps", "display"]),
    ("bgcolor", &["color", "offset", "editable", "show_last", "title", "display"]),
    ("barcolor", &["color", "offset", "editable", "show_last", "title", "display"]),
    ("alertcondition", &["condition", "title", "message"]),
    ("request.security", &["symbol", "timeframe", "expression", "gaps", "lookahead"]),
    ("request.security_lower_tf", &["symbol", "timeframe", "expression"]),
    ("input", &["defval", "title", "tooltip", "inline", "group"]),
    ("input.int", &["defval", "title", "minval", "maxval", "step", "options", "tooltip", "inline", "group"]),
    ("input.float", &["defval", "title", "minval", "maxval", "step", "options", "tooltip", "inline", "group"]),
    ("input.bool", &["defval", "title", "tooltip", "inline", "group"]),
    ("input.string", &["defval", "title", "options", "tooltip", "inline", "group"]),
    ("input.source", &["defval", "title", "tooltip", "inline", "group"]),
    ("input.color", &["defval", "title", "tooltip", "inline", "group"]),
    ("input.timeframe", &["defval", "title", "options", "tooltip", "inline", "group"]),
    ("input.session", &["defval", "title", "options", "tooltip", "inline", "group"]),
    ("input.symbol", &["defval", "title", "tooltip", "inline", "group"]),
    ("input.time", &["defval", "title", "tooltip", "inline", "group"]),
    ("input.price", &["defval", "title", "tooltip", "inline", "group"]),
    ("input.text_area", &["defval", "title", "tooltip", "group"]),
    ("input.enum", &["defval", "title", "options", "tooltip", "inline", "group"]),
];

const VALUES: &[&str] = &[
    "strategy.commission.percent",
    "strategy.commission.cash_per_contract",
    "strategy.commission.cash_per_order",
    "strategy.oca.cancel",
    "strategy.oca.reduce",
    "strategy.oca.none",
];

pub fn all() -> Vec<Name> {
    let known =
        opentern_pine::completions().into_iter().map(|c| Name { name: c.name, params: c.params.map(<[_]>::to_vec) });
    let mut out: Vec<Name> = COMPILED
        .iter()
        .map(|(name, params)| Name { name: name.to_string(), params: Some(params.to_vec()) })
        .chain(VALUES.iter().map(|name| Name { name: name.to_string(), params: None }))
        .chain(known)
        .collect();
    // A stable sort, so that of two with one name the one from here stays.
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|b, a| a.name == b.name);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine complains about the first argument it doesn't know, which
    /// has to be the invented one.
    #[test]
    fn the_engine_knows_every_function_and_parameter() {
        for (name, params) in COMPILED {
            for param in *params {
                let head = if matches!(*name, "indicator" | "strategy") { "" } else { "indicator(\"t\")\n" };
                let source = format!("//@version=6\n{head}x = 1\n{name}({param} = 1, zz = 1)\nplot(x)\n");
                let error =
                    opentern_pine::compile(&source, "s", Default::default()).err().expect("an invented argument");
                assert!(error.message.contains("\"zz\""), "{name}({param}): {error}");
            }
        }
    }

    #[test]
    fn the_engine_knows_every_value() {
        for name in VALUES {
            let source = format!("//@version=6\nstrategy(\"t\")\nx = {name}\nplot(close)\n");
            assert!(opentern_pine::compile(&source, "s", Default::default()).is_ok(), "{name}");
        }
    }

    #[test]
    fn every_name_comes_once() {
        let all = all();
        assert!(all.windows(2).all(|w| w[0].name < w[1].name));
        for name in ["ta.sma", "close", "plot", "strategy.entry", "color.red", "barstate.islast"] {
            assert!(all.iter().any(|n| n.name == name), "{name}");
        }
    }
}
