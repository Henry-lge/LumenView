import type { Day, Profile, Status } from './model'

// What the drawing of the last days shows. Free of state.

export type Mark = 'target' | 'equity' | 'daily' | 'max'
export interface Curve {
  days: Day[]
  /** Points: how many days since the first one, and money. */
  equity: [number, number][]
  max: [number, number][]
  target: number | null
  daily: number | null
  start: number
  marks: { is: Mark; value: number }[]
  high: number
  low: number
  /** By how much the distance to the limit has changed, null without that limit or on the first day. */
  gap: number | null
}

const most = 7

/** The first day begins when the account does, so only its end tells its date. */
export const endOf = (all: Day[], d: Day, s: Status) => all[all.indexOf(d) + 1]?.begin ?? s.nextReset

/** The days that count: with trades, and today. */
export function curveOf(p: Profile, s: Status, all: Day[]): Curve {
  const traded = all.filter((d, i) => d.opened > 0 || d.result !== 0 || i === all.length - 1)
  const days = traded.slice(-most)
  const first = days[0]!
  const now = s.equity ?? s.balance
  const equity: [number, number][] = [[0, first.balance - first.result], ...days.map((d, i): [number, number] => [i + 1, i === days.length - 1 ? now : d.balance])]
  const before = traded[traded.length - days.length - 1]
  // On the very first day it lies below the starting balance.
  const begin = before ? before.floor : s.max && p.startBalance - s.max.limit
  const floors = [begin, ...days.map((d, i) => (i === days.length - 1 ? (s.max?.floor ?? null) : d.floor))]
  const max = s.max ? floors.flatMap((f, i): [number, number][] => (f === null ? [] : [[i, f]])) : []
  const target = s.target ? p.startBalance + s.target.target : null
  const daily = s.daily?.floor ?? null
  const marks = [
    ...(target !== null ? [{ is: 'target' as const, value: target }] : []), { is: 'equity' as const, value: now },
    ...(daily !== null ? [{ is: 'daily' as const, value: daily }] : []), ...(s.max ? [{ is: 'max' as const, value: s.max.floor }] : []),
  ]
  const values = [p.startBalance, ...equity.map((e) => e[1]), ...max.map((m) => m[1]), ...marks.map((m) => m.value)]
  const [top, bottom] = [Math.max(...values), Math.min(...values)]
  const room = (top - bottom || 1) * 0.05
  const gap = s.max && begin !== null && days.length > 1 ? now - s.max.floor - (equity[0]![1] - begin) : null
  return { days, equity, max, target, daily, start: p.startBalance, marks, high: top + room, low: bottom - room, gap }
}
