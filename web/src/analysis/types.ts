import type { Timeframe } from '../core/feed'
import type { Side } from '../core/trade'

// What crates/analysis answers. Times are Unix milliseconds on the server's
// clock, null means unknown.

export type Direction = 'up' | 'flat' | 'down'
export type Bias = 'bullish' | 'neutral' | 'bearish'
export type StructureState = 'bullish' | 'bearish' | 'ranging'
export type Location = 'premium' | 'equilibrium' | 'discount'
export type Grade = 'low' | 'normal' | 'high'
export type Session = 'asia' | 'london' | 'newYork' | 'overlap'
export type Killzone = 'asia' | 'londonOpen' | 'newYorkOpen' | 'londonClose'
export type LevelKind = 'previousDay' | 'previousWeek' | 'asia' | 'london' | 'newYork' | 'equal' | 'swing'
export type Check = 'htfBias' | 'sweep' | 'choch' | 'zone' | 'volume' | 'session'
export type SetupKind = 'sweepChochOrderBlock' | 'fvgRetest' | 'rangePlay'

export interface Break { kind: 'bos' | 'choch'; direction: Direction; price: number; time: number; from: number }
export interface Swing { time: number; price: number; high: boolean; label: 'hh' | 'hl' | 'lh' | 'll' | null }

/** Above 0 if it lies higher than the price. */
export interface Distance { pips: number; atr: number | null }

export interface Zone {
  kind: 'orderBlock' | 'fairValueGap'
  direction: Direction
  top: number
  bottom: number
  time: number
  /** 0 to 10 */
  strength: number
  touches: number
  distance: Distance | null
}

export interface Level {
  kind: LevelKind
  high: boolean
  price: number
  time: number
  state: 'open' | 'testing' | 'swept' | 'broken'
  reached: number | null
  /** Since when the price stays beyond. Later than `reached` if it was swept before. */
  broken: number | null
  distance: Distance | null
}

export interface Range { high: number; low: number; mid: number; location: Location | null }

export interface Profile {
  from: number
  to: number
  poc: number
  vah: number
  val: number
  bottom: number
  step: number
  rows: number[]
  /** Little volume between two busy areas. */
  low: { top: number; bottom: number }[]
}

export interface SessionProfile { kind: Session; profile: Profile }

export interface Row {
  timeframe: Timeframe
  trend: Direction | null
  structure: StructureState | null
  lastBreak: Break | null
  volume: Grade | null
  volumeRatio: number | null
  bias: Bias | null
}

export interface Plan {
  entry: number
  stop: number
  target: number
  stopDistance: Distance
  targetDistance: Distance
  reward: number
}

export interface Note {
  time: number
  kind: 'swept' | 'broken' | 'bos' | 'choch' | 'spreadHigh' | 'setupActive'
  timeframe: Timeframe | null
  level: LevelKind | null
  high: boolean | null
  direction: Direction | null
  price: number | null
}

export interface Analysis {
  revision: string
  symbol: string
  timeframe: Timeframe
  digits: number
  unit: 'pips' | 'points'
  price: number | null
  data: {
    quality: 'live' | 'delayed' | 'gaps' | 'closed'
    missing: number
    spread: number | null
    spreadOfAtr: number | null
    spreadRatio: number | null
    spreadLight: 'green' | 'yellow' | 'red' | null
    clock: boolean
    session: Session | null
    /** All that are open now. */
    open: Session[]
    spreadLimit: number
    sessions: { kind: Session; from: number; to: number }[]
  }
  matrix: Row[]
  bias: { bias: Bias; agree: number; known: number; location: Location | null; momentum: Direction | null }
  structure: {
    state: StructureState | null
    bos: Break | null
    choch: Break | null
    range: Range | null
    rangeWidth: Distance | null
    swings: Swing[]
    swingHigh: Distance | null
    swingLow: Distance | null
    nextZone: Zone | null
    divergence: Direction | null
  }
  levels: Level[]
  tickVolume: {
    ratio: number | null
    grade: Grade | null
    vwap: number | null
    vwapDistance: Distance | null
    pocDistance: Distance | null
    vahDistance: Distance | null
    valDistance: Distance | null
    profile: Profile | null
    sessionProfile: SessionProfile | null
    spike: { price: number; time: number; ratio: number } | null
    divergence: Direction | null
    delta: number | null
  }
  volatility: {
    atr: { timeframe: Timeframe; price: number; pips: number }[]
    dayExpected: number | null
    dayRange: number | null
    dayUsed: number | null
    dayHigh: number | null
    dayLow: number | null
    regime: Grade | null
  }
  setup: {
    state: 'active' | 'watch' | 'none' | 'noTrade'
    reasons: ('spread' | 'noLiveData' | 'dailyLoss' | 'maxLoss')[]
    side: Side | null
    kind: SetupKind | null
    score: number
    checks: { check: Check; met: boolean | null; weight: number }[]
    plan: Plan | null
  }
  risk: {
    currency: string
    percent: number | null
    money: number | null
    lots: number | null
    lotsProblem: 'missing' | 'notComputable' | 'tooSmall' | null
    dailyLeft: number | null
    dailySet: boolean
    dailyLimit: number | null
    dailyFrom: number | null
    maxLeft: number | null
    maxSet: boolean
    maxLimit: number | null
  }
  log: Note[]
}

export interface Overlays {
  revision: string
  symbol: string
  timeframe: Timeframe
  /** The candle of the last value in the three lists, one per candle. */
  end: number
  /** Candles of the two averages. Their names stay as they were. */
  averages: [number, number]
  ema50: (number | null)[]
  ema200: (number | null)[]
  vwap: (number | null)[]
  sessions: { kind: Session; from: number; to: number; high: number; low: number; complete: boolean }[]
  levels: Level[]
  zones: Zone[]
  swings: Swing[]
  breaks: Break[]
  range: Range | null
  rangeFrom: number | null
  /** Where a pullback in the trend is awaited, and the move it is measured on. */
  ote: { direction: Direction; from: number; to: number; high: number; low: number; top: number; bottom: number; middle: number; reached: number | null; inside: boolean; deepest: number } | null
  killzones: {
    ranges: { kind: Killzone; from: number; to: number; high: number | null; low: number | null; complete: boolean }[]
    now: { kind: Killzone; from: number; to: number } | null
    next: { kind: Killzone; from: number; to: number } | null
  } | null
  profile: Profile | null
  sessionProfile: SessionProfile | null
  dayFrom: number | null
  dayHigh: number | null
  dayLow: number | null
}
