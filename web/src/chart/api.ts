// What the chart offers to everything that draws on it: Pine Script, orders,
// drawing tools. The chart draws and reports; whoever adds something owns it.
//
// Times are Unix milliseconds on the server's clock, see docs/core-api.md.
// Colours are CSS colours, `null` draws nothing.

import type { Frame } from '../core/frames'

export interface Market {
  symbol: string
  timeframe: Frame
  digits: number
}

/** Numbers per bar in `Bars.packed`: time, open, high, low, close, tick volume. */
export const barFields = 6

/** The loaded candles, ascending. Positions shift when older ones arrive. */
export interface Bars {
  readonly length: number
  time(i: number): number
  open(i: number): number
  high(i: number): number
  low(i: number): number
  close(i: number): number
  volume(i: number): number
  /** The last bar that begins at or before `time`, -1 before the first. */
  find(time: number): number
  /** A copy, `barFields` numbers per bar. */
  packed(): Float64Array<ArrayBuffer>
}

export interface ChartEvents {
  /** Another symbol or timeframe. The bars are empty until `bars` reports 'loaded'. */
  market: Market
  /**
   * 'loaded': the first candles are here. 'older': more came in front of them.
   * 'live': the newest ones changed, at most ten times a second.
   */
  bars: 'loaded' | 'older' | 'live'
  /** The candle under the pointer, null outside. */
  hover: { index: number; time: number; price: number } | null
  /** A right click on the candles. Without a listener the browser's own menu opens. */
  menu: PlaceEvent
  /** A click on the "+" at the price axis. It only shows while someone listens. */
  plus: PlaceEvent
  /** The user no longer wants this symbol to be compared. */
  uncompare: string
  /** A click on the candles, `time` is that of the candle. While someone listens nothing else hears it. */
  pick: PlaceEvent
  /** A click on one of the `areas` of a study. A line or a drawing there comes first. */
  area: PlaceEvent & { study: string; id: string }
  /** The ring of a study was dragged to the candle of this time. */
  ring: { study: string; time: number }
}

export interface PlaceEvent {
  /** Rounded to the symbol's digits. */
  price: number
  time: number
  /** Where a menu can open, as `clientX` and `clientY`. */
  x: number
  y: number
  /** The line under the pointer. */
  line: Line | null
  /** Back to the newest candles, with the usual size and scale. */
  reset: () => void
}

export interface Chart {
  readonly market: Market
  readonly bars: Bars
  /** Whether the server has nothing older than the first bar. */
  readonly complete: boolean
  on<K extends keyof ChartEvents>(event: K, listener: (value: ChartEvents[K]) => void): () => void
  /** Candles of any symbol and timeframe from `from` on, for `request.security`. */
  load(symbol: string, timeframe: Frame, from: number): Promise<Bars>
  /** Removed with the chart. A change of market empties a study but keeps it. */
  addStudy(options: StudyOptions): Study
  /** Removed with the chart. A change of market keeps it, so its owner has to remove it. */
  addLine(options: LineOptions): Line
}

// Studies

export interface StudyOptions {
  /** Stays the same for as long as the study exists. */
  id: string
  title: string
  /** 'price' draws over the candles, 'own' in an area of its own below. */
  area: 'price' | 'own'
  /** Digits of its values; without it those of the symbol, or as many as useful. */
  precision?: number
  /** Writes its values, on the axis or in the legend. Without it they are plain numbers. */
  format?: (value: number, axis: boolean) => string
  /** Shown beside the title as long as there is no problem. Its button for settings then stays visible. */
  note?: string
  /** Height of an own area against that of the candles, a third if not given. */
  weight?: number
  /** Buttons in the legend. Without a handler there is no button. */
  onSettings?: () => void
  onVisible?: (visible: boolean) => void
  onRemove?: () => void
}

/** Without a colour it is only a text. */
export interface Remark {
  text: string
  color: string | null
  /** It names the plot with this title, so the value stands beside it. */
  names?: true
  /** Opens the settings, with this as its hint. */
  opens?: string
}

export type StudyStatus =
  | { kind: 'computing' | 'ready' }
  | { kind: 'error'; message: string }
  /** What it needs does not come. No mistake, so it is said calmly: `short` at the title, the rest where the lines would be. */
  | { kind: 'missing'; short: string; message: string; more: string; onRemove: () => void }

export interface Study {
  readonly id: string
  /** Replaces everything the study shows. */
  draw(content: StudyContent): void
  /** Shown next to the title. The last content stays. */
  setStatus(status: StudyStatus): void
  setTitle(title: string): void
  setVisible(visible: boolean): void
  remove(): void
}

/**
 * Positions called `bar` count from the bar that begins at `start`, so the
 * content stays in place when older candles arrive. They may lie beyond the
 * newest bar.
 */
