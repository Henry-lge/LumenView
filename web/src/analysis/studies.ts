/** Kept in step with `crates/analysis/src/study`. What each tool means: docs/analysis-tools.md. */

/** Many ticks, but the price hardly moved: someone took everything. */
export interface Absorbed {
  /** Up: the price came from above and was stopped. Unknown without a clear move before. */
  direction: Direction | null
  /** Ticks against what is usual. */
  effort: number
  from: number
  /** Whether no candle closed beyond it against `direction` within the next ten. Unknown until then. */
  held: boolean | null
  high: number
  low: number
  /** Range against the average true range. */
  result: number
  /** End of the last candle. */
  to: number
}

export interface Absorption {
  basis: Basis
  /** The newest first. */
  places: Absorbed[]
}

/** Where the average begins. */
export type Anchor =
  /** The candle that holds this time, on the broker's clock. For a click into the chart or an event. */
  | { at: 'time'; time: number }
  /** The newest swing of the chart. */
  | { at: 'swingHigh' }
  | { at: 'swingLow' }
  /** The newest begin of a session. */
  | { at: 'session'; session: SessionKind }
  | { at: 'day' }
  | { at: 'week' }

/** The bands are `vwap` plus and minus any number of `deviation`. */
export interface AnchoredVwap {
  basis: Basis
  deviation: number[]
  /** Begin of the first candle that counts. */
  from: number
  /** One of each candle since then. */
  times: number[]
  vwap: number[]
}

/** Something that is no pair of currencies, such as an index. */
export interface AssetExposure {
  /** In the account's currency. Which currency it is priced in is not known here. */
  net: number
  symbol: string
}

export type BarRule =
  /** So many price changes each. */
  | { by: 'ticks'; size: number }
  /** From high to low as a price difference. */
  | { by: 'range'; size: number }
  /** Bricks of this height, a turn takes two. */
  | { by: 'renko'; size: number }

export interface Basis {
  /** Empty: exact, as far as the broker's data is. */
  caveats: Caveat[]
  /** Candles, ticks, trades or positions. */
  count: number
  /** On the broker's clock. */
  from: number | null
  source: Source
  /** Of the candles. */
  timeframe: Timeframe | null
  to: number | null
}

export interface Bin {
  days: number
  from: number
  to: number
}

export interface Bubble {
  price: number
  /** Against the largest one here, above 0 and up to 1. */
  size: number
  /** Price changes, not traded volume. */
  ticks: number
  /** The middle of its ticks. */
  time: number
  /** Those that raised the price, in percent. */
  up: number
}

export interface Bubbles {
  basis: Basis
  /** Ascending by time. */
  bubbles: Bubble[]
  coverage: Coverage
}

/** Why a result is only an approximation. */
export type Caveat =
  /** Volume counts price changes. Nobody tells what was really traded. */
  | 'tickVolume'
  /** The volume of a candle was spread evenly over its range. */
  | 'spreadOverRange'
  /** Who bought and who sold is guessed from the direction of the price. */
  | 'tickRule'
  /** Before the recording it is guessed from where a candle closed within its range. */
  | 'candleRule'
  /** Only what this program has seen itself, also in earlier runs if it keeps an archive. The broker has no history of ticks. */
  | 'recordedOnly'
  /** Some of the recording is missing, for example after an outage. */
  | 'gaps'
  /** Only today's distance of the broker's clock to UTC is known. Older sessions can be an hour off. */
  | 'clockShift'
  /** A statistical estimate from the past. */
  | 'estimate'
  /** Too few cases to rely on. */
  | 'fewSamples'
  /** Candles are made of bids, so the spread of purchases and sales is not in them. */
  | 'bidOnly'
  /** The candles in which a trade began and ended also hold prices from before and after it. */
  | 'coarseEdges'
  /** Only results of closed trades count, not how far they were in loss meanwhile. The real risk is higher. */
  | 'noFloatingLoss'
  /** The currencies were read from the name of the symbol. */
  | 'fromName'

