import type { Idea } from '../trading/draft'
import type { Analysis } from './types'

/** Whether the price is where the plan begins. */
export const isNow = ({ setup: s, price: now }: Analysis) => s.state === 'active' || s.plan?.entry === now

/** Whether the price already went through the entry. A limit there would be on the wrong side, and a stop another trade. */
export const isPast = (a: Analysis) => {
  const { plan: p, side } = a.setup
  return p !== null && a.price !== null && !isNow(a) && (side === 'buy' ? a.price < p.entry : a.price > p.entry)
}

/** The plan as a draft: at the market if the price is there, else it waits for the entry. */
export function ideaOf(a: Analysis): Idea | null {
  const { plan: p, side } = a.setup
  if (!p || !side || isPast(a)) return null
  return { symbol: a.symbol, digits: a.digits, side, ...(isNow(a) ? { kind: 'market' } : { kind: 'limit', price: p.entry }), sl: p.stop, tp: p.target }
}
