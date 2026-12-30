//! Averages over candles. All have one value per candle, NaN until known.

use lumenview_api::Candle;

pub const ATR: usize = 14;

/// The candles that no longer change.
pub fn closed(all: &[Candle]) -> &[Candle] {
    match all.split_last() {
        Some((last, before)) if !last.closed => before,
        _ => all,
    }
}

/// Begins with the plain average of the first `n` values.
pub fn ema(values: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; values.len()];
    if n == 0 || values.len() < n {
        return out;
    }
    let mut now = values[..n].iter().sum::<f64>() / n as f64;
    out[n - 1] = now;
    let k = 2.0 / (n as f64 + 1.0);
    for i in n..values.len() {
        now += k * (values[i] - now);
        out[i] = now;
    }
    out
}

pub fn closes(c: &[Candle]) -> Vec<f64> {
    c.iter().map(|c| c.close).collect()
}

/// Wilder's average true range.
pub fn atr(c: &[Candle], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; c.len()];
    if n == 0 || c.len() <= n {
        return out;
    }
    let range = |i: usize| c[i].high.max(c[i - 1].close) - c[i].low.min(c[i - 1].close);
    let mut now = (1..=n).map(range).sum::<f64>() / n as f64;
    out[n] = now;
    for (i, out) in out.iter_mut().enumerate().skip(n + 1) {
        now += (range(i) - now) / n as f64;
        *out = now;
    }
    out
}

/// The newest value above zero.
pub fn last(values: &[f64]) -> Option<f64> {
    values.last().copied().filter(|v| v.is_finite() && *v > 0.0)
}

/// Wilder's relative strength index.
pub fn rsi(c: &[Candle], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; c.len()];
    if n == 0 || c.len() <= n {
        return out;
    }
    let step = |i: usize| c[i].close - c[i - 1].close;
    let mut up = (1..=n).map(|i| step(i).max(0.0)).sum::<f64>() / n as f64;
    let mut down = (1..=n).map(|i| (-step(i)).max(0.0)).sum::<f64>() / n as f64;
    let value = |up: f64, down: f64| if up + down > 0.0 { 100.0 * up / (up + down) } else { 50.0 };
    out[n] = value(up, down);
    for (i, out) in out.iter_mut().enumerate().skip(n + 1) {
        up += (step(i).max(0.0) - up) / n as f64;
        down += ((-step(i)).max(0.0) - down) / n as f64;
        *out = value(up, down);
    }
    out
}

/// The histogram of the MACD 12, 26, 9.
pub fn macd(c: &[Candle]) -> Vec<f64> {
    let closes = closes(c);
    let (fast, slow) = (ema(&closes, 12), ema(&closes, 26));
    let line: Vec<f64> = fast.iter().zip(&slow).map(|(a, b)| a - b).collect();
    let from = line.iter().position(|v| v.is_finite()).unwrap_or(line.len());
    let signal = ema(&line[from..], 9);
    let mut out = vec![f64::NAN; from];
    out.extend(line[from..].iter().zip(signal).map(|(l, s)| l - s));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(close: f64, half: f64) -> Candle {
        Candle { time: 0, open: close, high: close + half, low: close - half, close, tick_volume: 1, closed: true }
    }

    #[test]
    fn averages() {
        assert_eq!(ema(&[1.0, 2.0, 3.0, 7.0], 3)[2..], [2.0, 4.5]);
        assert!(ema(&[1.0], 3)[0].is_nan());
        let c = vec![flat(10.0, 1.0); 40];
        assert_eq!(last(&atr(&c, 14)), Some(2.0));
        assert_eq!(rsi(&c, 14)[39], 50.0);
        assert_eq!(macd(&c)[39], 0.0);
        // A gap counts.
        assert_eq!(atr(&[flat(10.0, 1.0), flat(20.0, 1.0)], 1)[1], 11.0);
        assert_eq!(last(&atr(&c[..14], 14)), None);
    }
}