/** How volatile periods of this length were. Per year, in percent. `low` and `high` leave out the calmest and the wildest tenth. */
export interface Cone {
  days: number
  high: number
  low: number
  max: number
  median: number
  min: number
  now: number
  /** The part of the past that was calmer than now, in percent. */
  rank: number
}

/** Of the days with this weekday, on how many the high or the low of the Asian session was swept, by the hour in which the price went beyond. */
export interface AsiaSweeps {
  days: number
  /** For the hours 0 to 23 on the broker's clock, in percent of `days`. High and low count apart, so a day can be in two hours. */
  hours: number[]
  /** 1 is Monday. */
  weekday: number
}

export interface Cones {
  basis: Basis
  cones: Cone[]
  ranges: FromRanges | null
}

export interface Correlations {
  basis: Basis
  /** The same for the window before. */
  before: ((number | null)[])[]
  /** Asked for, but without enough candles at the same times. */
  missing: string[]
  /** Rows and columns like `symbols`, from -1 to 1. */
  now: ((number | null)[])[]
  /** How the first symbol went along with each of the others, oldest first. */
  rolling: Rolling[]
  /** Those with enough candles, in the order of the question. */
  symbols: string[]
  /** Returns that each value is made of. */
  window: number
}

/** How much of the market the recording holds. */
export interface Coverage {
  /** Times when something was missed. */
  gaps: number
  /** Recorded price changes against those the server counted in the same whole minutes, in percent. `None` before the first whole minute. */
  percent: number | null
}

/** Not from real purchases and sales. */
export interface CumulativeDelta {
  bars: DeltaBar[]
  basis: Basis
  /** Only bars that begin from here on are made of recorded ticks alone. */
  recordedSince: number | null
}

export interface CurrencyExposure {
  /** Also XAU and the like for metals. */
  currency: string
  long: number
  /** In the account's currency. Above 0: gains if this currency rises. */
  net: number
  short: number
}

/** From the high to the low of a day, in pips. The quantiles are 10, 25, 50, 75 and 90 percent. */
export interface DayRanges {
  basis: Basis
  /** The last bin also holds everything larger. */
  histogram: Bin[]
  range: Spread5
  weekdays: WeekdayRange[]
}

export interface DeltaBar {
  /** Since the begin of the broker's day, or of the first bar. */
  cumulative: number
  delta: number
  /** Minutes counted from recorded ticks, in percent. The rest was estimated from candles. */
  recorded: number
  time: number
}

export type Direction = 'up' | 'flat' | 'down'

export interface Excursion {
  closeTime: number
  /** How far it went against the trade, and in its favour, in pips and never below 0. */
  mae: number
  mfe: number
  openTime: number
  /** From open to close in pips, without costs. */
  result: number
  /** From the entry to the first stop loss in pips, which is 1 R. `None`: not known. */
  risk: number | null
  side: Side
  symbol: string
  /** Of the candles it was read from. */
  timeframe: Timeframe
}

export interface Excursions {
  basis: Basis
  /** Trades without candles, or too many to look at. */
  skipped: number
  symbols: SymbolExcursions[]
  /** The newest first. */
  trades: Excursion[]
}

/** How far prices went from this time of day until `until` on the days before. */
export interface ExpectedMove {
  basis: Basis
  days: number
  /** Distance between now and the end that half, 68 and 90 percent of the days stayed within, in pips. */
  half: number
  /** The highest and lowest price on the way that 68 percent of the days stayed within. */
  high: number
  low: number
  price: number
  /** End of the session, or of the day if none is open, on the broker's clock. */
  until: number
  usual: number
  wide: number
}

export interface Exposure {
  assets: AssetExposure[]
  basis: Basis
  /** The largest first. */
  currencies: CurrencyExposure[]
  currency: string
  /** Symbols whose value the broker does not tell. They are in none of the sums. */
  notComputable: string[]
  /** What it costs if every stop loss is hit at its price, without swap and commission. */
  stopRisk: number | null
  /** Positions without a stop loss, or whose stop loss is not known. Their risk is not in `stop_risk`. */
  withoutStop: string[]
}

