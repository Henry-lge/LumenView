import { type Hours, usualHours } from '../analysis/hours'
import type { Analysis } from '../analysis/types'
import { newsFor, type Release } from '../calendar/news'
import type { Side } from '../core/trade'
import { type TagLimits, usualLimits } from './limits'
import { sessionAt, type Trade } from './trades'

// What a trade was like, found without the user. Free of state. Tags are codes
// here and on disk, their names are in tagWords.ts.

/** Seen in the trade itself, so every trade has them, old ones too. */
export const ownTags = ['asia', 'london', 'overlap', 'newYork', 'scalp', 'overnight', 'inParts', 'addedTo', 'quickReentry', 'ai'] as const
/** What the analysis and the calendar said when it was opened. Only known if the program ran then. */
export const contextTags = [
  'sweepChochOrderBlock', 'fvgRetest', 'rangePlay', 'sweep', 'choch', 'withTrend', 'againstTrend', 'trending', 'ranging', 'premium', 'discount', 'wideSpread', 'news', 'highVolatility', 'lowVolatility',
] as const
export const allTags = [...ownTags, ...contextTags] as const
export type Tag = (typeof allTags)[number]

const minute = 60_000
/** Several fills within this time are one decision. */
const together = 10_000
const day = 86_400_000

export const mostOwn = 20
export const longestOwn = 40
/** Without needless spaces. null if it is none, or the code of an automatic one. */
export function ownTag(text: string): string | null {
  const tag = text.trim().replace(/\s+/g, ' ')
  return tag && [...tag].length <= longestOwn && !(allTags as readonly string[]).includes(tag) ? tag : null
}

export interface Stored {
  /** Those of the opening, see `contextTags`. Codes of a newer version may be among them. */
  tags: readonly string[]
  /** What the user wrote. */
  own: readonly string[]
  /** Automatic ones that the user took away. They do not come back. */
  hidden: readonly string[]
}

const several = (times: number[]) => times.length > 1 && Math.max(...times) - Math.min(...times) > together

/** `trades`: all that are known, as one of them can follow another. `stored`: what is on disk about a position. Own tags come last. */
export function tagger(trades: readonly Trade[], utc: (time: number) => number, stored: (position: string) => Stored | null | undefined = () => null, hours: Hours = usualHours, limits: TagLimits = usualLimits): (x: Trade) => string[] {
  const losses = new Map<string, number[]>()
  for (const x of trades) if (!x.open && x.profit < 0) losses.set(x.symbol, [...(losses.get(x.symbol) ?? []), x.closeTime])
  return (x) => {
    const more = stored(x.position)
    const found = new Set<string>()
    const from = x.openTime
    if (from !== null) {
      const session = sessionAt(utc(from), hours)
      if (session !== 'none') found.add(session)
      if (!x.open && x.closeTime - from < limits.scalp * minute) found.add('scalp')
      // The day of the server is the one that costs swap.
      if (Math.floor(from / day) !== Math.floor(x.closeTime / day)) found.add('overnight')
      if (losses.get(x.symbol)?.some((t) => from >= t && from - t <= limits.reentry * minute)) found.add('quickReentry')
    }
    if (several(x.fills.filter((f) => f.exit).map((f) => f.time))) found.add('inParts')
    if (several(x.fills.filter((f) => !f.exit).map((f) => f.time))) found.add('addedTo')
    if (/^TA[0-9a-f]{10}/.test(x.comment ?? '')) found.add('ai')
    for (const tag of more?.tags ?? []) if ((contextTags as readonly string[]).includes(tag)) found.add(tag)
    return [...allTags.filter((t) => found.has(t) && !more?.hidden.includes(t)), ...(more?.own ?? [])]
  }
}

type Seen = Pick<Analysis, 'setup' | 'bias' | 'volatility' | 'matrix'> & { data: Pick<Analysis['data'], 'spreadRatio'> }

/** `now`: Unix milliseconds, not on the server's clock. */
export function contextOf(symbol: string, side: Side, a: Seen, releases: readonly Release[], now: number, limits: TagLimits = usualLimits): Tag[] {
  const { setup, bias, volatility } = a
  const trend = a.matrix.find((r) => r.timeframe === limits.trend)
  const found = new Set<Tag>()
  if (setup.kind && setup.side === side && (setup.state === 'active' || setup.state === 'watch')) found.add(setup.kind)
  for (const { check, met } of setup.side === side ? setup.checks : []) if (met && (check === 'sweep' || check === 'choch')) found.add(check)
  if (trend?.bias && trend.bias !== 'neutral') found.add((trend.bias === 'bullish') === (side === 'buy') ? 'withTrend' : 'againstTrend')
  if (trend?.structure) found.add(trend.structure === 'ranging' ? 'ranging' : 'trending')
  if (bias.location === 'premium' || bias.location === 'discount') found.add(bias.location)
  if (a.data.spreadRatio !== null && a.data.spreadRatio >= limits.spread) found.add('wideSpread')
  if (newsFor(symbol, releases, 'high').some((x) => Math.abs(x.at - now) <= limits.news * minute)) found.add('news')
  if (volatility.regime === 'high') found.add('highVolatility')
  if (volatility.regime === 'low') found.add('lowVolatility')
  return allTags.filter((t) => found.has(t))
}
