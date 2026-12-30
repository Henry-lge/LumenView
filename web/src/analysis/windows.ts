import type { Bars } from '../chart/api'
import { ahead, clockFor, serverTime, type Clock } from '../chart/zone'

// The time windows of the indicator Sessions: hours of a day in a zone, New
// York unless the user wants another one. They are kept as one text, so that
// it fits into the inputs of an indicator and an AI can write it.

export type Drawn = 'strip' | 'box' | 'off'
export const builtIn = ['asia', 'london', 'newYork', 'londonClose'] as const
export type BuiltIn = (typeof builtIn)[number]
/** These three can be turned off by an input of their own, which was there before. */
export const switched = ['asia', 'london', 'newYork'] as const

export interface Span {
  /** One of `builtIn`, or the name the user gave. */
  name: string
  /** Minutes of the day. An end that is not after the begin is on the next day. */
  from: number
  to: number
  draw: Drawn
  /** #rrggbb, without it the usual one. */
  color?: string
}

const day = 86_400_000
const minute = 60_000
export const mostSpans = 10
/** Days back if the user wants more than the last ones. */
const mostDays = 60

export const usual: readonly Span[] = [
  { name: 'asia', from: 20 * 60, to: 0, draw: 'strip' }, { name: 'london', from: 2 * 60, to: 5 * 60, draw: 'box' },
  { name: 'newYork', from: 7 * 60, to: 10 * 60, draw: 'box' }, { name: 'londonClose', from: 10 * 60, to: 12 * 60, draw: 'off' },
]
export const isBuiltIn = (name: string): name is BuiltIn => (builtIn as readonly string[]).includes(name)

export const clockText = (minutes: number) => `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`
export function minutesOf(text: string): number | null {
  const found = /^(\d{1,2}):(\d\d)$/.exec(text.trim())
  const [h, m] = [Number(found?.[1]), Number(found?.[2])]
  if (!found || m > 59 || h > 24 || (h === 24 && m > 0)) return null
  return (h % 24) * 60 + m
}
/** What a name must not contain, as it ends an entry. */
export const cleanSpan = (name: string) => name.replace(/;/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 24)

const one = (s: Span) => `${s.name} ${clockText(s.from)}-${clockText(s.to)} ${s.draw}${s.color ? ` ${s.color}` : ''}`
export const writeSpans = (all: readonly Span[]) => all.map(one).join('; ')
export const usualText = writeSpans(usual)

