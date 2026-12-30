import type { PendingOrder, Portfolio, Position, Side } from '../core/trade'
import { isOrder } from '../trading/rules'
import type { Profile } from '../analysis/studies'

// The ladder of prices without anything of the screen, so that it can be tested.

/** A row for each tick would leave the screen within a second. */
const ticksPerRow = 5
export const stepOf = (tickSize: number | null, digits: number) => (tickSize && tickSize > 0 ? tickSize : 10 ** -digits) * ticksPerRow

/** The number of the row that a price belongs to. */
export const rowOf = (price: number, step: number) => Math.round(price / step)
export const priceOf = (row: number, step: number, digits: number) => Number((row * step).toFixed(digits))

/** The rows from the top down. */
export const rowsAround = (middle: number, count: number) => Array.from({ length: count }, (_, i) => middle + (count >> 1) - i)

/** The rows stand still while the price is well inside, so that nothing moves under the mouse. */
export function follow(middle: number | null, now: number, count: number): number {
  return middle === null || Math.abs(now - middle) > Math.max(1, (count >> 1) - 3) ? now : middle
}

/** How many ticks there were at the prices of a row, the most at any price is 1. */
export function ticksAt(profile: Profile | null, row: number, step: number): number {
  if (!profile || !(profile.step > 0)) return 0
  // A little less, as prices on a border are not exact.
  const at = (price: number) => (price - profile.bottom) / profile.step
  const first = Math.max(0, Math.floor(at((row - 0.5) * step) + 1e-6))
  const last = Math.min(profile.rows.length - 1, Math.ceil(at((row + 0.5) * step) - 1e-6) - 1)
  let most = 0
  for (let i = first; i <= last; i++) most = Math.max(most, profile.rows[i]!)
  return most
}

export interface Mine { ticket: string; what: Side | 'sl' | 'tp'; volume: number }

/** What the user has waiting, by row. Where a position was opened is told below the ladder. */
export function mineOf(items: (Position | PendingOrder)[], step: number, at: (item: Position | PendingOrder) => { price: number | null; sl: number | null; tp: number | null }): Map<number, Mine[]> {
  const rows = new Map<number, Mine[]>()
  const put = (price: number | null, mine: Mine) => {
    if (price === null) return
    const row = rowOf(price, step)
    rows.set(row, [...(rows.get(row) ?? []), mine])
  }
  for (const item of items) {
    const { ticket, volume, side } = item
    const { price, sl, tp } = at(item)
    if (isOrder(item)) put(price, { ticket, what: side, volume })
    else {
      put(sl, { ticket, what: 'sl', volume })
      put(tp, { ticket, what: 'tp', volume })
    }
  }
  return rows
}

export const ofSymbol = (p: Portfolio | null, symbol: string) => ({
  positions: p?.positions.filter((x) => x.symbol === symbol) ?? [],
  orders: p?.orders.filter((x) => x.symbol === symbol) ?? [],
})

/** Distances from the price of the order. null: none is known, so none is made up. */
export interface Stops { sl: number | null; tp: number | null }

export const stopsAt = (side: Side, price: number, { sl, tp }: Stops): Stops => {
  const up = side === 'buy' ? 1 : -1
  return { sl: sl === null ? null : price - up * sl, tp: tp === null ? null : price + up * tp }
}

/** At least that much, by the leverage of the account. The broker may want more for a symbol. */
export function marginOf(from: number | null, volume: number | null, c: { unitValue: number | null; leverage?: number | null } | null): number | null {
  if (!from || !volume || !c?.unitValue || !c.leverage || !(c.leverage > 0)) return null
  return (from * volume * c.unitValue) / c.leverage
}