export interface Flow {
  basis: Basis
  coverage: Coverage
  /** Each lasts one candle of `basis.timeframe`. */
  slots: FlowSlot[]
  /** Of the last minute against the median minute before. */
  speedNow: number | null
  /** Of the last tick against the median of all. */
  spreadNow: number | null
}

export interface FlowSlot {
  /** Against the median of all slots before it. */
  speed: number | null
  /** In pips. */
  spread: number
  spreadRatio: number | null
  ticks: number
  time: number
  widest: number
}

/** Not from real purchases and sales: a tick that raises the price counts as bought, one that lowers it as sold. */
export interface Footprint {
  bars: FootprintBar[]
  basis: Basis
  coverage: Coverage
  /** Height of a row. */
  step: number
}

export interface FootprintBar {
  cumulative: number
  /** Ticks up minus ticks down, of the bar and since the begin. */
  delta: number
  /** Its begin was not recorded, or it still runs. */
  partial: boolean
  /** From the bottom up, without empty ones. */
  rows: FootprintRow[]
  ticks: number
  time: number
}

export interface FootprintRow {
  down: number
  /** So many more ticks up than down one row below, or the other way round one row above. How many is up to the user. */
  imbalance: Imbalance | null
  /** Lower edge. */
  price: number
  /** Ticks up and ticks down at this price. */
  up: number
}

export type Imbalance = 'buy' | 'sell'

export interface Lag {
  correlation: number
  /** In candles. Above 0: `a` moved first. */
  lag: number
}

export interface LeadLag {
  a: string
  b: string
  basis: Basis
  /** By how many candles. */
  by: number
  lags: Lag[]
  /** `None`: they move together or not at all, no one goes ahead. */
  leader: Leader
  /** What pure chance rarely exceeds. */
  noise: number
}

export type Leader = 'a' | 'b' | 'none'

export type LevelKind = 'previousDay' | 'previousWeek' | 'asia' | 'london' | 'newYork' | 'equal' | 'swing'

export interface MarketProfile {
  basis: Basis
  /** The newest last. */
  days: TpoDay[]
}

export type MarketRegime =
  /** Moves tend to go on. */
  | 'trend'
  /** Moves tend to be taken back. */
  | 'range'
  /** The volatile one of two states, whatever the direction does. */
  | 'highVolatility'
  /** Not to be told from chance. */
  | 'unclear'

export interface FanPoint {
  /** 5, 25, 50, 75 and 95 percent. A run that broke a rule stays where it ended. */
  balance: [number, number, number, number, number]
  /** 0 is the begin. */
  day: number
}

/** Per year, in percent, like the cones. From the highs and lows of whole days, which leaves out the jumps between two days. */
export interface FromRanges {
  days: number
  garmanKlass: number
  parkinson: number
}

export interface MonteCarlo {
  anyBroken: number | null
  /** It counts with the rules of the account, and a run ends at their target. */
  byRules: boolean
  /** The balance at the end, a run that broke a rule stops there. 5, 25, 50, 75 and 95 percent. */
  balance: [number, number, number, number, number]
  basis: Basis
  /** After how many days half of the broken runs had broken. */
  brokenAfter: number | null
  /** How many runs broke the rule at some time, in percent. */
  dailyBroken: number | null
  /** The user's own limits in money. `None`: not set, or in percent of an unknown balance. */
  dailyLimit: number | null
  /** Days with trades that were drawn from, and the trades in them. */
  days: number
  /** The largest fall from a high before, the same quantiles. */
  drawdown: [number, number, number, number, number]
  /** Days of trading in each run. */
  horizon: number
  maxBroken: number | null
  /** The balance at which the largest loss is reached, as of now. */
  maxFloor: number | null
  maxLimit: number | null
  /** How it gets there, for every day or for some of a long horizon. The last one is `balance`. */
  path: FanPoint[]
  runs: number
  start: number
  /** With the rules of the account: runs that did neither until the end, in percent. */
  stillOpen: number | null
  /** Runs that reached the target before they broke a rule, in percent. */
  targetReached: number | null
  trades: number
  /** Trades that were left out, as their first stop is not known. `None`: without `riskPerTrade` none are. */
  withoutStop: number | null
}

