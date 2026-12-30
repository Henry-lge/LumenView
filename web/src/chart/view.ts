import { screen } from './screen'
import type { Dash, Market } from './api'
import type { BarStore } from './bars'
import { plainLook, type Look } from './look'
import { indexOf, timeAt } from './scale'

export const theme = {
  background: '#0c1012',
  surface: '#141a1c',
  text: '#98989d',
  bright: '#ebebf0',
  grid: '#1b2124',
  line: '#2c3539',
  label: '#333d42',
  accent: '#4c8dff',
  warn: '#ff9800',
  up: '#089981',
  down: '#f23645',
  upVolume: '#08998152',
  downVolume: '#f2364552',
  crosshair: '#7d8186',
  /** Warns, whatever colour falling candles have. */
  danger: '#f23645',
  /** Lines that only mark something. */
  mark: '#a0a6b2',
  /** Orders: the line, and the words of a purchase, for which the line is too dark. */
  buy: '#2962ff',
  sell: '#f77c80',
  /** The heatmap of the order book, from little to much, and what stands out. */
  heat1: '#0f2747', heat2: '#123a74', heat3: '#1a50a6', heat4: '#2f6fdb', heat5: '#6fa3ff', heatWall: '#ffc46b',
  font: 'Inter, "Segoe UI", system-ui, sans-serif',
}

/** Where the page keeps each of these colours, so that there is one place for them. */
const variables = {
  background: '--chart', surface: '--surface', text: '--muted', bright: '--text', grid: '--grid', line: '--line', label: '--widget', accent: '--blue',
  warn: '--warn', up: '--chart-up', down: '--chart-down', crosshair: '--faint', danger: '--down', mark: '--mark', buy: '--accent', sell: '--sell',
  heat1: '--heat-1', heat2: '--heat-2', heat3: '--heat-3', heat4: '--heat-4', heat5: '--heat-5', heatWall: '--heat-wall',
} as const

/** The build writes #ffffff as #fff. Here two digits for how solid it is may follow, so it has to be the long form. */
export const long = (color: string) => color.trim().replace(/^#([0-9a-f])([0-9a-f])([0-9a-f])$/i, '#$1$1$2$2$3$3')

/** Those who have to draw again with other colours. */
export const themed = new Set<() => void>()

/** Takes the colours of the page. */
export function readTheme(read: (variable: string) => string = (name) => getComputedStyle(document.documentElement).getPropertyValue(name)) {
  for (const [key, name] of Object.entries(variables)) {
    const color = long(read(name))
    if (color) theme[key as keyof typeof variables] = color
  }
  theme.upVolume = `${theme.up}52`
  theme.downVolume = `${theme.down}52`
  themed.forEach((draw) => draw())
}

const parts = (color: string) => [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16))
function luminance(color: string): number {
  const [r, g, b] = parts(color).map((x) => (x <= 10 ? x / 255 / 12.92 : ((x / 255 + 0.055) / 1.055) ** 2.4)) as [number, number, number]
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
/** From 1, the same, to 21, black on white. */
export function contrast(a: string, b: string): number {
  const [low, high] = [luminance(a), luminance(b)].sort((x, y) => x - y) as [number, number]
  return (high + 0.05) / (low + 0.05)
}

/** How different two colours look, brightness and tone together (OKLab). About 1 from black to white. */
export function distance(a: string, b: string): number {
  const lab = (color: string) => {
    const [r, g, b] = parts(color).map((x) => (x <= 10 ? x / 255 / 12.92 : ((x / 255 + 0.055) / 1.055) ** 2.4)) as [number, number, number]
    const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
    const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
    const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
    return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s] as const
  }
  const [x, y] = [lab(a), lab(b)]
  return Math.hypot(x[0] - y[0], x[1] - y[1], x[2] - y[2])
}

/** The app's own light colours, and what stands for them on a light chart. */
const darker: Record<string, string> = {
  '#ebebf0': '#15191c', '#a0a6b2': '#5c646c', '#4fc3d9': '#12869a', '#ff9800': '#c76f00', '#ffd54f': '#a07800', '#9ccc65': '#558b2f', '#f06292': '#d81b60', '#e8c547': '#a08400',
  '#4c8dff': '#2468e0',
}
/** A colour from the palette as it can be seen on this chart. Stored is always the one for the dark theme. */
export const visible = (color: string): string => (luminance(theme.background) > 0.4 ? (darker[color.toLowerCase()] ?? color) : color)

export const fontOf = (size: number, bold = false) => `${bold ? '600 ' : ''}${size}px ${theme.font}`

export type Context = CanvasRenderingContext2D

/** Pixels per candle. */
export const minSpacing = 0.2
export const maxSpacing = 120

/** Where the candles are, left to right. All areas share it. */
export class TimeView {
  width = 0
  /** Pixels per candle. */
  spacing = 8
  /** Candles between the newest one and the right edge, negative when scrolled back. */
  offset = 6

  look: Look = plainLook
  /** The candles of the server. `bars` is what is drawn, often the same. */
  readonly real: BarStore
  /** If other bars are drawn: the last candle in each, see `derive.ts`. null: one bar for each candle. */
  source: number[] | null = null
  /** The first candle in the first bar. */
  begin = 0
  /** The size of a brick, if the bars have one. */
  box = 0
  strokes: { thick: boolean; turn: number }[] = []
  /** Pixels at the bottom of the candles that belong to something else. */
  foot = 0

  constructor(public bars: BarStore, public market: Market) {
    this.real = bars
  }

