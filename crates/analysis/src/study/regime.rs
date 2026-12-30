//! Whether the price trends, turns back, or just moves a lot.

use lumenview_api::{Candle, Timeframe};

use super::math::{deviation, mean, returns};
use super::{Basis, Caveat};
use crate::series::closed;
use crate::types::{round, types};

const FEWEST: usize = 300;
const ROUNDS: usize = 60;
const PHASES: usize = 4;

types! {
    #[derive(Copy, Eq, Hash)]
    enum MarketRegime {
        /// Moves tend to go on.
        Trend,
        /// Moves tend to be taken back.
        Range,
        /// The volatile one of two states, whatever the direction does.
        HighVolatility,
        /// Not to be told from chance.
        Unclear,
    }

    struct VarianceRatio {
        /// Over how many candles.
        pub candles: usize,
        /// 1: chance. Above: moves go on. Below: they turn back.
        pub ratio: f64,
        /// In standard errors from 1, beyond 2 it is hardly chance.
        pub z: f64,
    }

    /// Two states of volatility, from a hidden Markov model over the returns.
    struct VolatilityStates {
        /// How likely the volatile state is right now, in percent.
        pub volatile_now: f64,
        /// Standard deviation of one candle in each state, in percent of the price.
        pub calm: f64,
        pub volatile: f64,
        /// How many candles each state usually lasts.
        pub calm_lasts: f64,
        pub volatile_lasts: f64,
        /// The states differ enough to be two.
        pub distinct: bool,
    }

    /// Three phases from a hidden Markov model over the returns: candles that
    /// drift up or down, candles that do not, and wild ones. The three shares
    /// add up to 100.
    struct Phases {
        /// How likely each is for the newest closed candle, in percent.
        pub trend: f64,
        pub range: f64,
        pub high_volatility: f64,
        /// The most likely one, never `unclear`.
        pub now: MarketRegime,
        /// Begin of the candle since which it is the most likely one. The model
        /// looks back, so this can still move with new candles.
        pub since: i64,
        /// The one before. `None`: `since` is where the candles begin.
        pub before: Option<MarketRegime>,
        /// The candles really speak for this phase. Otherwise the shares say
        /// little, as chance alone also looks like a trend at times.
        pub distinct: bool,
    }

    struct Regime {
        pub basis: Basis,
        pub regime: MarketRegime,
        /// 0.5: chance. Above: moves go on. Below: they turn back.
        pub hurst: f64,
        pub variance: Vec<VarianceRatio>,
        pub states: Option<VolatilityStates>,
        pub phases: Option<Phases>,
    }
}

/// How the usual distance grows with time, over lags from 2 to 32 candles.
fn hurst(r: &[f64]) -> Option<f64> {
    let path: Vec<f64> = std::iter::once(0.0)
        .chain(r.iter().scan(0.0, |sum, v| {
            *sum += v;
            Some(*sum)
        }))
        .collect();
    let points: Vec<(f64, f64)> = [2usize, 3, 4, 6, 8, 12, 16, 24, 32]
        .into_iter()
        .filter_map(|lag| {
            let moved: Vec<f64> = (lag..path.len()).map(|i| path[i] - path[i - lag]).collect();
            let d = deviation(&moved);
            (d > 0.0).then(|| ((lag as f64).ln(), d.ln()))
        })
        .collect();
    let (x, y): (Vec<f64>, Vec<f64>) = points.into_iter().unzip();
    if x.len() < 5 {
        return None;
    }
    let (mx, my) = (mean(&x), mean(&y));
    let up = x.iter().zip(&y).map(|(a, b)| (a - mx) * (b - my)).sum::<f64>();
    Some(up / x.iter().map(|a| (a - mx).powi(2)).sum::<f64>())
}

/// Lo and MacKinlay, with their error for returns whose volatility changes.
fn variance_ratio(r: &[f64], q: usize) -> Option<VarianceRatio> {
    let n = r.len();
    let m = mean(r);
    let d: Vec<f64> = r.iter().map(|v| (v - m).powi(2)).collect();
    let all: f64 = d.iter().sum();
    if all <= 0.0 || n < 4 * q {
        return None;
    }
    let one = all / (n - 1) as f64;
    let sums = r.windows(q).map(|w| (w.iter().sum::<f64>() - q as f64 * m).powi(2)).sum::<f64>();
    let (nf, qf) = (n as f64, q as f64);
    let many = sums / (qf * (nf - qf + 1.0) * (1.0 - qf / nf));
    let ratio = many / one;
    let error: f64 = (1..q)
        .map(|j| {
            let together: f64 = (j..n).map(|t| d[t] * d[t - j]).sum();
            (2.0 * (qf - j as f64) / qf).powi(2) * together / (all * all)
        })
        .sum();
    (error > 0.0).then(|| VarianceRatio {
        candles: q,
        ratio: round(ratio, 3),
        z: round((ratio - 1.0) / error.sqrt(), 2),
    })
}