/** Three phases from a hidden Markov model over the returns: candles that drift up or down, candles that do not, and wild ones. The three shares add up to 100. */
export interface Phases {
  /** The one before. `None`: `since` is where the candles begin. */
  before: MarketRegime | null
  /** The candles really speak for this phase. Otherwise the shares say little, as chance alone also looks like a trend at times. */
  distinct: boolean
  highVolatility: number
  /** The most likely one, never `unclear`. */
  now: MarketRegime
  range: number
  /** Begin of the candle since which it is the most likely one. The model looks back, so this can still move with new candles. */
  since: number
  /** How likely each is for the newest closed candle, in percent. */
  trend: number
}

export interface Point {
  time: number
  value: number | null
}

export interface PriceArea {
  bottom: number
  top: number
}

export interface Profile {
  bottom: number
  from: number
  /** Where little was traded between two busy areas, from the bottom up. The price often passes them quickly. */
  low: PriceArea[]
  poc: number
  /** From the bottom up, the largest is 1. */
  rows: number[]
  step: number
  to: number
  vah: number
  val: number
}

export interface Pulse {
  basis: Basis
  coverage: Coverage
  /** Only those the recording is long enough for. */
  windows: PulseWindow[]
}

export interface PulseWindow {
  /** The last price against the average of the window, in pips. */
  deviation: number
  minutes: number
  /** Ticks up minus ticks down, from -100 to 100 percent of both. */
  pressure: number
  /** Ticks a minute against the median of all recorded minutes. */
  speed: number | null
  ticks: number
}

/** Of the prices within the window, as one standard deviation over all of it. */
export interface Realized {
  /** Candles that were there. Fewer than `minutes` if the market was closed. */
  candles: number
  /** Only from closes, the least precise. */
  closeToClose: number
  /** From all four prices of each candle. */
  garmanKlass: number
  minutes: number
  /** In percent of the price. From highs and lows. */
  parkinson: number
  /** `garman_klass` in pips, or in points if `unit` of the analysis says so. */
  pips: number
  /** `garman_klass` against the median of windows of the same length, as far as candles go back. */
  ratio: number | null
}

export interface RealizedVolatility {
  basis: Basis
  windows: Realized[]
}

export interface Regime {
  basis: Basis
  /** 0.5: chance. Above: moves go on. Below: they turn back. */
  hurst: number
  phases: Phases | null
  regime: MarketRegime
  states: VolatilityStates | null
  variance: VarianceRatio[]
}

export interface Rolling {
  points: Point[]
  symbol: string
}

export type Season = 'hour' | 'weekday' | 'month'

export interface SeasonSlot {
  /** Hour on the broker's clock, weekday with 0 for Sunday, or month from 1. */
  at: number
  count: number
  /** Of the change from open to close, in percent of the price. */
  mean: number
  /** The mean from high to low, in pips. */
  range: number
  /** The mean in standard errors. Below 2 it may well be chance, and with many slots one of them often passes 2 by chance alone. */
  t: number | null
  ticks: number
  /** How many of them rose, in percent. */
  up: number
}

export interface Seasonality {
  basis: Basis
  season: Season
  slots: SeasonSlot[]
}

/** Asia ends when London opens. Overlap is London and New York together. */
export type SessionKind = 'asia' | 'london' | 'newYork' | 'overlap'

export interface SessionStatistics {
  /** Monday to Friday. Empty while the broker's clock is unknown. */
  asiaSweeps: AsiaSweeps[]
  basis: Basis
  days: DayRanges | null
  sweeps: SweepOdds[]
}

export type Side = 'buy' | 'sell'

export interface Slot {
  /** The hour on the broker's clock, or the weekday with 0 for Sunday. */
  at: number
  reached: number
  swept: number
}

export interface Smt {
  a: string
  b: string
  basis: Basis
  correlation: number | null
  /** The newest first. */
  divergences: SmtDivergence[]
  /** The two run against each other, so highs of `a` were compared with lows of `b`. */
  inverse: boolean
  /** Too loosely connected for a divergence to mean something. */
  weak: boolean
}