export interface StudyContent {
  /** Beside the values in the legend: a few words, and a badge whose hint explains it. */
  note?: { text: string; badge: string; hint: string }
  /** Behind the values in the legend: what a colour stands for. */
  remarks?: Remark[]
  start: number
  plots?: Plot[]
  levels?: Level[]
  fills?: Fill[]
  backgrounds?: Tint[]
  /** Colours for the chart's own candles. */
  barColors?: Tint[]
  lines?: Segment[]
  boxes?: Box[]
  labels?: Label[]
  polylines?: Polyline[]
  linefills?: { a: Segment; b: Segment; color: string | null }[]
  tables?: Table[]
  /** Circles as large on every scale. */
  dots?: Dot[]
  /** Orders a strategy filled, as arrows at the exact price. */
  trades?: Trade[]
  /** Bars that lie at the right edge, for example a volume profile. */
  histograms?: Histogram[]
  /** Along the bottom of the area, each with its name above. */
  strips?: Strip[]
  /** Places a click opens something for, see `ChartEvents.area`. */
  areas?: Hot[]
  /** A ring at a candle that the user can drag to another one, see `ChartEvents.ring`. */
  ring?: Ring
  /** Sizes by time and price, behind everything else. */
  heat?: Heat
}

/** All times in milliseconds on the server's clock, not bound to candles. */
export interface Heat {
  /** How sure the order book is, for whoever reads the chart. Steps are certain only while it is `live`. */
  state: string
  cells: { from: number; to: number; top: number; bottom: number; color: string }[]
  /** Where the recording begins. All before it is hatched if `hatched`. null: there is none yet. */
  since: number | null
  hatched: boolean
  /** Said in the hatched part, with the time of day in the zone of the axis. */
  note: (since: string) => string
  /** Behind the last cell. null: walls are not its matter. */
  names: { price: number; at: number; text: string; color: string }[] | null
}

/** From the first to the last bar, both counted like `bar`. */
export interface Strip { from: number; to: number; text: string; color: string }

export interface Ring { time: number; /** Below the candle, otherwise above. */ below: boolean; color: string }

/** Bars from `left` to `right`, and two prices. */
export interface Hot { id: string; left: number; right: number; top: number; bottom: number }

export interface Dot {
  time: number
  price: number
  /** In pixels. */
  radius: number
  color: string
  /** A part of it, clockwise from the top, in another colour. */
  part: { share: number; color: string } | null
  /** Filled with the whole colour. Usually the candle shows through. */
  solid?: boolean
  /** Inside, if there is room. */
  text: string
}

/** A colour per bar: an index into `palette`, -1 for none. */
export interface Colors {
  palette: string[]
  at: ArrayLike<number>
}

export type Dash = 'solid' | 'dashed' | 'dotted'

/** One number per bar. `null` and NaN are gaps. */
export type Values = ArrayLike<number | null>

interface PlotBase {
  title: string
  /** Bars the plot is shifted to the right. */
  offset: number
  /** Whether it is drawn at all, has a label on the price axis, and a value in the legend. */
  pane: boolean
  priceScale: boolean
  legend: boolean
  /** Over the candles, even if the study has its own area. */
  overlay: boolean
}

export interface LinePlot extends PlotBase {
  kind: 'line' | 'area' | 'step' | 'histogram' | 'columns' | 'circles' | 'cross'
  values: Values
  /** The line goes on across gaps. */
  bridged: boolean
  color: string
  colors: Colors | null
  width: number
  dash: Dash
  /** Where columns and areas begin. */
  base: number
}

export interface CandlePlot extends PlotBase {
  kind: 'candle' | 'bar'
  open: Values
  high: Values
  low: Values
  close: Values
  color: string
  colors: Colors | null
  wicks: Colors | null
  borders: Colors | null
}

