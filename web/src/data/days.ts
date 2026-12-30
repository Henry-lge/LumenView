import type { RecordedDay, Recorded } from '../api'

// What the last days of a symbol have, for the bar of its days. Times are in
// milliseconds on the broker's clock.

export const DAY = 86_400_000
export const DAYS = 30

export interface Gap { from: number; to: number; reason: RecordedDay['gaps'][number]['kind']['notRecorded'] }

export interface DayBar {
  day: number
  kind: 'ticks' | 'candles' | 'closed' | 'none'
  count: number
  /** Parts of the day without ticks, from 0 to 1. */
  gaps: [from: number, to: number][]
}

const isWeekend = (day: number) => [0, 6].includes(new Date(day).getUTCDay())

export const gapsOf = (days: RecordedDay[]): Gap[] => days.flatMap((d) => d.gaps.map((g) => ({ from: g.from, to: g.to, reason: g.kind.notRecorded })))

/** The day of `now` is the last one. */
export function barsOf(days: RecordedDay[], candles: Recorded['candles'], now: number): DayBar[] {
  const last = Math.floor(now / DAY) * DAY
  const known = new Map(days.map((d) => [d.day, d]))
  const gaps = gapsOf(days)
  return Array.from({ length: DAYS }, (_, i) => {
    const day = last - (DAYS - 1 - i) * DAY
    const d = known.get(day)
    if (!d) return { day, kind: isWeekend(day) ? 'closed' : candles !== null && candles < day + DAY ? 'candles' : 'none', count: 0, gaps: [] }
    // A gap over several days shows on each day that has ticks.
    const inside = gaps.map((g): [number, number] => [(g.from - day) / DAY, (g.to - day) / DAY]).filter(([a, b]) => b > 0 && a < 1)
    return { day, kind: 'ticks', count: d.count, gaps: inside.map(([a, b]) => [Math.max(0, a), Math.min(1, b)]) }
  })
}