/** One symbol goes beyond its last swing and the other does not. */
export interface SmtDivergence {
  a: [number, number]
  /** Whether `a` made the new extreme, otherwise `b`. */
  aBeyond: boolean
  b: [number, number]
  /** Up: at lows, speaks for rising prices of `a`. */
  direction: Direction
  /** The two swings of `a`. */
  from: number
  to: number
}

export type Source = 'candles' | 'ticks' | 'trades' | 'positions'

export interface Spread5 {
  high: number
  low: number
  median: number
  quarter: number
  threeQuarters: number
}

export interface Strength {
  /** Against the average of all, in percent. */
  change: number
  currency: string
  /** How that came about, oldest first, the times are in `times`. */
  path: number[]
}

export interface Strengths {
  basis: Basis
  /** The strongest first. */
  currencies: Strength[]
  /** Currencies whose pair with the dollar the broker does not have. */
  missing: string[]
  times: number[]
}

/** The price went beyond a level and closed back within three candles. */
export interface SweepEvent {
  /** The candle that closed back. */
  back: number
  depth: number
  /** Down after a high was swept, up after a low. */
  direction: Direction
  /** How far it went, and that beyond `price` in pips. */
  extreme: number
  /** The most telling one of all levels that went at once. */
  kind: LevelKind
  levels: number
  price: number
  /** When the level came about. */
  since: number
  /** Ticks of the candle against what is usual. */
  ticks: number | null
  /** The candle that went beyond it. */
  time: number
}

/** How often a high or low was passed within a day after it was complete. */
export interface SweepOdds {
  /** How many of these levels there were. */
  cases: number
  high: boolean
  /** When the price first went beyond. */
  hours: Slot[]
  kind: LevelKind
  /** `reached` of `cases` and `swept` of `reached`, in percent. */
  reachOdds: number | null
  reached: number
  sweepOdds: number | null
  /** Closed back within three M15 candles. The rest of `reached` went on. */
  swept: number
  weekdays: Slot[]
}

export interface Sweeps {
  basis: Basis
  /** The newest first. */
  sweeps: SweepEvent[]
}

export interface SymbolExcursions {
  /** How far 50, 80 and 90 percent of the losers were in profit at most. */
  losersMfe: [number, number, number] | null
  /** The same trades with another stop, or with another target. Only one of them at a time, as candles do not tell which would have come first. A wider stop than the one used cannot be judged. */
  stops: WhatIf[]
  symbol: string
  targets: WhatIf[]
  /** The sum as it was, in pips and without costs. */
  total: number
  trades: number
  winners: number
  /** Within this 50, 80 and 90 percent of the winners went against the user before they won. */
  winnersMae: [number, number, number] | null
  /** `winnersMae` in R, from the winners whose first stop loss is known. */
  winnersMaeR: [number, number, number] | null
  /** Trades whose first stop loss is known. */
  withRisk: number
}

export interface TickBar {
  close: number
  closed: boolean
  high: number
  low: number
  open: number
  ticks: number
  /** Of its first tick. Several may begin in the same second. */
  time: number
}

export interface TickBars {
  bars: TickBar[]
  basis: Basis
  coverage: Coverage
}

export interface TickProfile {
  basis: Basis
  coverage: Coverage
  profile: Profile
}

export type Timeframe = 'M1' | 'M5' | 'M15' | 'M30' | 'H1' | 'H4' | 'D1' | 'W1' | 'MN1'

export interface TpoDay {
  /** High and low of the first hour. */
  balanceHigh: number
  balanceLow: number
  /** The lower edge of the first row, and the height of each. */
  bottom: number
  /** The same at the very top and bottom: the price was turned away quickly. */
  buyingTail: PriceArea | null
  /** Still running, so it changes. */
  complete: boolean
  /** Begin and end of what was looked at, on the broker's clock. */
  from: number
  poc: number
  /** From the bottom up: the half hours in which the price was there, 0 for the first one of the day (A). */
  rows: number[][]
  sellingTail: PriceArea | null
  /** Passed within a single half hour, with more time spent above and below. */
  singlePrints: PriceArea[]
  step: number
  to: number
  /** 70 percent of all half hours lie between them. */
  vah: number
  val: number
}

