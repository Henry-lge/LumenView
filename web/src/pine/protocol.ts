// What the page and the Pine worker say to each other. The Rust side
// (crates/pine) produces the same shapes as JSON.

/** Six numbers per bar: time (ms, server clock), open, high, low, close, tick volume. */
export type PackedBars = Float64Array<ArrayBuffer>
export const barFields = 6

export interface Candle { time: number; open: number; high: number; low: number; close: number; volume?: number }

export interface Market {
  symbol: string
  description: string
  mintick: number
  /** As Pine writes it: "1", "60", "1D". */
  timeframe: string
  /** For `chart.bg_color` and `chart.fg_color`, as #rrggbb. */
  background?: string
  foreground?: string
}

export type Value = number | string | boolean

export interface InputSpec {
  key: string
  title: string
  type: 'int' | 'float' | 'bool' | 'string' | 'source' | 'color' | 'price' | 'time' | 'session' | 'timeframe' | 'symbol' | 'text_area'
  defval: Value
  min?: number
  max?: number
  step?: number
  options?: string[]
  /** What the options are called, if not by themselves. */
  names?: Record<string, string>
  group?: string
  inline?: string
  tooltip?: string
}

export interface Prepared {
  title: string
  shorttitle: string
  overlay: boolean
  precision: number | null
  strategy: boolean
  /** What `strategy(...)` declares, with Pine's defaults for the rest. */
  properties: Record<string, Value> | null
  inputs: InputSpec[]
}

/** A colour per bar: an index into `palette`, -1 for none. Colours are "#rrggbbaa". */
export interface Colors {
  palette: string[]
  at: number[]
}

export type Dash = 'solid' | 'dashed' | 'dotted'

interface PlotBase {
  title: string
  /** Bars the plot is shifted to the right. */
  offset: number
  pane: boolean
  priceScale: boolean
  legend: boolean
  dataWindow: boolean
  overlay: boolean
}

export interface LinePlot extends PlotBase {
  kind: 'line' | 'area' | 'step' | 'histogram' | 'columns' | 'circles' | 'cross'
  /** One per bar, null for `na`. */
  values: (number | null)[]
  /** The line goes on across bars without a value. */
  bridged: boolean
  color: string
  colors: Colors | null
  width: number
  dash: Dash
  base: number
}

export interface CandlePlot extends PlotBase {
  kind: 'candle' | 'bar'
  open: (number | null)[]
  high: (number | null)[]
  low: (number | null)[]
  close: (number | null)[]
  color: string
  colors: Colors | null
  wicks: Colors | null
  borders: Colors | null
}

export interface ShapePlot extends PlotBase {
  kind: 'shape'
  /** A `label.style_*` name without the prefix, or "none" for text only. */
  shape: string
  location: 'abovebar' | 'belowbar' | 'top' | 'bottom' | 'price'
  text: string
  size: string
  /** Bars that show the shape, with its height for location "price". */
  marks: { bar: number; price: number; color: string | null; textColor: string | null }[]
}

export type Plot = LinePlot | CandlePlot | ShapePlot

export interface Level {
  title: string
  price: number
  color: string
  dash: Dash
  width: number
  visible: boolean
}

export interface FillSpec {
  title: string
  /** Indices into `plots`, or into `levels` with `levels: true`. */
  from: number
  to: number
  levels: boolean
  color: string | null
  colors: Colors | null
  gradient: { top: (number | null)[]; bottom: (number | null)[]; topColors: Colors; bottomColors: Colors } | null
}

/** Colours behind bars, or of the chart's bars. Later ones lie on top. */
export interface Tint { colors: Colors; offset: number; overlay: boolean }

interface Where { bars: boolean; overlay: boolean }
export interface Line extends Where {
  x1: number; y1: number; x2: number; y2: number
  extend: string; color: string | null; style: string; width: number
}
export interface Box extends Where {
  left: number; top: number; right: number; bottom: number
  extend: string; background: string | null; border: string | null; borderWidth: number; borderStyle: string
  text: string; textColor: string | null; textSize: string; hAlign: string; vAlign: string; wrap: boolean; bold: boolean
}
export interface Label extends Where {
  x: number; y: number; yloc: string; text: string; style: string
  color: string | null; textColor: string | null; size: string; align: string; tooltip: string; bold: boolean
}
export interface Polyline extends Where {
  points: [number, number][]; curved: boolean; closed: boolean
  color: string | null; fill: string | null; style: string; width: number
}
export interface Cell {
  text: string; color: string | null; background: string | null; hAlign: string; vAlign: string
  size: string; tooltip: string; bold: boolean; width: number; height: number
}
export interface Table {
  overlay: boolean; position: string; columns: number; rows: number
  background: string | null; frame: string | null; frameWidth: number; border: string | null; borderWidth: number
  /** Row by row. */
  cells: Cell[]
  merged: [number, number, number, number][]
}