/** Takes the entries it understands. The four of the program are always there. */
export function readSpans(text: string): Span[] {
  const found = new Map<string, Span>()
  for (const entry of text.split(';')) {
    const m = /^(.+) (\d{1,2}:\d\d)-(\d{1,2}:\d\d) (strip|box|off)(?: (#[0-9a-f]{6}))?$/i.exec(entry.trim())
    const [name, from, to] = [cleanSpan(m?.[1] ?? ''), minutesOf(m?.[2] ?? ''), minutesOf(m?.[3] ?? '')]
    if (!m || !name || from === null || to === null || from === to || found.has(name)) continue
    found.set(name, { name, from, to, draw: m[4]!.toLowerCase() as Drawn, ...(m[5] && { color: m[5].toLowerCase() }) })
  }
  const own = [...found.values()].filter((s) => !isBuiltIn(s.name))
  return [...usual.map((s) => found.get(s.name) ?? s), ...own].slice(0, mostSpans)
}

/** The windows as set, with the three that have an input of their own. */
export function spansOf(inputs: Record<string, unknown>): Span[] {
  return readSpans(String(inputs.windows ?? '')).map((s): Span => {
    if (!(switched as readonly string[]).includes(s.name)) return s
    if (inputs[s.name] !== true) return { ...s, draw: 'off' }
    return s.draw === 'off' ? { ...s, draw: usual.find((u) => u.name === s.name)!.draw } : s
  })
}

/** The way back from `spansOf`. */
export function inputsFor(all: readonly Span[]): Record<string, string | boolean> {
  return { windows: writeSpans(all), ...Object.fromEntries(switched.map((name) => [name, all.find((s) => s.name === name)?.draw !== 'off'])) }
}

/** Whether it has the hours it came with. */
export const isUsual = (s: Span) => usual.some((u) => u.name === s.name && u.from === s.from && u.to === s.to)

/** No market of this kind is open from Friday 17:00 to Sunday 17:00 in New York. `time` is on a clock there. */
const rests = (time: number) => {
  const [weekday, hour] = [new Date(time).getUTCDay(), new Date(time).getUTCHours()]
  return weekday === 6 || (weekday === 5 && hour >= 17) || (weekday === 0 && hour < 17)
}

export interface Zoned { zone: string; clock: Clock; newYork: Clock }
/** `offset`: how far the server is ahead of UTC, in seconds. */
export const zoned = (zone: string, offset: number, now = Date.now()): Zoned => ({ zone, clock: clockFor(zone, offset, now), newYork: clockFor('America/New_York', offset, now) })

/** Begin and end on the server's clock, for the days around `time` on that clock. */
function runs(s: Span, { clock }: Zoned, time: number, back: number, on: number): { from: number; to: number }[] {
  const today = Math.floor(clock(time) / day) * day
  const length = ((s.to - s.from + 1440) % 1440) * minute
  return Array.from({ length: back + on + 1 }, (_, i) => {
    const from = serverTime(clock, today + (i - back) * day + s.from * minute)
    return { from, to: from + length }
  })
}

export interface Ranged { span: Span; from: number; to: number; first: number; last: number; high: number; low: number; complete: boolean }

/** Where the candles are in each window that is drawn, the oldest first. */
export function ranges(bars: Bars, all: readonly Span[], z: Zoned, recent: boolean): Ranged[] {
  if (bars.length === 0) return []
  const newest = bars.time(bars.length - 1)
  // Three days with candles: after a weekend those of Friday count.
  const days = recent ? 7 : Math.min(mostDays, Math.ceil((newest - bars.time(0)) / day) + 1)
  const dayOf = (time: number) => Math.floor((z.newYork(time) + 7 * 3_600_000) / day)
  const oldest = (() => {
    if (!recent) return -Infinity
    const seen = new Set<number>()
    for (let at = bars.length - 1; at >= 0;) {
      const d = dayOf(bars.time(at))
      if (!seen.has(d) && seen.size === 3) return Math.min(...seen)
      seen.add(d)
      // To the candle before this day.
      let next = at
      while (next >= 0 && dayOf(bars.time(next)) === d) next--
      at = next
    }
    return -Infinity
  })()
  return all.filter((s) => s.draw !== 'off').flatMap((span) => runs(span, z, newest, days, 0).flatMap(({ from, to }): Ranged[] => {
    if (from > newest || dayOf(from) < oldest) return []
    let first = bars.find(from)
    if (first < 0 || bars.time(first) < from) first++
    // The oldest one may lack its begin.
    if (first === 0 && bars.time(0) > from) return []
    const last = bars.find(to - 1)
    if (last < first) return []
    let [high, low] = [-Infinity, Infinity]
    for (let i = first; i <= last; i++) [high, low] = [Math.max(high, bars.high(i)), Math.min(low, bars.low(i))]
    return [{ span, from, to, first, last, high, low, complete: newest >= to }]
  })).sort((a, b) => a.from - b.from)
}

/** Those that began after `since` and up to `now`, both on the server's clock. Not while the market rests. */
export function begun(all: readonly Span[], z: Zoned, since: number, now: number): { span: Span; from: number; to: number }[] {
  return all.filter((s) => s.draw !== 'off').flatMap((span) => runs(span, z, now, 1, 0)
    .filter(({ from }) => from > since && from <= now && !rests(z.newYork(from)))
    .map((r) => ({ span, ...r })))
}

/** The names of those that begin between two looks at the clock, also of those that no chart draws. */
export class Beginnings {
  private since: number | null = null

  /** `now` in UTC, `offset` null while the server's clock is unknown. */
  next(all: readonly Span[], zone: string, offset: number | null, now = Date.now()): string[] {
    if (offset === null) {
      this.since = null
      return []
    }
    const at = now + offset * 1000
    const from = this.since
    this.since = at
    // After a sleep nobody wants to hear of all that was.
    if (from === null || at - from > 120_000) return []
    return begun(all.map((s) => ({ ...s, draw: 'box' })), zoned(zone, offset, now), from, at).map((b) => b.span.name)
  }
}

/** How far the server's clock is ahead of the zone now, in minutes, and whether both change to summer time together. */
export function shiftOf(z: Zoned, now: number): { minutes: number; follows: boolean } {
  const at = (time: number) => Math.round((time - z.clock(time)) / minute)
  return { minutes: at(now), follows: [0, 1, 2, 3].every((n) => at(now + n * 91 * day) === at(now)) }
}

/** The same moments of today in another zone. */
export function moved(all: readonly Span[], from: string, to: string, now = Date.now()): Span[] {
  const by = Math.round((ahead(to, now) - ahead(from, now)) / minute)
  const at = (m: number) => (((m + by) % 1440) + 1440) % 1440
  return all.map((s) => ({ ...s, from: at(s.from), to: at(s.to) }))
}
