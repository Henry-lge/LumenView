import type { Bars } from '../chart/api'
import { type Drawing, hasText, type Kind } from '../chart/drawings'
import { indexOf } from '../chart/scale'
import type { Timeframe } from '../core/feed'

/** Drawings that the price can cross, and those it can enter. */
const lines: readonly Kind[] = ['trend', 'ray', 'extended', 'arrow', 'horizontalRay', 'channel', 'pitchfork']
const zones: readonly Kind[] = ['rectangle', 'ellipse', 'triangle', 'gannBox']
export const isLine = (kind: Kind) => lines.includes(kind)
export const isZone = (kind: Kind) => zones.includes(kind)
/** What the user wrote into the chart. The price can reach it. */
export const isNote = hasText

type Placed = Pick<Drawing, 'kind' | 'points'>

/**
 * The prices of a line at the newest candle, two for a channel and three for a pitchfork, null where it
 * has none. As the chart draws it, a line is straight over candles and not over
 * time. An alarm follows it beyond its second point, as most lines end in the
 * past.
 */
export function pricesOf({ kind, points }: Placed, bars: Bars, tf: Timeframe): number[] | null {
  if (bars.length === 0 || !isLine(kind)) return null
  const at = (time: number) => indexOf(bars, tf, time)
  const [a, b, c] = points
  if (kind === 'horizontalRay') return a && bars.time(bars.length - 1) >= a.time ? [a.price] : null
  if (!a || !b) return null
  if (kind === 'pitchfork') return c ? forkOf([a, b, c].map((p) => ({ at: at(p.time), price: p.price })), bars.length - 1) : null
  const [from, to] = [at(a.time), at(b.time)]
  const now = bars.length - 1
  if (from === to || (now < Math.min(from, to) && kind !== 'extended')) return null
  const line = (index: number) => a.price + ((b.price - a.price) * (index - from)) / (to - from)
  if (kind !== 'channel') return [line(now)]
  if (!c) return null
  return [line(now), line(now) + c.price - line(at(c.time))]
}

/** The middle line from the first point, and one through each of the others along with it. */
function forkOf([a, b, c]: { at: number; price: number }[], now: number): number[] | null {
  const wide = (b!.at + c!.at) / 2 - a!.at
  if (wide <= 0 || now < a!.at) return null
  const steep = ((b!.price + c!.price) / 2 - a!.price) / wide
  return [a!, b!, c!].map((p) => p.price + steep * (now - p.at))
}

/**
 * Top and bottom of a zone, and when it begins. It goes on to the right as a
 * line does. A round or pointed one counts from its lowest to its highest price.
 */
export function edgesOf({ kind, points }: Placed): { top: number; bottom: number; from: number } | null {
  if (!isZone(kind) || points.length < 2) return null
  const prices = points.map((p) => p.price)
  return { top: Math.max(...prices), bottom: Math.min(...prices), from: Math.min(...points.map((p) => p.time)) }
}
