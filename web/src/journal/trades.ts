import type { Closed } from '../practice/book'
import type { Side } from '../core/trade'
import { type Hours, usualHours } from '../analysis/hours'

// What was traded, put together from the deals of the server. Free of state.
// Times are Unix milliseconds on the server's clock.

/** See `Deal` in crates/api. */
export interface Deal {
  ticket: string
  position: string
  symbol: string
  side: Side
  entry: 'in' | 'out' | 'other'
  volume: number
  price: number
  profit: number
  commission: number
  swap: number
  time: number
  comment: string | null
}

export interface Fill { time: number; price: number; volume: number; exit: boolean; side: Side; /** With costs, only for exits. */ profit: number | null }

/** Everything that happened to one position. */
export interface Trade {
  position: string
  symbol: string
  side: Side
  volume: number
  /** null: opened before the period that was asked for. */
  openTime: number | null
  openPrice: number | null
  /** Of the last part that was closed. */
  closeTime: number
  closePrice: number
  /** Some of it is still open. */
  open: boolean
  /** With commission and swap, of everything until now. */
  profit: number
  /** Commission and swap alone. */
  costs: number
  comment: string | null
  fills: Fill[]
}

const mean = (list: { price: number; volume: number }[]) => {
  const volume = list.reduce((sum, x) => sum + x.volume, 0)
  return volume > 0 ? list.reduce((sum, x) => sum + x.price * x.volume, 0) / volume : list[0]!.price
}

/** The positions of which at least a part was closed, the oldest end first. `open`: tickets that are open now. */
export function tradesOf(deals: Deal[], open: ReadonlySet<string> = new Set()): Trade[] {
  const byPosition = new Map<string, Deal[]>()
  for (const d of deals) {
    if (d.position === '0' || d.entry === 'other') continue
    const list = byPosition.get(d.position)
    if (list) list.push(d)
    else byPosition.set(d.position, [d])
  }
  const out: Trade[] = []
  for (const [position, list] of byPosition) {
    list.sort((a, b) => a.time - b.time)
    const ins = list.filter((d) => d.entry === 'in')
    const outs = list.filter((d) => d.entry === 'out')
    const last = outs.at(-1)
    if (!last) continue
    const costs = list.reduce((sum, d) => sum + d.commission + d.swap, 0)
    out.push({
      position, symbol: last.symbol,
      // What closes a purchase is a sale.
      side: ins[0]?.side ?? (last.side === 'buy' ? 'sell' : 'buy'),
      volume: (ins.length ? ins : outs).reduce((sum, d) => sum + d.volume, 0),
      openTime: ins[0]?.time ?? null, openPrice: ins.length ? mean(ins) : null,
      closeTime: last.time, closePrice: mean(outs), open: open.has(position),
      profit: list.reduce((sum, d) => sum + d.profit, 0) + costs, costs,
      comment: ins[0]?.comment ?? null,
      fills: list.map((d) => ({ time: d.time, price: d.price, volume: d.volume, exit: d.entry === 'out', side: d.side, profit: d.entry === 'out' ? d.profit + d.commission + d.swap : null })),
    })
  }
  return out.sort((a, b) => a.closeTime - b.closeTime)
}

/** The same for an account of this window. */
export function tradesOfClosed(closed: Closed[]): Trade[] {
  const byTicket = new Map<string, Closed[]>()
  for (const c of closed) byTicket.set(c.ticket, [...(byTicket.get(c.ticket) ?? []), c])
  return [...byTicket].map(([position, parts]): Trade => {
    const [first, last] = [parts[0]!, parts.at(-1)!]
    const volume = parts.reduce((sum, p) => sum + p.volume, 0)
    const { side } = first
    return {
      position, symbol: first.symbol, side, volume, openTime: first.openTime * 1000, openPrice: first.openPrice, closeTime: last.closeTime * 1000,
      closePrice: mean(parts.map((p) => ({ price: p.closePrice, volume: p.volume }))), open: false, profit: parts.reduce((sum, p) => sum + p.profit, 0), costs: 0, comment: null,
      fills: [
        { time: first.openTime * 1000, price: first.openPrice, volume, exit: false, side, profit: null },
        ...parts.map((p): Fill => ({ time: p.closeTime * 1000, price: p.closePrice, volume: p.volume, exit: true, side: side === 'buy' ? 'sell' : 'buy', profit: p.profit })),
      ],
    }
  }).sort((a, b) => a.closeTime - b.closeTime)
}

