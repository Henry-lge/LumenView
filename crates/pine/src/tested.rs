//! How a strategy would have traded, and what a script has to say. The
//! trades exist only here: nothing of this goes to a broker.

use opentern_core::Bar;
use opentern_engine::{Broker, Report};
use opentern_pine::PineStudy;
use serde::Serialize;

/// How many of the newest candles to give alerts for. Older ones are over.
const ALERT_BARS: usize = 50;

/// Money is in the currency of the symbol's price. NaN becomes `null`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tested {
    summary: Summary,
    /// Account value at the close of each candle.
    equity: Vec<f64>,
    /// Oldest first, then those still open.
    trades: Vec<Trade>,
    fills: Vec<Fill>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    initial_capital: f64,
    net_profit: f64,
    net_profit_pct: f64,
    /// Of the position that is still open.
    open_profit: f64,
    gross_profit: f64,
    gross_loss: f64,
    profit_factor: f64,
    commission: f64,
    /// Closed ones only, as all the numbers about trades.
    trades: usize,
    wins: usize,
    losses: usize,
    win_pct: f64,
    avg_trade: f64,
    avg_win: f64,
    avg_loss: f64,
    /// From the highest closed account value to the lowest open one.
    max_drawdown: f64,
    max_drawdown_pct: f64,
    sharpe: f64,
    sortino: f64,
    buy_hold: f64,
    buy_hold_pct: f64,
    margin_calls: usize,
    /// Units held: above 0 long, below 0 short.
    position: f64,
    avg_price: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Trade {
    long: bool,
    qty: f64,
    entry_id: String,
    entry_time: i64,
    entry_price: f64,
    exit: Option<Exit>,
    profit: f64,
    profit_pct: f64,
    commission: f64,
}

#[derive(Serialize)]
struct Exit {
    id: String,
    time: i64,
    price: f64,
}

#[derive(Serialize)]
struct Fill {
    time: i64,
    price: f64,
    /// Bought above 0, sold below 0.
    qty: f64,
    label: String,
    exit: bool,
}

/// An `alert()` call, or an `alertcondition()` that holds.
#[derive(Serialize)]
pub(crate) struct Alert {
    /// The candle it belongs to.
    time: i64,
    /// That candle is complete.
    closed: bool,
    line: usize,
    condition: bool,
    title: String,
    message: String,
    /// "all", "once_per_bar" or "once_per_bar_close".
    freq: String,
}

fn or<'a>(first: &'a str, second: &'a str) -> &'a str {
    if first.is_empty() { second } else { first }
}

impl Summary {
    pub(crate) fn of(broker: &Broker, bars: &[Bar]) -> Summary {
        let r = Report::new(broker, bars);
        Summary {
            initial_capital: r.initial_capital,
            net_profit: r.all.net_profit,
            net_profit_pct: r.return_on_capital,
            open_profit: r.open_pnl,
            gross_profit: r.all.gross_profit,
            gross_loss: r.all.gross_loss,
            profit_factor: r.all.profit_factor,
            commission: r.all.commission,
            trades: r.all.total_trades,
            wins: r.all.winners,
            losses: r.all.losers,
            win_pct: r.all.percent_profitable,
            avg_trade: r.all.avg_trade,
            avg_win: r.all.avg_win,
            avg_loss: r.all.avg_loss,
            max_drawdown: r.max_drawdown_intrabar,
            max_drawdown_pct: r.max_drawdown_intrabar_pct,
            sharpe: r.sharpe,
            sortino: r.sortino,
            buy_hold: r.buy_hold_pnl,
            buy_hold_pct: r.buy_hold_pct,
            margin_calls: r.margin_calls,
            position: broker.position_size(),
            avg_price: broker.position_avg_price(),
        }
    }
}

impl Tested {
    pub(crate) fn of(broker: &Broker, bars: &[Bar]) -> Tested {
        let last = bars.last().map_or(f64::NAN, |b| b.close);
        let closed = broker.trades.iter().map(|t| Trade {
            long: t.long,
            qty: t.qty,
            entry_id: or(&t.entry_comment, &t.entry_id).into(),
            entry_time: t.entry_time,
            entry_price: t.entry_price,
            exit: Some(Exit { id: or(&t.exit_comment, &t.exit_id).into(), time: t.exit_time, price: t.exit_price }),
            profit: t.pnl,
            profit_pct: t.pnl_pct,
            commission: t.commission,
        });
        let open = broker.lots.iter().map(|l| {
            // As in `open_profit`, without the fee of the entry so far.
            let price = if l.long { last } else { last + broker.props.spread };
            let profit = (price - l.price) * l.qty * if l.long { 1.0 } else { -1.0 };
            Trade {
                long: l.long,
                qty: l.qty,
                entry_id: or(&l.comment, &l.id).into(),
                entry_time: l.time,
                entry_price: l.price,
                exit: None,
                profit,
                profit_pct: profit / (l.price * l.qty) * 100.0,
                commission: l.commission,
            }
        });
        Tested {
            summary: Summary::of(broker, bars),
            equity: broker.equity.clone(),
            trades: closed.chain(open).collect(),
            fills: broker
                .fills
                .iter()
                .map(|f| Fill {
                    time: f.time,
                    price: f.price,
                    qty: f.qty,
                    label: or(&f.comment, &f.id).into(),
                    exit: f.exit,
                })
                .collect(),
        }
    }
}

pub(crate) fn alerts(state: &PineStudy, bars: &[Bar]) -> Vec<Alert> {
    let Some(first) = bars.get(bars.len().saturating_sub(ALERT_BARS)) else {
        return Vec::new();
    };
    let conditions = state.alerts().iter().filter(|a| a.at >= first.time);
    conditions
        .map(|a| Alert {
            time: a.at,
            closed: a.closed,
            line: a.line,
            condition: a.condition,
            title: a.title.clone(),
            message: a.message.clone(),
            freq: a.freq.clone(),
        })
        .collect()
}
