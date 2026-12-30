//! Changes for one window. Several updates of one quote or candle are merged,
//! so a slow reader never delays the connection to the broker.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use lumenview_api::{Depth, MAX_DEPTHS, OrderResult};
use serde::Serialize;
use tokio::sync::Notify;

use crate::app::{App, ChartKey, State};
use crate::candles::Bar;
use crate::error::Result;
use crate::mt5::Timeframe;
use crate::portfolio::Portfolio;

/// The latest price of one symbol. A side is 0 until known.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    pub symbol: Arc<str>,
    pub bid: f64,
    pub ask: f64,
    pub digits: u32,
    /// Seconds on the server's clock.
    pub server_time: i64,
    /// Unix milliseconds, by this computer's clock.
    pub received: i64,
}

/// Everything that changed since the previous one.
#[derive(Debug, Default, Serialize)]
pub struct Batch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quotes: Vec<Quote>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<ChartBars>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub portfolio: Option<Portfolio>,
    /// What became of orders, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<OrderResult>,
    /// Whole order books of the symbols of [`Stream::show_depth`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub depth: Vec<Depth>,
}

impl Batch {
    fn is_empty(&self) -> bool {
        self.state.is_none()
            && self.quotes.is_empty()
            && self.chart.is_none()
            && self.portfolio.is_none()
            && self.results.is_empty()
            && self.depth.is_empty()
    }
}

/// New or changed candles, ascending.
#[derive(Debug, Serialize)]
pub struct ChartBars {
    pub symbol: Arc<str>,
    pub timeframe: &'static str,
    pub bars: Vec<Bar>,
}

#[derive(Default)]
struct Waiting {
    state: Option<State>,
    quotes: BTreeMap<Arc<str>, Quote>,
    bars: BTreeMap<i64, Bar>,
    chart: Option<ChartKey>,
    portfolio: Option<Portfolio>,
    results: Vec<OrderResult>,
    depth: BTreeMap<String, Depth>,
    wanted_depth: BTreeSet<String>,
    only_chart: bool,
}

#[derive(Default)]
pub(crate) struct Mailbox {
    waiting: Mutex<Waiting>,
    notify: Notify,
}

impl Mailbox {
    pub fn push_state(&self, state: &State) {
        let mut w = self.waiting.lock().unwrap();
        if !w.only_chart {
            w.state = Some(state.clone());
            self.notify.notify_one();
        }
    }

    pub fn push_quote(&self, quote: &Quote) {
        let mut w = self.waiting.lock().unwrap();
        if !w.only_chart {
            w.quotes.insert(quote.symbol.clone(), quote.clone());
            self.notify.notify_one();
        }
    }

    pub fn push_portfolio(&self, portfolio: &Portfolio) {
        let mut w = self.waiting.lock().unwrap();
        if !w.only_chart {
            w.portfolio = Some(portfolio.clone());
            self.notify.notify_one();
        }
    }

    pub fn push_order(&self, result: &OrderResult) {
        let mut w = self.waiting.lock().unwrap();
        if !w.only_chart {
            w.results.push(result.clone());
            self.notify.notify_one();
        }
    }

    pub fn push_depth(&self, depth: &Depth) {
        let mut w = self.waiting.lock().unwrap();
        if w.wanted_depth.contains(&depth.symbol) {
            w.depth.insert(depth.symbol.clone(), depth.clone());
            self.notify.notify_one();
        }
    }

    /// Returns whether it is one that can show order books.
    pub fn set_depth(&self, symbols: BTreeSet<String>) -> bool {
        let mut w = self.waiting.lock().unwrap();
        if !w.only_chart {
            w.depth.retain(|name, _| symbols.contains(name));
            w.wanted_depth = symbols;
        }
        !w.only_chart
    }

    pub fn wanted_depth(&self) -> BTreeSet<String> {
        self.waiting.lock().unwrap().wanted_depth.clone()
    }

    pub fn push_bars(&self, chart: &ChartKey, bars: &[Bar]) {
        let mut w = self.waiting.lock().unwrap();
        if w.chart.as_ref() == Some(chart) {
            w.bars.extend(bars.iter().map(|b| (b.time, *b)));
            self.notify.notify_one();
        }
    }

    /// Returns the chart it showed before.
    pub fn set_chart(&self, chart: Option<ChartKey>, background: bool) -> Option<ChartKey> {
        let mut w = self.waiting.lock().unwrap();
        w.bars.clear();
        if background {
            w.only_chart = true;
            w.state = None;
            w.quotes.clear();
            w.portfolio = None;
            w.results.clear();
            w.depth.clear();
            w.wanted_depth.clear();
        }
        std::mem::replace(&mut w.chart, chart)
    }

    fn take(&self) -> Batch {
        let mut w = self.waiting.lock().unwrap();
        let bars = std::mem::take(&mut w.bars);
        let chart = w.chart.as_ref().filter(|_| !bars.is_empty()).map(|(symbol, tf)| ChartBars {
            symbol: symbol.clone(),
            timeframe: tf.name(),
            bars: bars.into_values().collect(),
        });
        Batch {
            state: w.state.take(),
            quotes: std::mem::take(&mut w.quotes).into_values().collect(),
            chart,
            portfolio: w.portfolio.take(),
            results: std::mem::take(&mut w.results),
            depth: std::mem::take(&mut w.depth).into_values().collect(),
        }
    }
}

/// Delivers changes to one window, which shows one chart at a time. Dropping
/// it ends it.
pub struct Stream {
    pub(crate) app: App,
    pub(crate) id: u64,
    pub(crate) mailbox: Arc<Mailbox>,
}

impl Stream {
    /// Waits for changes. Nothing is lost if the returned future is dropped.
    pub async fn next(&self) -> Batch {
        loop {
            self.mailbox.notify.notified().await;
            let batch = self.mailbox.take();
            if !batch.is_empty() {
                return batch;
            }
        }
    }

    /// Follows the newest candles of a symbol. A background stream delivers
    /// nothing else from then on, and its chart is not remembered.
    pub fn show_chart(&self, symbol: &str, tf: Timeframe, background: bool) -> Result<()> {
        self.app.show_chart(self, symbol, tf, background)
    }

    pub fn close_chart(&self) {
        self.app.close_chart(self);
    }

    /// Follows the order books of these symbols instead of the ones before,
    /// also after a logout and another login. More than [`MAX_DEPTHS`] change
    /// nothing. A background stream has none.
    pub fn show_depth(&self, symbols: &[String]) {
        if symbols.len() <= MAX_DEPTHS {
            self.app.show_depth(self, symbols.iter().cloned().collect());
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.app.close_stream(self);
    }
}