  x = (index: number) => this.width - (this.bars.length - 1 + this.offset - index) * this.spacing
  index = (x: number) => this.bars.length - 1 + this.offset - (this.width - x) / this.spacing
  time = (index: number) => timeAt(this.bars, this.market.timeframe, index)
  indexOf = (time: number) => {
    const { bars, real, source, market: { timeframe } } = this
    // The newest of the other bars can hold many candles.
    if (source && real.length > 0 && bars.length > 0 && time >= bars.time(bars.length - 1)) return bars.length - 1 + Math.max(0, indexOf(real, timeframe, time) - real.length + 1)
    return indexOf(bars, timeframe, time)
  }

  /** Between two candles, for lines drawn by hand. Other drawings lie on a candle. */
  fineTime = (index: number) => {
    const from = this.time(Math.floor(index))
    return Math.round(from + (this.time(Math.floor(index) + 1) - from) * (index - Math.floor(index)))
  }
  fineIndex = (time: number) => {
    const at = this.indexOf(time)
    const from = this.time(at)
    const to = this.time(at + 1)
    return at + (to > from ? Math.min(0.999, Math.max(0, (time - from) / (to - from))) : 0)
  }

  /** Visible positions, one more on each side. They can lie outside the candles. */
  range(): [number, number] {
    return [Math.floor(this.index(0)) - 1, Math.ceil(this.index(this.width)) + 1]
  }

  /** Visible candles. Empty if the second is smaller. */
  visible(): [number, number] {
    const [from, to] = this.range()
    return [Math.max(0, from), Math.min(this.bars.length - 1, to)]
  }

  /** Keeps the candle at `x` where it is. */
  zoom(factor: number, x: number) {
    const at = this.index(x)
    this.spacing = Math.min(maxSpacing, Math.max(minSpacing, this.spacing * factor))
    this.offset = at - (this.bars.length - 1) + (this.width - x) / this.spacing
    this.clamp()
  }

  pan(pixels: number) {
    this.offset -= pixels / this.spacing
    this.clamp()
  }

  clamp() {
    // Before the first layout there is nothing to keep in view.
    if (this.width === 0) return
    const seen = Math.min(3, this.bars.length)
    this.offset = Math.min(this.width / this.spacing - seen, Math.max(this.offset, seen - this.bars.length))
  }
}

/** An area with its own price scale. */
export class Area {
  top = 0
  height = 0
  auto = true
  min = 0
  max = 1
  digits = 2
  /** Equal steps in percent look equally high. */
  logarithmic = false
  inverted = false

  /** `study` is null for the candles. `weight` is its share of the height. */
  constructor(readonly study: string | null, public weight: number) {}

  /** Prices below 0 have no logarithm. */
  private get log() {
    return this.logarithmic && this.min > 0
  }

  y = (price: number) => {
    const { log, min, max } = this
    const share = log ? Math.log(max / Math.max(price, min * 1e-6)) / Math.log(max / min) : (max - price) / (max - min)
    return this.top + (this.inverted ? 1 - share : share) * this.height
  }

  price = (y: number) => {
    const { log, min, max } = this
    const share = this.inverted ? 1 - (y - this.top) / this.height : (y - this.top) / this.height
    return log ? max * (min / max) ** share : max - share * (max - min)
  }

  /** Shows what lies between two heights. */
  private show(top: number, bottom: number) {
    const [a, b] = [this.price(top), this.price(bottom)]
    if (!Number.isFinite(a) || !Number.isFinite(b) || a === b) return
    this.auto = false
    this.max = Math.max(a, b)
    this.min = Math.min(a, b)
  }

  /** Moves the prices down by some pixels. */
  shift(pixels: number) {
    this.show(this.top - pixels, this.top + this.height - pixels)
  }

  /** Shows more prices with a factor above 1. */
  stretch(factor: number) {
    const middle = this.top + this.height / 2
    const half = (this.height / 2) * factor
    this.show(middle - half, middle + half)
  }

  /** Shows this range, with some room `above` and `below` it on the screen, as parts of the range. */
  fit(low: number, high: number, below: number, above = 0.08) {
    if (!Number.isFinite(low) || !Number.isFinite(high)) return
    if (low === high) {
      const some = Math.abs(low) * 0.001 || 1
      low -= some
      high += some
    }
    const [over, under] = this.inverted ? [below, above] : [above, below]
    if (this.logarithmic && low > 0) {
      const factor = high / low
      this.max = high * factor ** over
      this.min = low / factor ** under
      return
    }
    const range = high - low
    this.max = high + range * over
    this.min = low - range * under
  }
}

/** Something on the chart that can be dragged or clicked. */
export interface Grip {
  cursor: string
  /** The cursor while dragging, if it changes. */
  moving?: string
  move?(at: Point): void
  /** `moved` is false for a click. */
  end?(moved: boolean): void
  cancel?(): void
}

export interface Point { x: number; y: number; area: Area; shift?: boolean; touch?: boolean }

/** Draws over the candles and takes the pointer first. */
export interface Layer {
  paint(ctx: Context, area: Area, view: TimeView): void
  grip(at: Point, view: TimeView): Grip | null
}

export function setDash(ctx: Context, dash: Dash | string, width = 1) {
  ctx.setLineDash(dash === 'dashed' ? [5 * width, 4 * width] : dash === 'dotted' ? [width, 3 * width] : [])
}

/** Puts a line one pixel wide on whole pixels of the screen. */
export function crisp(value: number): number {
  const ratio = screen.ratio
  return (Math.floor(value * ratio) + 0.5) / ratio
}

/** Dark or light text, whichever stands out. */
export function readable(color: string): string {
  const hex = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})/i.exec(color)
  if (!hex) return '#ffffff'
  const [r, g, b] = hex.slice(1).map((h) => parseInt(h, 16)) as [number, number, number]
  return r * 0.299 + g * 0.587 + b * 0.114 > 130 ? '#0a0d0f' : '#ffffff'
}
