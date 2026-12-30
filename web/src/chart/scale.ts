import { locale } from '../lang'
import { addMonths, type Frame, monthsOf, stepOf } from '../core/frames'
import type { Bars } from './api'

const minute = 60_000
const day = 1440 * minute

/**
 * The time at a position. The chart counts candles, so weekends take no
 * room. Before the first and after the last candle it goes on evenly.
 */
export function timeAt(bars: Bars, tf: Frame, index: number): number {
  const i = Math.round(index)
  if (bars.length === 0) return 0
  if (i >= 0 && i < bars.length) return bars.time(i)
  const edge = i < 0 ? 0 : bars.length - 1
  const months = monthsOf(tf)
  return months ? addMonths(bars.time(edge), (i - edge) * months) : bars.time(edge) + (i - edge) * stepOf(tf)
}

/** The position of the candle a time belongs to. */
export function indexOf(bars: Bars, tf: Frame, time: number): number {
  if (bars.length === 0) return 0
  const last = bars.length - 1
  const months = monthsOf(tf)
  const beyond = (from: number, edge: number) => {
    if (!months) return edge + Math.floor((time - from) / stepOf(tf))
    const a = new Date(from)
    const b = new Date(time)
    return edge + Math.floor(((b.getUTCFullYear() - a.getUTCFullYear()) * 12 + b.getUTCMonth() - a.getUTCMonth()) / months)
  }
  if (time < bars.time(0)) return beyond(bars.time(0), 0)
  if (time >= bars.time(last)) return beyond(bars.time(last), last)
  return bars.find(time)
}

// Marks on the time axis

type Unit = { name: 'minute' | 'day' | 'week' | 'month' | 'year'; length: number; period: (time: number) => number }

const every = (minutes: number): Unit => ({
  name: 'minute', length: minutes * minute, period: (t) => Math.floor(t / (minutes * minute)),
})
const months = (n: number): Unit => ({
  name: 'month', length: n * 30 * day,
  period: (t) => {
    const d = new Date(t)
    return Math.floor((d.getUTCFullYear() * 12 + d.getUTCMonth()) / n)
  },
})
const years = (n: number): Unit => ({
  name: 'year', length: n * 365 * day, period: (t) => Math.floor(new Date(t).getUTCFullYear() / n),
})

/** Coarse to fine. */
const units: Unit[] = [
  years(10), years(5), years(1), months(3), months(1),
  // Weeks begin on Monday; 1 January 1970 was a Thursday.
  { name: 'week', length: 7 * day, period: (t) => Math.floor((t / day + 3) / 7) },
  { name: 'day', length: day, period: (t) => Math.floor(t / day) },
  ...[720, 360, 180, 60, 30, 15, 5, 1].map(every),
]

export interface TimeMark { index: number; text: string; strong: boolean }

const monthName = new Intl.DateTimeFormat(locale, { month: 'short', timeZone: 'UTC' })
const clock = new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit', timeZone: 'UTC' })
const fullDate = new Intl.DateTimeFormat(locale, {
  weekday: 'short', day: '2-digit', month: '2-digit', year: 'numeric', timeZone: 'UTC',
})

/** A mark says what changed most since the candle before it. */
function describe(time: number, before: number): { text: string; strong: boolean } {
  const a = new Date(time)
  const b = new Date(before)
  if (a.getUTCFullYear() !== b.getUTCFullYear()) return { text: String(a.getUTCFullYear()), strong: true }
  if (a.getUTCMonth() !== b.getUTCMonth()) return { text: monthName.format(a), strong: true }
  if (a.getUTCDate() !== b.getUTCDate()) return { text: String(a.getUTCDate()), strong: true }
  return { text: clock.format(a), strong: false }
}

const dayAndDate = new Intl.DateTimeFormat(locale, { weekday: 'short', day: '2-digit', month: '2-digit', timeZone: 'UTC' })
/** As in Do 24.12. */
export const shortDay = (time: number) => dayAndDate.format(time).replace('., ', ' ').replace(', ', ' ')