/** Money is in the currency of the symbol's price. */
export interface Summary {
  initialCapital: number; netProfit: number; netProfitPct: number
  /** Of the position that is still open. */
  openProfit: number
  grossProfit: number; grossLoss: number; profitFactor: number | null; commission: number
  /** Closed ones only, as all the numbers about trades. */
  trades: number
  wins: number; losses: number; winPct: number; avgTrade: number; avgWin: number; avgLoss: number
  maxDrawdown: number; maxDrawdownPct: number; sharpe: number | null; sortino: number | null
  buyHold: number; buyHoldPct: number; marginCalls: number
  /** Units held: above 0 long, below 0 short. */
  position: number
  avgPrice: number | null
}
/** How a strategy would have traded. */
export interface Tested {
  summary: Summary
  /** Account value at the close of each candle. */
  equity: number[]
  /** Oldest first, then those still open. */
  trades: Trade[]
  fills: Fill[]
}
export interface Trade {
  long: boolean; qty: number; entryId: string; entryTime: number; entryPrice: number
  exit: { id: string; time: number; price: number } | null
  profit: number; profitPct: number; commission: number
}
/** `qty` is above 0 when bought and below 0 when sold. */
export interface Fill { time: number; price: number; qty: number; label: string; exit: boolean }

/** An `alert()` call, or an `alertcondition()` that holds. Only of the newest candles. */
export interface Alert {
  /** The candle it belongs to, and whether that one is complete. */
  time: number
  closed: boolean
  line: number
  condition: boolean
  title: string
  message: string
  freq: string
}

export interface Result {
  plots: Plot[]
  levels: Level[]
  fills: FillSpec[]
  backgrounds: Tint[]
  barColors: Tint[]
  lines: Line[]
  boxes: Box[]
  labels: Label[]
  polylines: Polyline[]
  linefills: { a: Line; b: Line; color: string | null }[]
  tables: Table[]
  warnings: string[]
  tested: Tested | null
  alerts: Alert[]
  /** What it wrote with `log.*`, newest last. */
  logs: string[]
}

/** Another symbol or timeframe a script reads with `request.security`. */
export interface SeriesKey { symbol: string; timeframe: string }

export interface ScriptFault { line: number; message: string }

export type Job =
  | { kind: 'prepare'; source: string; market: Market | null }
  | {
      kind: 'run'; source: string; market: Market; inputs: Record<string, Value>
      /** The user's changes to a strategy's `properties`. */
      properties: Record<string, Value>
      /** The server's clock, in Unix milliseconds. */
      now: number
      bars: PackedBars; series: { key: SeriesKey; bars: PackedBars }[]
      /** Only how a strategy did, for trying many settings. */
      brief?: boolean
      /** Only what the variables hold at the candle of this time. */
      inspect?: number
    }
  /** All the engine knows by name. */
  | { kind: 'names' }

export interface Name { name: string; /** Missing for a value. */ params?: string[] }

export interface Inspected {
  /** Of the candle. The script may have stopped at an earlier one than asked for. */
  time: number
  variables: { name: string; line: number; value: string; /** At the candle before. */ before: string | null }[]
  /** Why it stopped there. */
  fault: ScriptFault | null
}

export type Outcome =
  | { kind: 'prepared'; prepared: Prepared }
  | { kind: 'result'; result: Result }
  /** The answer to a brief run. */
  | { kind: 'scored'; summary: Summary }
  | { kind: 'inspected'; inspected: Inspected }
  | { kind: 'names'; names: Name[] }
  /** The script needs these series first; run it again with them. */
  | { kind: 'needs'; series: SeriesKey[] }
  | { kind: 'fault'; fault: ScriptFault }
  /** The engine gave up, for example without memory left. Never from the engine itself. */
  | { kind: 'crashed'; why: string }

export type Request = { id: number; job: Job }
export type Response = { id: number; outcome: Outcome }
