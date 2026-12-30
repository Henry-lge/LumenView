# Analysis tools

24 tools that need more than the candles of one chart. They are calculated in `crates/analysis/src/study`. The types for
the interface, with an explanation of every field, are in `web/src/analysis/studies.ts`.

- Interface: `POST /api/analysis/study` with `{"tool": "regime", "symbol": "EURUSD"}`, answer `{tool, result}`.
- AI (MCP): `run_study` with `{"study": {"tool": "regime", "symbol": "EURUSD"}, "most": 50}`. The same numbers, long
  lists cut to the newest `most` entries.

## Rules for showing results

- **`result: null`** means: not enough data. That is neither an error nor a 0. Single fields with `null` are unknown.
- **Errors** (422) carry a `code` as the `trade` calls do, for example `unknownSymbol`, `invalidArgument`, `notConnected`.
- **`basis`** is part of every result: `source` (made from what), `timeframe`, `from`, `to`, `count` and `caveats`.
- **`caveats`** have to be shown by the interface. Empty means: exact, as far as the data of the broker is.

| `caveats` | Meaning for the user |
| --- | --- |
| `tickVolume` | Approximation: volume counts price changes, not traded lots |
| `spreadOverRange` | Approximation: volume spread evenly over the candle |
| `tickRule` | Approximation: buyers and sellers estimated from the direction of the price |
| `candleRule` | Approximation: before the recording, estimated from where the M1 candle closed |
| `recordedOnly` | Only what LumenView has recorded itself |
| `gaps` | Something is missing in the recording |
| `clockShift` | Older sessions can be off by an hour (daylight saving time) |
| `estimate` | Statistical estimate from the past |
| `fewSamples` | Too few cases to rely on |
| `bidOnly` | From bid prices, without the spread |
| `coarseEdges` | Beginning and end of a trade are only exact to the candle |
| `noFloatingLoss` | Only closed results, the real risk is higher |
| `fromName` | Currencies read from the name of the symbol |

Times are milliseconds on the clock of the server. Distances are in pips, for indices and the like in points.

## Tools

Bold fields are required, brackets hold the value used if a field is missing.

| `tool` | Name | Inputs | Shows |
| --- | --- | --- | --- |
| `realizedVolatility` | Realized volatility | **symbol** | Parkinson, Garman-Klass and closing prices over 1 h, 4 h, 24 h |
| `volatilityCones` | Volatility cones | **symbol** | Volatility over 5 to 120 days against the past, `low` and `high` without the calmest and wildest 10 %. `ranges`: Parkinson and Garman-Klass over 20 days, per year |
| `expectedMove` | Expected move | **symbol** | Usual distance until the end of the session |
| `sessionStatistics` | Session statistics | **symbol** | Daily ranges, sweeps by time of day and weekday. `asiaSweeps`: Asia sweeps per weekday and hour in percent of the days |
| `seasonality` | Seasonal profiles | **symbol**, **season** (`hour`, `weekday`, `month`) | Change, range, ticks per section |
| `regime` | Market phase | **symbol**, timeframe (H1) | Trend, range, high volatility or unclear. `phases`: shares of the three states (100 together), since when, what came before. With `distinct: false` the difference from chance is not proven |
| `correlations` | Correlation | **symbols** (2 to 12), timeframe (H1), window (100) | Matrix now and before, course against the first symbol |
| `currencyStrength` | Currency strength | timeframe (H1), candles (24) | Eight currencies against their average |
| `leadLag` | Lead-lag | **a**, **b**, timeframe (M1), most (10) | Who moves first, and by how many candles |
| `smtDivergence` | SMT divergence | **a**, **b**, timeframe (M15) | New highs or lows that only one of them makes |
| `exposure` | Exposure | none | Net per currency over all positions, risk up to the stop. `withoutStop`: positions with no or an unknown stop loss |
| `marketProfile` | Market profile (TPO) | **symbol**, days (5), session (whole day) | TPO, POC, VAH, VAL, initial balance, single prints, tails |
| `anchoredVwap` | Anchored VWAP | **symbol**, **anchor**, timeframe (M15) | VWAP and deviation from the anchor on |
| `excursions` | MAE/MFE | days (365), trades (those of the account) | How far trades ran, other stops and targets. In R only for trades with a `stopLoss`, which the broker does not name afterwards |
| `monteCarlo` | Monte Carlo | days (365), trades, horizon (20), runs (5000), target, tradesPerDay, riskPerTrade | How often the own limits break. Fewer runs with very many trades and a long horizon, `runs` names the real number. `path`: course per day |
| `tickProfile` | Volume profile from ticks | **symbol**, from | Profile from the recording |
| `footprint` | Footprint | **symbol**, timeframe (M1), count (30), step | Ticks up and down per price, imbalances |
| `flow` | Pace and spread | **symbol**, timeframe (M1), count (30) | Ticks and spread per candle against the usual |
| `tickBars` | Tick, range, renko bars | **symbol**, **rule**, count (100) | Bars without time |
| `bubbles` | Volume bubbles | **symbol**, timeframe (M1), count (100), seconds | Places with many ticks. `seconds` (1 to 3600) puts that many seconds together, otherwise a fifth of the candle |
| `absorption` | Absorption | **symbol**, timeframe (M15) | Many ticks, little distance, and whether it held |
| `sweeps` | Sweeps | **symbol**, timeframe (M15) | All sweeps in the chart with the high or low they cleared |
| `cumulativeDelta` | CVD | **symbol**, timeframe (M1), count (100) | Delta and sum per day, `recorded` per bar |
| `pulse` | Market pulse | **symbol** | Price against average, pressure and pace of ticks over 1, 5, 15 min |
| `divergences` | Divergences | **symbol**, timeframe (M15) | Highs and lows that delta, tick volume or RSI do not follow, and from when on that was visible |
| `tripleBarrier` | Triple barrier | **symbol**, timeframe (M15), profit (2), stop (1), candles (12) | What became of the setups in the chart: target, stop or time, per trigger and together |
| `equity` | Equity curve | days (365), trades (those of the account), balance | Balance per trade, drawdown, profit by session, symbol, weekday and day |
| `dataset` | Data for ML | **symbol**, timeframe (M15), from, to, features (all but `orderflow`), goal (triple barrier 2, 1, 12), start (0), count (100, at most 5000) | One row per candle with features, label and split |

