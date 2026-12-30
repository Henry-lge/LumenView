import type { OrderResult, PendingOrder, Portfolio, Position, trade as calls } from '../core/trade'
import { isOrder } from './rules'
import { type CareIdea, careOf } from './templates'

/** What the start of a plan after an order needs from the page. */
export interface After {
  /** Resolves once the ticket is listed, null if that takes too long or the account changes. */
  listed(accountId: string, ticket: string): Promise<Position | PendingOrder | null>
  setPlan: typeof calls.setPlan
  wait(ms: number): Promise<void>
}

/** Starts what a template wants for its position. Returns whether it runs. */
export async function startCare(tools: After, accountId: string, result: OrderResult, idea: CareIdea, digits: number): Promise<boolean> {
  if (result.ticket === null || result.status === 'unknown' || result.status === 'rejected') return false
  const item = await tools.listed(accountId, result.ticket)
  if (!item) return false
  const open = isOrder(item) ? item.stopLimitPrice ?? item.price : item.openPrice
  const rules = careOf(idea, { open, sl: item.sl, symbol: item.symbol, digits })
  if (!rules) return false
  // The program may hear of the position a moment later than this page.
  for (let i = 0; i < 4; i++) {
    if (i > 0) await tools.wait(500)
    try {
      await tools.setPlan(accountId, item.ticket, rules)
      return true
    } catch {
      // Setting a plan again is harmless, unlike an order.
    }
  }
  return false
}

/** Watches the list of the account for a ticket. */
export function untilListed(now: () => Portfolio | null, subscribe: (f: () => void) => () => void, accountId: string, ticket: string, ms = 20_000): Promise<Position | PendingOrder | null> {
  return new Promise((done) => {
    const end = (item: Position | PendingOrder | null) => {
      clearTimeout(timer)
      off()
      done(item)
    }
    const look = () => {
      const p = now()
      if (p?.accountId !== accountId) return end(null)
      const item = [...p.positions, ...p.orders].find((x) => x.ticket === ticket)
      if (item && !p.problem) end(item)
    }
    const timer = setTimeout(() => end(null), ms)
    const off = subscribe(look)
    look()
  })
}
