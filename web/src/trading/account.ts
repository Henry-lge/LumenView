import { earns, lotsDown, type Contract, type Portfolio, type Position } from '../core/trade'
import { venue } from '../practice/venue'

// What both the tables and the size of an order need to know about the account.

/** The current profit. What the server last said if the price is not known. */
export function profit(p: Position, bid: number, ask: number): number | null {
  const at = p.side === 'buy' ? bid : ask
  return (at > 0 ? earns(p.side, p.openPrice, at, p.unitValue) : null) ?? p.profit
}

/** What all open positions earn right now. null: not known for certain. */
export function openProfit(account: Portfolio | null): number | null {
  if (!account || account.problem || account.checking.length > 0) return null
  let sum = 0
  for (const p of account.positions) {
    const q = venue.quote(p.symbol).value
    const value = profit(p, q?.bid ?? 0, q?.ask ?? 0)
    if (value === null) return null
    sum += value + (p.swap ?? 0)
  }
  return sum
}

export function equityOf(account: Portfolio | null): number | null {
  const sum = openProfit(account)
  return account === null || sum === null ? null : account.balance + account.credit + sum
}

/** Whether a position can be closed by this much: in steps, and what stays is not below the minimum. */
export function isPart(part: number, volume: number, c: Contract | null): boolean {
  if (!(part > 0) || part > volume) return false
  if (part === volume) return true
  if (!c?.volumeStep || c.volumeMin === null) return false
  const rest = Number((volume - part).toFixed(8))
  return lotsDown(part, c.volumeStep) === part && part >= c.volumeMin && rest >= c.volumeMin
}

/** A share of a position in percent, rounded down to the step. null: not possible. */
export function shareOf(volume: number, percent: number, c: Contract | null): number | null {
  if (percent >= 100) return volume
  if (!c?.volumeStep) return null
  const part = lotsDown((volume * percent) / 100, c.volumeStep)
  return isPart(part, volume, c) ? part : null
}