- **Ticks:** All prices that arrive anyway are recorded. If a tool asks for a symbol that nobody watches, its recording
  begins with the first question and goes on for an hour, for at most five such symbols. Until then `result` is `null`
  ("Recording begins"). `coverage.percent` says which part of the server's ticks was recorded. What the
  [archive](archive.md) has from earlier runs comes before it: for tools with candles twice as long as shown, for `pulse`
  four hours, otherwise everything, at most 200,000 ticks. Gaps in between count in `coverage.gaps`.
- **`cumulativeDelta`** has a past, too: `recordedSince` is the border between estimate and recording.
- **`trades`** takes the trades of a replay, at most 2000. Own limits only come from the risk rules of the user. Without
  them `dailyBroken` and `maxBroken` are `null`.
- **`dataset`** knows in every row only what was known at the end of its candle: swings count from their confirmation on,
  zones only after their candle has closed. Only `label`, `known` and `weight` look ahead and must never be an input of a
  model. The split is by time, 70 / 15 / 15; rows whose label reaches into the next part are called `gap`. `null` means
  unknown and never 0. Distances are in ATR. Whoever reads several pages gives a fixed `to`, otherwise a new candle moves
  the split. `in_ote` is always the part from 62 to 79 percent of the last move, whatever the user set for the zone.
- **`tripleBarrier`** calculates without spread and costs. If a candle hits target and stop, the stop counts.
- **`monteCarlo` with account rules:** If the account has rules (`rules/set`), only these count: daily loss, total loss,
  also a trailing one, and the profit target. `byRules` is then `true`, a run ends at the target, and `targetReached`,
  `anyBroken` and `stillOpen` add up to 100 %.
- **`monteCarlo` with `tradesPerDay` and `riskPerTrade`:** `tradesPerDay` (1 to 100) draws that many single trades a day
  instead of whole days. That good and bad trades often fall on the same day gets lost. `riskPerTrade` in percent: every
  trade risks that much of the balance before it and brings its result in R. Only trades with a known `stopLoss` count,
  `trades` names their number and `withoutStop` those left out. R comes only from the prices, so commission and swap are
  missing. Trades from the history of the broker have no stop, the answer for them is `null`.
- **How often to ask:** Candles stay valid for 30 seconds, asking more often only helps with tick tools. Questions run one
  after the other, the first with much history can take some seconds. Ask only for what is visible.

## Available elsewhere already

Relative volume, volume profile and VWAP from candles, zones, levels and swings are in `analysis` and
`analysis/overlays`. Zones of a higher timeframe come from `analysis/overlays` with that timeframe.

## Not available yet

| Tool | Why |
| --- | --- |
| Liquidity heatmap, liquidity tracker, walls, imbalance in the book, DOM | The core reads market depth, see [Market depth](interface.md#market-depth). The views are still to be built. To be provided for: "The broker sends no market depth" and "Recording since …" |
| Stops & icebergs, tradermap, option strikes and gamma | Need foreign data, not planned for now |

## Ticks (for the archive)

`Tick` in `study/ticks.rs`: `time` (clock of the server, whole seconds, in ms), `at` (arrival, clock of this computer,
ms), `bid`, `ask`, `gap` (something can be missing before it). The functions that calculate take `&[Tick]` in the order
of arrival and do not know where they come from. Only `Studies::record` writes the `Tape`, only `Studies::ticks` reads it.

- After a pause, a `Lagged` or a restart, the first tick of every symbol has to have `gap`. Otherwise two prices before
  and after the gap make a direction that never was.
- Prices with `stale`, or without bid and ask, do not count.
- `Studies::recorded` reads all there is today (at most 200,000 ticks per symbol). With an archive it needs a period.