export function fullTime(time: number, tf: Frame): string {
  const date = fullDate.format(time)
  return stepOf(tf) < day ? `${date} ${clock.format(time)}` : date
}

/** The marks between two positions, at least `gap` pixels apart. */
export function timeMarks(
  timeOf: (index: number) => number, tf: Frame, from: number, to: number, spacing: number, gap: number,
): TimeMark[] {
  // Units finer than this would crowd, those finer than a candle don't exist.
  const shown = units.filter((u) => u.length >= stepOf(tf) * 0.9 && (u.length / stepOf(tf)) * spacing >= gap * 0.7)
  if (shown.length === 0) return []
  const finest = shown[shown.length - 1]!
  const found: { index: number; rank: number }[] = []
  for (let i = from; i <= to; i++) {
    const time = timeOf(i)
    const before = timeOf(i - 1)
    if (finest.period(time) === finest.period(before)) continue
    found.push({ index: i, rank: shown.findIndex((u) => u.period(time) !== u.period(before)) })
  }
  // A coarse mark goes first, so panning never replaces it by a finer one.
  const taken: number[] = []
  const apart = gap / spacing
  for (const f of found.sort((a, b) => a.rank - b.rank || a.index - b.index)) {
    if (taken.every((i) => Math.abs(i - f.index) >= apart)) taken.push(f.index)
  }
  return taken.map((index) => ({ index, ...describe(timeOf(index), timeOf(index - 1)) }))
}

// Prices

/** Round prices within a range, about `count` of them. */
export function priceMarks(min: number, max: number, count: number, digits: number | null): number[] {
  const range = max - min
  if (!(range > 0) || !Number.isFinite(range) || count < 1) return []
  const raw = range / count
  const power = 10 ** Math.floor(Math.log10(raw))
  let step = [1, 2, 2.5, 5, 10].map((m) => m * power).find((s) => s >= raw * 0.999)!
  if (digits !== null) step = Math.max(step, 10 ** -digits)
  // 2.5 of the smallest unit would not be a price.
  if (digits !== null && Math.abs(step * 10 ** digits - Math.round(step * 10 ** digits)) > 1e-6) step *= 2
  const out: number[] = []
  for (let n = Math.ceil(min / step); n * step <= max && out.length < 200; n++) out.push(n * step || 0)
  return out
}

/** Round prices for a logarithmic scale, where equal steps would crowd at the top. */
export function logMarks(priceAt: (y: number) => number, top: number, height: number, gap: number, digits: number): number[] {
  const out: number[] = []
  for (let y = top + gap / 2; y < top + height; y += gap) {
    const range = Math.abs(priceAt(y + gap / 2) - priceAt(y - gap / 2))
    if (!(range > 0) || !Number.isFinite(range)) continue
    const power = 10 ** Math.floor(Math.log10(range))
    const step = Math.max(10 ** -digits, [5, 2, 1].map((m) => m * power).find((s) => s <= range)!)
    const mark = Math.round(priceAt(y) / step) * step
    if (mark > 0 && !out.some((m) => Math.abs(m - mark) < range * 0.4)) out.push(mark)
  }
  return out.sort((a, b) => a - b)
}

/** Digits that tell values in a range apart. */
export function digitsFor(range: number): number {
  if (!(range > 0) || !Number.isFinite(range)) return 2
  return Math.min(8, Math.max(0, 2 - Math.floor(Math.log10(range))))
}

/** Moves places apart until all have `gap` between them. The last one stays. */
export function spread(places: number[], gap: number, min: number, max: number): number[] {
  const out = [...places]
  if (out.length < 2) return out
  const fixed = out.length - 1
  const order = out.map((_, i) => i).sort((a, b) => out[a]! - out[b]! || a - b)
  const middle = order.indexOf(fixed)
  for (let k = middle - 1; k >= 0; k--) out[order[k]!] = Math.min(out[order[k]!]!, out[order[k + 1]!]! - gap)
  for (let k = middle + 1; k < order.length; k++) out[order[k]!] = Math.max(out[order[k]!]!, out[order[k - 1]!]! + gap)
  return out.map((y, i) => (i === fixed ? y : Math.min(max, Math.max(min, y))))
}
