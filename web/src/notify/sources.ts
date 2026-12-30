import type { Release } from '../calendar/news'
import type { OrderResult, PendingOrder, Portfolio, Position } from '../core/trade'
import type { Trade } from '../journal/trades'
import type { Cell } from '../live'
import type { Notice } from '../pine/store'

// Finds out what happened on the account, to the connection and in the calendar.

export type News = Omit<Notice, 'id' | 'at' | 'time'>

export type Happened =
  | { is: 'filled'; ticket: string; symbol: string; side: 'buy' | 'sell'; volume: number; price: number }
  | { is: 'closed'; position: Position; symbol: string; by: 'stop' | 'target' | null }

/** Close enough to a stop or target that nothing else closed it. */
const near = (price: number, level: number) => Math.abs(price - level) <= Math.abs(level) * 0.0002

/** What closed a position at this price. */
export function closedBy(p: Position, price: number | null): 'stop' | 'target' | null {
  const beyond = (level: number | null, below: boolean) => price !== null && level !== null && ((below ? price <= level : price >= level) || near(price, level))
  return beyond(p.sl, p.side === 'buy') ? 'stop' : beyond(p.tp, p.side !== 'buy') ? 'target' : null
}

/**
 * What the last part of a position was closed at, not the average of all parts. null as long as not all of its
 * deals are known.
 */
export function exitOf(trades: readonly Trade[] | null, ticket: string): number | null {
  const trade = trades?.find((x) => x.position === ticket)
  if (!trade || trade.open) return null
  const outs = trade.fills.filter((f) => f.exit)
  const out = outs.reduce((sum, f) => sum + f.volume, 0)
  return out >= trade.volume - 1e-9 ? (outs.at(-1)?.price ?? null) : null
}

/** Waits until `read` knows something, but not for ever. */
export function known<T>(cell: Pick<Cell<unknown>, 'subscribe'>, read: () => T | null, patience: number): Promise<T | null> {
  return new Promise((done) => {
    const look = () => {
      const value = read()
      if (value !== null) end(value)
    }
    const end = (value: T | null) => {
      clearTimeout(timer)
      off()
      done(value)
    }
    const timer = setTimeout(() => end(null), patience)
    const off = cell.subscribe(look)
    look()
  })
}

/**
 * What is new between two lists of the same account. Only lists that are
 * certain count, otherwise a position that is missing for a moment would be closed.
 */
export function changesOf(before: Portfolio | null, now: Portfolio | null, priceOf: (p: Position) => number | null): Happened[] {
  if (!before || !now || before.accountId !== now.accountId || before.problem || now.problem) return []
  const had = new Set(before.positions.map((p) => p.ticket))
  const has = new Set(now.positions.map((p) => p.ticket))
  const opened = now.positions.filter((p) => !had.has(p.ticket)).map((p): Happened => ({ is: 'filled', ticket: p.ticket, symbol: p.symbol, side: p.side, volume: p.volume, price: p.openPrice }))
  const closed = before.positions.filter((p) => !has.has(p.ticket)).map((p): Happened => {
    return { is: 'closed', position: p, symbol: p.symbol, by: closedBy(p, priceOf(p)) }
  })
  return [...opened, ...closed]
}

/** Follows one account after the other. The first list of each is no news. */
export class AccountWatch {
  private last: Portfolio | null = null
  constructor(private priceOf: (p: Position) => number | null, private tell: (what: Happened, digitsOf: Portfolio) => void) {}

  next(now: Portfolio | null) {
    // A list with a problem says nothing. The next good one is compared with the last good one.
    if (now?.problem) return
    for (const what of changesOf(this.last, now, this.priceOf)) this.tell(what, now!)
    this.last = now
  }
}

/** Whether an order was refused by the broker. What the page itself refuses, the user sees at once. */
export const isRefused = (r: OrderResult | null): boolean => r?.status === 'rejected'

/** The symbol of an order that was refused, if it changed something that is listed. */
export const symbolOf = (r: OrderResult, p: Portfolio | null): string | null =>
  [...(p?.positions ?? []), ...((p?.orders ?? []) as PendingOrder[])].find((x) => x.ticket === r.ticket)?.symbol ?? null

/** So long before an important release it is told. */
export const ahead = 5 * 60_000

/** Tells each important release once, shortly before it. */
export class NewsWatch {
  private told = new Set<string>()
  next(releases: readonly Release[], matters: (r: Release) => boolean, now: number): Release[] {
    const due = releases.filter((r) => r.impact === 'high' && r.at > now && r.at - now <= ahead && matters(r) && !this.told.has(`${r.at} ${r.title}`))
    due.forEach((r) => this.told.add(`${r.at} ${r.title}`))
    return due
  }
}

/** Tells when the connection is lost, if that lasts, and when it is back. */
export class LinkWatch {
  private was: 'up' | 'down' | null = null
  private timer: ReturnType<typeof setTimeout> | undefined
  constructor(private tell: (up: boolean) => void, private patience = 5000) {}

  next(phase: string | undefined) {
    clearTimeout(this.timer)
    if (phase === 'online') {
      if (this.was === 'down') this.tell(true)
      this.was = 'up'
    } else if (phase === 'reconnecting' || phase === 'failed') {
      if (this.was !== 'up') return
      this.timer = setTimeout(() => {
        this.was = 'down'
        this.tell(false)
      }, this.patience)
    } else this.was = null
  }
}
