import type { Portfolio } from '../core/trade'
import { Cell } from '../live'

/** What the AI opened on an account, as the program told last. Closed tickets stay in it. */
export const aiTickets = new Cell<{ accountId: string; tickets: readonly string[] } | null>(null)

/** What of it is at the broker now: tickets of waiting orders and of positions, `bare` are those surely without a stop loss. */
export function atBroker(account: Portfolio | null, own: { accountId: string; tickets: readonly string[] } | null): { orders: string[]; positions: string[]; bare: string[] } {
  if (!account || own?.accountId !== account.accountId) return { orders: [], positions: [], bare: [] }
  const tickets = new Set(own.tickets)
  const mine = (list: { ticket: string }[]) => list.map((x) => x.ticket).filter((x) => tickets.has(x))
  return { orders: mine(account.orders), positions: mine(account.positions), bare: mine(account.positions.filter((x) => x.sl === null && !x.unknown.sl)) }
}

/**
 * What to show after another try to read what the AI may do. Without an answer
 * the last state stays, or the emergency stop would be gone just when the
 * program is slow. It never outlives the account it belongs to.
 */
export function latest<T extends { accountId: string | null }>(before: T | null, answer: T | null, account: string | null): T | null {
  const state = answer ?? before
  return state && account !== null && (state.accountId ?? account) === account ? state : null
}

/** Whether the emergency stop began or ended meanwhile. The program takes every permission away with both. */
export const endsPermission = (before: { stopped: boolean }, now: { stopped: boolean }) => before.stopped !== now.stopped