/** A closed trade, real or simulated. Times are on the broker's clock. */
export interface Trade {
  closePrice: number
  closeTime: number
  openPrice: number
  openTime: number
  /** With commission and swap, in the account's currency. */
  profit: number
  side: Side
  /** The first stop loss, a price. Brokers do not tell it afterwards, so it is missing for trades from the history. */
  stopLoss?: number | null
  symbol: string
  volume: number
}

export interface VarianceRatio {
  /** Over how many candles. */
  candles: number
  /** 1: chance. Above: moves go on. Below: they turn back. */
  ratio: number
  /** In standard errors from 1, beyond 2 it is hardly chance. */
  z: number
}

/** Two states of volatility, from a hidden Markov model over the returns. */
export interface VolatilityStates {
  /** Standard deviation of one candle in each state, in percent of the price. */
  calm: number
  /** How many candles each state usually lasts. */
  calmLasts: number
  /** The states differ enough to be two. */
  distinct: boolean
  volatile: number
  volatileLasts: number
  /** How likely the volatile state is right now, in percent. */
  volatileNow: number
}

export interface WeekdayRange {
  days: number
  median: number
  /** 0 is Sunday. */
  weekday: number
}

export interface WhatIf {
  /** Winners among them for a stop, losers for a target. */
  changed: number
  /** In pips from the entry. */
  distance: number
  /** Trades that would have ended there. */
  hit: number
  /** The sum of all trades in pips then, without costs. */
  total: number
}

/** What to work out. Counts beyond what makes sense are cut. */
/** Kept in step with `BarrierRule` in `label.rs`. Distances are in average true ranges. */
export interface BarrierRule { candles: number; profit: number; stop: number }
export type Barrier = 'profit' | 'stop' | 'time' | 'unclear'
export type Trigger = 'sweepChoch' | 'gapRetest' | 'bos'

/** One R is the distance to the stop. Without spread and costs. */
export interface BarrierSum {
  /** Only those whose time is over. */
  count: number
  /** The true average lies in here with 95 percent. null below 30. */
  likely: [number, number] | null
  mean: number
  /** In percent of `count`. */
  profit: number
  /** With `unclear` ones. */
  stop: number
  time: number
  /** Candles that reached both, which counts as a stop. */
  unclear: number
}

export interface SetupTrade {
  /** null: it still runs. */
  barrier: Barrier | null
  /** Begin of the candle that decided. */
  decided: number | null
  entry: number
  /** In R. */
  result: number | null
  side: 'buy' | 'sell'
  stop: number
  target: number
  /** The candle at whose open the trade begins. */
  time: number
  triggers: Trigger[]
  /** When its time is over. */
  until: number
}

export interface TripleBarrier {
  basis: Basis
  rule: BarrierRule
  /** All together. A candle with two triggers is one trade. */
  sum: BarrierSum | null
  /** The newest first, also those whose time is not over yet. */
  trades: SetupTrade[]
  triggers: { sum: BarrierSum | null; trigger: Trigger }[]
}

export type DivergenceOf = 'delta' | 'volume' | 'rsi'

/** Two highs or two lows in a row, of which only the price went further. */
export interface Divergence {
  /** Down: a higher high that the other value did not follow. Up: a lower low. */
  direction: Direction
  /** The delta was estimated from candles and not counted from ticks. */
  estimated: boolean
  /** Nobody could see it before this time. */
  known: number
  of: DivergenceOf
  prices: [number, number]
  /** The candles with the two highs or lows. */
  times: [number, number]
  values: [number, number]
}

export interface Divergences {
  basis: Basis
  /** The newest first. */
  divergences: Divergence[]
}

export interface EquityPoint {
  /** How far it is below the highest value before, never below 0. */
  down: number
  time: number
  value: number
}

export interface Share { key: string; profit: number; trades: number }