/// Baum and Welch, for two normal distributions around zero.
fn states(r: &[f64]) -> Option<VolatilityStates> {
    let n = r.len();
    let whole = r.iter().map(|v| v * v).sum::<f64>() / n as f64;
    if whole <= 0.0 {
        return None;
    }
    let floor = whole * 1e-4;
    let mut var = [whole * 0.4, whole * 2.5];
    let mut stay = [0.95, 0.9];
    let mut begin = [0.5, 0.5];
    let mut now = 0.0;
    let mut forward = vec![[0.0; 2]; n];
    let mut back = vec![[1.0; 2]; n];
    let mut scale = vec![0.0; n];
    for _ in 0..ROUNDS {
        let density = |v: f64| -> [f64; 2] { var.map(|s| (-0.5 * v * v / s).exp() / s.sqrt() + 1e-300) };
        let go = [[stay[0], 1.0 - stay[0]], [1.0 - stay[1], stay[1]]];
        for t in 0..n {
            let p = density(r[t]);
            let from = |s: usize| {
                if t == 0 { begin[s] } else { forward[t - 1][0] * go[0][s] + forward[t - 1][1] * go[1][s] }
            };
            let f = [from(0) * p[0], from(1) * p[1]];
            scale[t] = f[0] + f[1];
            forward[t] = f.map(|v| v / scale[t]);
        }
        back[n - 1] = [1.0; 2];
        for t in (0..n - 1).rev() {
            let p = density(r[t + 1]);
            back[t] =
                [0, 1].map(|s| (go[s][0] * p[0] * back[t + 1][0] + go[s][1] * p[1] * back[t + 1][1]) / scale[t + 1]);
        }
        let (mut weight, mut squares, mut stayed, mut left) = ([0.0; 2], [0.0; 2], [0.0; 2], [0.0; 2]);
        for t in 0..n {
            for s in 0..2 {
                let g = forward[t][s] * back[t][s];
                weight[s] += g;
                squares[s] += g * r[t] * r[t];
                if t + 1 < n {
                    left[s] += g;
                    stayed[s] += forward[t][s] * go[s][s] * density(r[t + 1])[s] * back[t + 1][s] / scale[t + 1];
                }
            }
        }
        begin = [0, 1].map(|s| forward[0][s] * back[0][s]);
        now = forward[n - 1][1];
        for s in 0..2 {
            if weight[s] > 1e-9 && left[s] > 1e-9 {
                var[s] = (squares[s] / weight[s]).max(floor);
                stay[s] = (stayed[s] / left[s]).clamp(0.01, 0.999);
            }
        }
    }
    if var[0] > var[1] {
        var.swap(0, 1);
        stay.swap(0, 1);
        now = 1.0 - now;
    }
    let lasts = |s: f64| round(1.0 / (1.0 - s), 0);
    let sigma = var.map(|v| 100.0 * v.sqrt());
    Some(VolatilityStates {
        volatile_now: round(100.0 * now, 0),
        calm: round(sigma[0], 4),
        volatile: round(sigma[1], 4),
        calm_lasts: lasts(stay[0]),
        volatile_lasts: lasts(stay[1]),
        distinct: sigma[1] > 1.5 * sigma[0] && stay[1] > 0.5 && stay[0] > 0.5,
    })
}

/// Up, down, neither, wild. What each candle most likely was, and how well the
/// model fits.
struct Fit {
    likely: Vec<[f64; PHASES]>,
    fits: f64,
    calm: f64,
    wild: f64,
}

