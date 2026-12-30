import { call } from '../api'
import { Cell } from '../live'

// Figures that no broker has, see docs/external-sources.md. Times of day in UTC.

/** `certain`: the source told it itself. Otherwise it was out by then at the latest. */
export interface Published { at: number; certain: boolean }
export interface Yield { asOf: number; published: Published; tenYears: number }
export interface Sides { long: number; short: number }
export interface Report { market: string; asOf: number; published: Published; openInterest: number; speculators: Sides; hedgers: Sides; small: Sides }
export interface Source { id: string; on: boolean; origin: string; page: string; read: number | null; /** The day of the newest figure. */ asOf: number | null; failure: 'unreachable' | 'refused' | 'unreadable' | null }
export interface Yields { source: Source; values: Yield[] }
export interface Cot { source: Source | null; markets: { id: string; name: string; reports: Report[] }[] }
/** The symbols of the broker that stand for them, chosen by the user. */
export interface Gauges { us10y: string | null; vix: string | null; dxy: string | null }

export const groups = ['speculators', 'hedgers', 'small'] as const
export type Group = (typeof groups)[number]
export const net = (s: Sides) => s.long - s.short

const MINUTE = 60_000

/** Asked for as long as somebody needs it. undefined: no answer yet, null: none to be had. */
export class Followed<T> {
  readonly cell = new Cell<T | null | undefined>(undefined)
  private users = 0
  private timer: ReturnType<typeof setTimeout> | undefined
  private round = 0

  constructor(private ask: () => Promise<T>, private every = 10 * MINUTE, private again = MINUTE / 2) {}

  follow = () => {
    if (this.users++ === 0) this.now()
    let left = false
    return () => {
      if (left) return
      left = true
      if (--this.users > 0) return
      clearTimeout(this.timer)
      this.round++
    }
  }

  now = () => {
    clearTimeout(this.timer)
    const round = ++this.round
    const next = (every: number) => void (this.timer = setTimeout(this.now, every))
    this.ask().then((answer) => {
      if (round !== this.round) return
      this.cell.set(answer)
      next(this.every)
    }, () => {
      if (round !== this.round) return
      // What was there before is still true.
      if (!this.cell.value) this.cell.set(null)
      next(this.again)
    })
  }
}

/** A year more than the longest chart would need costs nothing: the program has all of it at hand. */
const upTo = () => Date.now() + 1440 * MINUTE

export const yields = new Followed<Yields>(() => call('sources/yields', { from: 0, to: upTo() }))

const reports = new Map<string, Followed<Cot>>()
export function cotOf(symbol: string): Followed<Cot> {
  let found = reports.get(symbol)
  if (!found) reports.set(symbol, (found = new Followed(() => call('sources/cot', { symbol, from: 0, to: upTo() }))))
  return found
}

export const gauges = new Followed<Gauges>(() => call('sources/gauges'))
export async function choose(value: Gauges) {
  await call('sources/choose', value)
  gauges.now()
}
/** How all of them are doing. Asked often, for the first figures come soon after switching one on. */
export const sources = new Followed<Source[]>(() => call('sources/state'), 5000, 5000)
export async function turn(id: 'cot' | 'treasury', on: boolean) {
  await call('sources/turn', { id, on })
  if (id === 'treasury') yields.now()
  else reports.forEach((r) => r.now())
  sources.now()
}
