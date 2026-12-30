// From when on a trade gets one of the automatic tags. Free of state.

export const tagFrames = ['M15', 'H1', 'H4', 'D1'] as const
type Frame = (typeof tagFrames)[number]
export interface TagLimits {
  /** Shorter than this many minutes is a scalp. */
  scalp: number
  /** Minutes after a loss in the same symbol. */
  reentry: number
  /** Times the usual spread. */
  spread: number
  /** Minutes before and after important news. */
  news: number
  /** Whose bias and structure are the trend. */
  trend: Frame
  /** Where setups, premium and volatility are looked up. */
  market: Frame
}
export const usualLimits: TagLimits = { scalp: 15, reentry: 5, spread: 1.5, news: 5, trend: 'H4', market: 'H1' }
export const limitRange = { scalp: [1, 1440], reentry: [1, 1440], spread: [1, 50], news: [1, 240] } as const
export const limitNames = ['scalp', 'reentry', 'spread', 'news'] as const

export const goodLimit = (k: (typeof limitNames)[number], n: unknown): n is number => typeof n === 'number' && n >= limitRange[k][0] && n <= limitRange[k][1]
const isFrame = (x: unknown): x is Frame => (tagFrames as readonly unknown[]).includes(x)
export const goodLimits = (x: TagLimits) => limitNames.every((k) => goodLimit(k, x[k])) && isFrame(x.trend) && isFrame(x.market)
/** All or nothing, like the setup. */
export function readLimits(value: unknown): TagLimits {
  const own = typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : {}
  const read = Object.fromEntries(Object.entries(usualLimits).map(([k, usual]) => [k, k in own ? own[k] : usual])) as unknown as TagLimits
  return goodLimits(read) ? read : usualLimits
}
