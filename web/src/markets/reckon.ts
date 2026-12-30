import type { Published, Yield } from './figures'

export const DAY = 86_400_000

/**
 * Which figure was known when each candle began, -1 for none. Never one that
 * came out later, so nothing here knows the future. `offset` is that of the
 * broker's clock to UTC.
 */
export function knownAt(items: readonly { asOf: number; published: Published }[], bars: { length: number; time(i: number): number }, offset: number): number[] {
  const order = items.map((x, i) => ({ at: x.published.at + offset, asOf: x.asOf, i })).sort((a, b) => a.at - b.at)
  let next = 0
  let best = -1
  return Array.from({ length: bars.length }, (_, k) => {
    for (; next < order.length && order[next]!.at <= bars.time(k); next++) {
      // Several can come out at once after a break. The newest day counts.
      if (best < 0 || order[next]!.asOf > items[best]!.asOf) best = order[next]!.i
    }
    return best
  })
}

/** Pearson, from -1 to 1. null if one of them never moves. */
export function correlation(a: readonly number[], b: readonly number[]): number | null {
  const n = a.length
  const mean = (x: readonly number[]) => x.reduce((s, v) => s + v, 0) / n
  const [ma, mb] = [mean(a), mean(b)]
  let [ab, aa, bb] = [0, 0, 0]
  for (let i = 0; i < n; i++) {
    const [x, y] = [a[i]! - ma, b[i]! - mb]
    ab += x * y
    aa += x * x
    bb += y * y
  }
  return aa > 0 && bb > 0 ? ab / Math.sqrt(aa * bb) : null
}

/** How the yield and a price moved together from day to day, over `most` days at most. */
export function together(yields: readonly Yield[], days: readonly { time: number; close: number }[], most = 60): { value: number; days: number } | null {
  const closes = new Map(days.map((d) => [Math.floor(d.time / DAY), d.close]))
  const both = yields.flatMap((y) => {
    const close = closes.get(Math.floor(y.asOf / DAY))
    return close ? [[y.tenYears, close] as const] : []
  }).slice(-most - 1)
  // With fewer the number would only be chance.
  if (both.length < 21) return null
  const moves = both.slice(1).map(([y, c], i) => [y - both[i]![0], c / both[i]![1] - 1] as const)
  const value = correlation(moves.map((m) => m[0]), moves.map((m) => m[1]))
  return value === null ? null : { value, days: moves.length }
}

/** A round number for an axis whose values go up to `most`. */
export function round(most: number): number {
  const ten = 10 ** Math.floor(Math.log10(Math.max(most, 1)))
  return [1, 2, 4, 5, 8, 10].map((n) => n * ten).find((n) => n >= 0.9 * most)!
}

export type Mood = 'forNew' | 'for' | 'againstNew' | 'against' | 'even'
/** What the newest of these net numbers says. New: it was the other way round earlier in them. */
export function moodOf(nets: readonly number[]): Mood {
  const now = nets.at(-1) ?? 0
  if (now === 0) return 'even'
  const turned = nets.some((n) => n * now < 0)
  return now > 0 ? (turned ? 'forNew' : 'for') : turned ? 'againstNew' : 'against'
}