/// Baum and Welch again. Up and down share the size of their drift, and all but
/// the wild phase their variance, or the few candles would not be enough.
fn fit(r: &[f64], drifts: bool) -> Option<Fit> {
    const ALL: [usize; PHASES] = [0, 1, 2, 3];
    let n = r.len();
    let whole = r.iter().map(|v| v * v).sum::<f64>() / n as f64;
    if whole <= 0.0 {
        return None;
    }
    let (mut calm, mut wild) = (whole * 0.6, whole * 2.5);
    let mut drift = if drifts { (whole * 0.1).sqrt() } else { 0.0 };
    let mut stay = [0.95, 0.95, 0.95, 0.9];
    let mut out = Fit { likely: vec![[0.0; PHASES]; n], fits: 0.0, calm, wild };
    let (mut forward, mut scale) = (vec![[0.0; PHASES]; n], vec![0.0; n]);
    for _ in 0..ROUNDS {
        let density: Vec<[f64; PHASES]> = r
            .iter()
            .map(|v| {
                [(drift, calm), (-drift, calm), (0.0, calm), (0.0, wild)]
                    .map(|(m, s)| (-0.5 * (v - m).powi(2) / s).exp() / s.sqrt() + 1e-300)
            })
            .collect();
        let go = |a: usize, b: usize| if a == b { stay[a] } else { (1.0 - stay[a]) / (PHASES - 1) as f64 };
        for t in 0..n {
            let f = ALL.map(|s| {
                let from = if t == 0 { 0.25 } else { ALL.iter().map(|&a| forward[t - 1][a] * go(a, s)).sum() };
                from * density[t][s]
            });
            scale[t] = f.iter().sum();
            forward[t] = f.map(|v| v / scale[t]);
        }
        let mut back = [1.0; PHASES];
        let (mut stayed, mut left) = ([0.0; PHASES], [0.0; PHASES]);
        for t in (0..n).rev() {
            if t + 1 < n {
                let next = ALL.map(|s| density[t + 1][s] * back[s] / scale[t + 1]);
                ALL.iter().for_each(|&s| stayed[s] += forward[t][s] * go(s, s) * next[s]);
                back = ALL.map(|s| ALL.iter().map(|&b| go(s, b) * next[b]).sum());
            }
            out.likely[t] = ALL.map(|s| forward[t][s] * back[s]);
            if t + 1 < n {
                ALL.iter().for_each(|&s| left[s] += out.likely[t][s]);
            }
        }
        out.fits = scale.iter().map(|v| v.ln()).sum();
        (out.calm, out.wild) = (calm, wild);

        let sum = |f: &dyn Fn(&[f64; PHASES], f64) -> f64| out.likely.iter().zip(r).map(|(g, v)| f(g, *v)).sum::<f64>();
        let moving = sum(&|g, _| g[0] + g[1]);
        if drifts && moving > 1e-9 {
            drift = (sum(&|g, v| (g[0] - g[1]) * v) / moving).max(0.0);
        }
        let (quiet, loud) = (sum(&|g, _| g[0] + g[1] + g[2]), sum(&|g, _| g[3]));
        if quiet > 1e-9 {
            let squares =
                |g: &[f64; PHASES], v: f64| g[0] * (v - drift).powi(2) + g[1] * (v + drift).powi(2) + g[2] * v * v;
            calm = (sum(&squares) / quiet).max(whole * 1e-4);
        }
        if loud > 1e-9 {
            wild = sum(&|g, v| g[3] * v * v) / loud;
        }
        // Or the two could change places.
        wild = wild.max(2.0 * calm);
        // Up and down last equally long. What ends after a few candles is no phase.
        let lasts = |a: f64, b: f64| if b > 1e-9 { (a / b).clamp(0.8, 0.998) } else { 0.9 };
        let trend = lasts(stayed[0] + stayed[1], left[0] + left[1]);
        stay = [trend, trend, lasts(stayed[2], left[2]), lasts(stayed[3], left[3])];
    }
    out.fits.is_finite().then_some(out)
}

/// `c`: the closed candles that `r` is made of, one more.
fn phases(c: &[Candle], r: &[f64]) -> Option<Phases> {
    use MarketRegime::{HighVolatility, Range, Trend};
    let (with, without) = (fit(r, true)?, fit(r, false)?);
    let shares = |g: &[f64; PHASES]| [(Trend, g[0] + g[1]), (Range, g[2]), (HighVolatility, g[3])];
    let most = |g: &[f64; PHASES]| shares(g).into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(Range, |s| s.0);
    let last = with.likely.last()?;
    let now = most(last);
    let before = with.likely.iter().rposition(|g| most(g) != now);
    let [trend, _, high_volatility] = shares(last).map(|s| round(100.0 * s.1, 0));
    // Two more numbers were free to fit, each has to be worth its price (Bayes information criterion).
    let drifts = 2.0 * (with.fits - without.fits) > 2.0 * (r.len() as f64).ln();
    Some(Phases {
        trend,
        range: (100.0 - trend - high_volatility).max(0.0),
        high_volatility,
        now,
        // The first return belongs to the second candle.
        since: c[before.map_or(0, |i| i + 1) + 1].time,
        before: before.map(|i| most(&with.likely[i])),
        distinct: if now == HighVolatility { with.wild.sqrt() > 1.5 * with.calm.sqrt() } else { drifts },
    })
}

pub fn regime(all: &[Candle], tf: Timeframe) -> Option<Regime> {
    let c = closed(all);
    let r = returns(c);
    if r.len() < FEWEST {
        return None;
    }
    let hurst = round(hurst(&r)?, 2);
    let variance: Vec<_> = [2, 4, 8, 16].into_iter().filter_map(|q| variance_ratio(&r, q)).collect();
    let states = states(&r);
    // Both have to agree, each alone is easily fooled.
    let sure = |up: bool| variance.iter().filter(|v| if up { v.z > 2.0 } else { v.z < -2.0 }).count() >= 2;
    let regime = if states.as_ref().is_some_and(|s| s.distinct && s.volatile_now >= 70.0) {
        MarketRegime::HighVolatility
    } else if hurst > 0.53 && sure(true) {
        MarketRegime::Trend
    } else if hurst < 0.47 && sure(false) {
        MarketRegime::Range
    } else {
        MarketRegime::Unclear
    };
    let basis = Basis::candles(tf, c, &[Caveat::Estimate]).few(r.len() < 2 * FEWEST);
    Some(Regime { basis, regime, hurst, variance, states, phases: phases(c, &r) })
}
