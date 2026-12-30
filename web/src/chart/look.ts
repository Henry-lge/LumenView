/** How the prices are drawn. */
export const styles = [
  'candles', 'hollow', 'heikinAshi', 'bars', 'line', 'area', 'baseline', 'renko', 'range', 'ticks', 'volume', 'lineBreak', 'kagi', 'pointFigure',
  'footprint', 'marketProfile',
] as const
export type ChartStyle = (typeof styles)[number]

/** These follow the price or the volume and not the clock, so they have a size instead of a duration. */
const byPrice: readonly ChartStyle[] = ['renko', 'range', 'ticks', 'volume', 'lineBreak', 'kagi', 'pointFigure']
export const isByPrice = (style: ChartStyle) => byPrice.includes(style)
/** Line break counts lines, all others need a size. */
export const hasBox = (style: ChartStyle) => isByPrice(style) && style !== 'lineBreak' && !isCounted(style)
/** Bars that end after so many ticks or so much volume. */
export const isCounted = (style: ChartStyle) => style === 'volume' || style === 'ticks'
/** These need to know what happened at each price, which the page asks for. */
export const flows = ['footprint', 'marketProfile'] as const satisfies readonly ChartStyle[]
export const isFlow = (style: ChartStyle) => (flows as readonly ChartStyle[]).includes(style)
/** The menu shows them in groups. */
export const byTime = styles.filter((s) => !isByPrice(s) && !isFlow(s))
export const byMove = styles.filter(isByPrice)
/** Bars of the same volume, made of the candles of a minute. */
export const isByVolume = (style: ChartStyle) => style === 'volume'

export const scaleModes = ['linear', 'percent', 'log'] as const
export type ScaleMode = (typeof scaleModes)[number]

export interface Look {
  style: ChartStyle
  /**
   * The size of a brick, a range or a turn, as a price, or the volume of a bar.
   * 0 follows how far the candles usually go, or how much volume they usually have.
   */
  box: number
  scale: ScaleMode
  /** High prices at the bottom. */
  inverted: boolean
  /** The values of the candle beside the pointer. */
  tip: boolean
}

export const plainLook: Look = { style: 'candles', box: 0, scale: 'linear', inverted: false, tip: true }

/** Takes what it understands, the standard for everything else. */
export function readLook(value: unknown): Look {
  const saved = typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : {}
  return {
    style: styles.find((s) => s === saved.style) ?? 'candles',
    box: typeof saved.box === 'number' && Number.isFinite(saved.box) && saved.box > 0 ? saved.box : 0,
    scale: scaleModes.find((s) => s === saved.scale) ?? 'linear',
    inverted: saved.inverted === true,
    tip: saved.tip !== false,
  }
}