export const sessions = ['asia', 'london', 'overlap', 'newYork', 'none'] as const
export type Session = (typeof sessions)[number]

const clocks = new Map<string, Intl.DateTimeFormat>()
/** Hour of the day in a time zone, with its summer time. */
function hourIn(zone: string, utc: number): number {
  let f = clocks.get(zone)
  if (!f) clocks.set(zone, (f = new Intl.DateTimeFormat('en-GB', { timeZone: zone, hour: '2-digit', hourCycle: 'h23' })))
  return Number(f.format(utc))
}
/** New York's distance to UTC in milliseconds. */
const newYork = (utc: number) => ((hourIn('America/New_York', utc) - new Date(utc).getUTCHours() + 36) % 24 - 12) * 3_600_000

/**
 * UTC for a time on the server's clock. Only today's distance is known. Most
 * servers change their clocks with New York, so that the day ends there at 17
 * o'clock: those are 7 hours ahead of it, all year.
 */
export function toUtc(time: number, offsetNow: number, now: number): number {
  if (offsetNow - newYork(now) !== 7 * 3_600_000) return time - offsetNow
  const roughly = time - offsetNow
  return time - (newYork(roughly) + 7 * 3_600_000)
}

/** Minutes of the day in a time zone. */
const minutesIn = (zone: string, utc: number) => hourIn(zone, utc) * 60 + new Date(utc).getUTCMinutes()
/** Whether a time of day is within a span that can go over midnight. */
const within = (at: number, from: number, to: number) => (at - from + 1440) % 1440 < ((to - from + 1439) % 1440) + 1

/** The session at a UTC time, as crates/analysis counts them. */
export function sessionAt(utc: number, hours: Hours = usualHours): Session {
  const [london, york, at] = [minutesIn('Europe/London', utc), minutesIn('America/New_York', utc), minutesIn('UTC', utc)]
  const inLondon = within(london, hours.london.from, hours.london.to)
  if (within(york, hours.newYork.from, hours.newYork.to)) return inLondon ? 'overlap' : 'newYork'
  if (inLondon) return 'london'
  const { from, to } = hours.asia
  const opens = (hours.london.from + at - london + 2880) % 1440
  return within(at, from, to ?? opens) ? 'asia' : 'none'
}

export const groupings = ['symbol', 'session', 'weekday', 'tag'] as const
export type Grouping = (typeof groupings)[number]

export interface Group { key: string; trades: Trade[] }

/**
 * By symbol, by the session or the weekday of the opening, or by tag, where a
 * trade is in every group whose tag it has. Weekdays are 0 for Sunday, on the
 * server's clock.
 */
export function groupsOf(trades: Trade[], by: Grouping, utc: (time: number) => number, tags: (x: Trade) => readonly string[] = () => [], hours: Hours = usualHours): Group[] {
  const groups = new Map<string, Trade[]>()
  for (const x of trades) {
    if (by === 'tag') {
      for (const key of tags(x)) groups.set(key, [...(groups.get(key) ?? []), x])
      continue
    }
    const at = x.openTime
    const key = by === 'symbol' ? x.symbol : at === null ? 'unknown' : by === 'session' ? sessionAt(utc(at), hours) : String(new Date(at).getUTCDay())
    groups.set(key, [...(groups.get(key) ?? []), x])
  }
  const order = (key: string) => (key === 'unknown' ? 99 : by === 'session' ? sessions.indexOf(key as Session) : (Number(key) + 6) % 7)
  const profit = (g: Group) => g.trades.reduce((sum, x) => sum + x.profit, 0)
  return [...groups].map(([key, list]) => ({ key, trades: list })).sort((a, b) => (by === 'symbol' || by === 'tag' ? profit(b) - profit(a) : order(a.key) - order(b.key)))
}