export interface Equity {
  basis: Basis
  /** The newest first, by the begin of the day. */
  days: Share[]
  /** The largest fall from a high before, in money. */
  drawdown: number
  /** All profits against all losses. null: there were no losses. */
  factor: number | null
  points: EquityPoint[]
  profit: number
  /** By the time a trade was opened. Empty while the broker's clock is not known. */
  sessions: Share[]
  /** The balance without all profits here. null: not known, then the values begin at 0. */
  start: number | null
  /** The best first. */
  symbols: Share[]
  trades: number
  weekdays: Share[]
  /** Trades with a profit, in percent. */
  won: number
}

/** What a table for training models tells about each candle. */
export type FeatureGroup = 'trend' | 'volatility' | 'volume' | 'time' | 'zones' | 'orderflow'

/** What a model is to learn. It looks into the future, so it must never be an input. */
export type Goal =
  /** For a purchase at the next open. 1: the target came first, -1: the stop, 0: neither in time. */
  | ({ by: 'tripleBarrier' } & BarrierRule)
  /** How far the price moved after so many candles, in average true ranges. */
  | { by: 'return'; candles: number }

export interface Row {
  /** When the label was known. */
  known: number | null
  /** null: not known yet. */
  label: number | null
  /** `gap`: its label reaches into the next part. */
  part: 'train' | 'validate' | 'test' | 'gap'
  /** Begin of the candle on the broker's clock. */
  time: number
  utc: number | null
  /** In the order of the columns. null: not known then. */
  values: (number | null)[]
  /** 1: its label overlaps no other, near 0: many. */
  weight: number | null
}

export interface Dataset {
  basis: Basis
  columns: string[]
  gap: number
  goal: Goal
  /** One page of them, ascending. */
  rows: Row[]
  start: number
  total: number
}

export type Study =
  /** Realized volatility of the last hour, 4 hours and day from M1 candles. */
  | { symbol: string; tool: 'realizedVolatility' }
  /** How volatile periods of 5 to 120 days were, and where the present one stands. */
  | { symbol: string; tool: 'volatilityCones' }
  /** How far the price usually goes until the end of the session, from the same hours of the days before. */
  | { symbol: string; tool: 'expectedMove' }
  /** Daily ranges, and how often highs and lows of days and sessions are reached and swept, by hour and weekday. */
  | { symbol: string; tool: 'sessionStatistics' }
  /** Change, range and ticks by hour, weekday or month. */
  | { season: Season; symbol: string; tool: 'seasonality' }
  /** Trend, range or high volatility, from variance ratios, the Hurst exponent and a hidden Markov model. */
  | { symbol: string; timeframe?: Timeframe; tool: 'regime' }
  /** Correlation of 2 to 12 symbols. */
  | { symbols: string[]; timeframe?: Timeframe; tool: 'correlations'; window?: number }
  /** The eight major currencies against each other, from their pairs with the dollar. */
  | { candles?: number; timeframe?: Timeframe; tool: 'currencyStrength' }
  /** Whether one symbol moves before the other. */
  | { a: string; b: string; most?: number; timeframe?: Timeframe; tool: 'leadLag' }
  /** New highs or lows that only one of two related symbols makes. */
  | { a: string; b: string; timeframe?: Timeframe; tool: 'smtDivergence' }
  /** What all open positions together bet on, by currency. */
  | { tool: 'exposure' }
  /** Market Profile (TPO) of the last days or sessions, with initial balance and single prints. */
  | { days?: number; session?: SessionKind | null; symbol: string; tool: 'marketProfile' }
  /** The average price since a moment, weighted by ticks, with its standard deviation. */
  | { anchor: Anchor; symbol: string; timeframe?: Timeframe; tool: 'anchoredVwap' }
  /** How far trades went against and for the user. Without `trades` those of the account. */
  | { days?: number; tool: 'excursions'; trades?: Trade[] | null }
  /** How likely the user's own loss limits break if the days to come are like those before. Without `trades` those of the account. */
  | { days?: number; horizon?: number; riskPerTrade?: number | null; runs?: number; target?: number | null; tool: 'monteCarlo'; trades?: Trade[] | null; tradesPerDay?: number | null }
  /** Volume profile of the recorded ticks. */
  | { from?: number | null; symbol: string; tool: 'tickProfile' }
  /** Ticks up and down at each price, their difference and imbalances. */
  | { count?: number; step?: number | null; symbol: string; timeframe?: Timeframe; tool: 'footprint' }
  /** How fast ticks come and how wide the spread is. */
  | { count?: number; symbol: string; timeframe?: Timeframe; tool: 'flow' }
  /** Bars made of ticks instead of time. */
  | { count?: number; rule: BarRule; symbol: string; tool: 'tickBars' }
  /** Places with many ticks at once, for bubbles in the chart. */
  | { count?: number; seconds?: number | null; symbol: string; timeframe?: Timeframe; tool: 'bubbles' }
  /** Candles with many ticks that hardly moved the price. */
  | { symbol: string; timeframe?: Timeframe; tool: 'absorption' }
  /** Every sweep of swings, equal highs and lows, and the day before in the chart. */
  | { symbol: string; timeframe?: Timeframe; tool: 'sweeps' }
  /** Ticks up minus ticks down, summed up over each day. */
  | { count?: number; symbol: string; timeframe?: Timeframe; tool: 'cumulativeDelta' }
  /** Price against its average and ticks up against down, over 1, 5 and 15 minutes. */
  | { symbol: string; tool: 'pulse' }
  /** Higher highs and lower lows that cumulative delta, volume or RSI did not follow. */
  | { symbol: string; timeframe?: Timeframe; tool: 'divergences' }
  /** What became of the setups in the chart if each one were a trade with a target, a stop and a time limit. */
  | { candles?: number; profit?: number; stop?: number; symbol: string; timeframe?: Timeframe; tool: 'tripleBarrier' }
  /** What was known when each candle closed, with a label from the future and a split by time. */
  | { count?: number; features?: FeatureGroup[]; from?: number | null; goal?: Goal; start?: number; symbol: string; timeframe?: Timeframe; to?: number | null; tool: 'dataset' }
  /** How the account went trade by trade, and where its profit came from. */
  | { balance?: number | null; days?: number; tool: 'equity'; trades?: Trade[] | null }