export interface ShapePlot extends PlotBase {
  kind: 'shape'
  /** A shape as in Pine's `label.style_*` without the prefix, "none" for text only. */
  shape: string
  location: 'abovebar' | 'belowbar' | 'top' | 'bottom' | 'price'
  text: string
  size: string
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

export interface Fill {
  /** Indices into `plots`, or into `levels` with `levels: true`. */
  from: number
  to: number
  levels: boolean
  color: string | null
  colors: Colors | null
  gradient: { top: Values; bottom: Values; topColors: Colors; bottomColors: Colors } | null
}

export interface Tint { colors: Colors; offset: number; overlay: boolean }

/**
 * Horizontal bars over the price, fixed to the right edge of the window and
 * below the candles. They follow the price scale but do not change it.
 */
export interface Histogram {
  overlay: boolean
  /** Share of the area's width that the longest bar takes, above 0 up to 1. */
  width: number
  /**
   * The size of a bar as long as `width`, default the largest of `bars`. Two
   * histograms with the same one can be compared.
   */
  max?: number
  /** Later ones lie on top. Bars that touch show a thin gap if there is room. */
  bars: HistogramBar[]
  /** Lines at a price with a text at the right edge, over the bars. */
  marks?: HistogramMark[]
}

export interface HistogramBar {
  top: number
  bottom: number
  /** In any unit, for example the volume. */
  size: number
  color: string
}

export interface HistogramMark {
  price: number
  /** For example "POC", '' for none. */
  label: string
  color: string
  dash: Dash
  width: number
  /** Across the whole chart, otherwise as wide as the longest bar can be. */
  across: boolean
}

/** `bars` tells whether x counts bars or is a time. */
interface Placed { bars: boolean; overlay: boolean }

export interface Segment extends Placed {
  x1: number; y1: number; x2: number; y2: number
  /** 'none', 'left', 'right' or 'both' */
  extend: string
  color: string | null
  /** 'solid', 'dashed', 'dotted', 'arrow_left', 'arrow_right' or 'arrow_both' */
  style: string
  width: number
}

export interface Box extends Placed {
  left: number; top: number; right: number; bottom: number
  extend: string
  background: string | null; border: string | null; borderWidth: number; borderStyle: string
  text: string; textColor: string | null; textSize: string
  hAlign: string; vAlign: string; wrap: boolean; bold: boolean
}

export interface Label extends Placed {
  x: number; y: number
  /** 'price', 'abovebar' or 'belowbar' */
  yloc: string
  text: string; style: string; color: string | null; textColor: string | null
  size: string; align: string; tooltip: string; bold: boolean
}

export interface Polyline extends Placed {
  points: [number, number][]
  curved: boolean; closed: boolean
  color: string | null; fill: string | null; style: string; width: number
}

export interface Cell {
  text: string; color: string | null; background: string | null
  hAlign: string; vAlign: string; size: string; tooltip: string; bold: boolean
  /** Percent of the area, 0 fits the text. */
  width: number; height: number
}

export interface Table {
  overlay: boolean
  /** 'top_left' to 'bottom_right' */
  position: string
  columns: number; rows: number
  background: string | null
  frame: string | null; frameWidth: number
  border: string | null; borderWidth: number
  /** Row by row. */
  cells: Cell[]
  /** Start column and row, end column and row. */
  merged: [number, number, number, number][]
}

export interface Trade {
  time: number
  price: number
  /** Above 0 bought, below 0 sold. */
  qty: number
  label: string
  /** Whether it closed a position. */
  exit: boolean
}

// Lines at a price, for positions and orders

export interface LineOptions {
  price: number
  color: string
  dash: Dash
  /** On the line, for example "SL · 10,3 Pips". Each " · " begins a new field. The line can be taken here, too. */
  label: string
  /** More fields after the label, from left to right. Default none. */
  parts?: LinePart[]
  /**
   * 'draft': not sent yet, always dashed.
   * 'waiting': sent but not answered yet, pale and fixed. Default 'normal'.
   */
  state?: 'normal' | 'draft' | 'waiting'
  /** Fills the label with the colour of the line. A line in the hand is always filled. */
  filled?: boolean
  /** Of the first field of a label that is not filled. Default the colour of the line. */
  text?: string
  /** Shades the way to another price, from the newest candle to the right edge. */
  zone?: number
  /** A faint line where it was before. */
  before?: number
  /** Lets the user drag the line. */
  drag?: LineDrag
  /** Adds a cross after the last field. */
  onClose?: () => void
}

/** A field on a line. Without `onClick` and `pull` it only shows its text. */
export interface LinePart {
  /** Unique on its line. A part that is being pulled keeps going if `set` brings the same one. */
  id: string
  text: string
  /** Of the text. Default the colour of the line, on a `background` dark or light. */
  color?: string
  /** Default the background of the chart. */
  background?: string
  /** Shown when the pointer rests on it. */
  title?: string
  onClick?: () => void
  /**
   * Pulls a new line off this one, for example a stop loss. The chart shows it
   * while the user drags and until `onDrop` settles. `onDrop` then adds the
   * real line. A press that hardly moves is a click.
   */
  pull?: LineDrag & { color: string }
}

export interface DragKeys {
  shift: boolean
}

export interface LineDrag {
  /**
   * While dragging, also when Shift changes. The price is rounded to the
   * symbol's digits. Returns the text for the label. Other lines may be `set`
   * here, everything is drawn together in the next frame. The dragged line
   * itself stays with the pointer, its `price` counts again afterwards.
   */
  onMove?: (price: number, keys: DragKeys) => string | void
  /**
   * The user let go. Until the promise settles the line waits where it was
   * dropped, then it shows `price` again: set that once the server agrees.
   * Letting go at the old price is a cancel.
   */
  onDrop: (price: number, keys: DragKeys) => void | Promise<void>
  /** Given up with Escape or a second finger. Puts back what `onMove` changed. */
  onCancel?: () => void
}

export interface Line {
  /** Changes only what is given. */
  set(options: Partial<LineOptions>): void
  remove(): void
}