/** `None` in it: not enough data to say anything. That is no error. */
export type Studied =
  | { result: RealizedVolatility | null; tool: 'realizedVolatility' }
  | { result: Cones | null; tool: 'volatilityCones' }
  | { result: ExpectedMove | null; tool: 'expectedMove' }
  | { result: SessionStatistics | null; tool: 'sessionStatistics' }
  | { result: Seasonality | null; tool: 'seasonality' }
  | { result: Regime | null; tool: 'regime' }
  | { result: Correlations | null; tool: 'correlations' }
  | { result: Strengths | null; tool: 'currencyStrength' }
  | { result: LeadLag | null; tool: 'leadLag' }
  | { result: Smt | null; tool: 'smtDivergence' }
  | { result: Exposure | null; tool: 'exposure' }
  | { result: MarketProfile | null; tool: 'marketProfile' }
  | { result: AnchoredVwap | null; tool: 'anchoredVwap' }
  | { result: Excursions | null; tool: 'excursions' }
  | { result: MonteCarlo | null; tool: 'monteCarlo' }
  | { result: TickProfile | null; tool: 'tickProfile' }
  | { result: Footprint | null; tool: 'footprint' }
  | { result: Flow | null; tool: 'flow' }
  | { result: TickBars | null; tool: 'tickBars' }
  | { result: Bubbles | null; tool: 'bubbles' }
  | { result: Absorption | null; tool: 'absorption' }
  | { result: Sweeps | null; tool: 'sweeps' }
  | { result: CumulativeDelta | null; tool: 'cumulativeDelta' }
  | { result: Pulse | null; tool: 'pulse' }
  | { result: Divergences | null; tool: 'divergences' }
  | { result: TripleBarrier | null; tool: 'tripleBarrier' }
  | { result: Equity | null; tool: 'equity' }
  | { result: Dataset | null; tool: 'dataset' }

