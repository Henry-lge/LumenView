import { type Contract, earns, lotsDown, type OrderKind, type PendingOrder, type Portfolio, type Position, type Side } from '../core/trade'

// What can be checked before something is sent. Everything here is free of
// state, so that dragging, the order form and sending judge alike.

export type Field = 'price' | 'limit' | 'sl' | 'tp'
export type Problem = 'loading' | 'noQuote' | 'direction' | 'volume' | 'missing' | 'wrongSide' | 'tooNear'

/** `fresh`: it shows the market of this moment. */
export interface Prices { bid: number; ask: number; fresh: boolean }

export interface OrderValues {
  side: Side
  kind: OrderKind
  volume: number | null
  price: number | null
  limit: number | null
  sl: number | null
  tp: number | null
}

/** Problems by field. Empty: it can be sent. */
export type Check = Partial<Record<Field | 'all', Problem>>

export const isOrder = (item: Position | PendingOrder): item is PendingOrder => 'kind' in item

/** Whether nobody knows what became of an earlier order. Then no new one may go out, but changes may. */
export const isUnclear = (p: Portfolio) => p.unclear.length > 0 || p.checking.some((c) => c.missing)

/** Everything that this program opens has a comment that begins with TU, or TA for the AI. */
export const isOurs = (comment: string | null) => /^T[UA][0-9a-f]{10}/.test(comment ?? '')

export function toTick(price: number, tick: number | null, digits: number): number {
  return Number((tick ? Math.round(price / tick) * tick : price).toFixed(digits))
}

const up = (side: Side) => (side === 'buy' ? 1 : -1)
const good = (value: number) => Number.isFinite(value) && value > 0

/** Whether `value` is beyond `from` in a direction, and far enough. */
function beyond(value: number, from: number, direction: number, distance: number): Problem | undefined {
  const gap = (value - from) * direction
  const tiny = from * 1e-10
  return gap <= tiny ? 'wrongSide' : gap < distance - tiny ? 'tooNear' : undefined
}

function put(check: Check, field: Field, problem: Problem | undefined) {
  if (problem) check[field] ??= problem
}

function stops(check: Check, side: Side, from: number, values: { sl?: number | null; tp?: number | null }, distance: number) {
  for (const field of ['sl', 'tp'] as const) {
    const value = values[field]
    if (value === null || value === undefined) continue
    put(check, field, good(value) ? beyond(value, from, up(side) * (field === 'tp' ? 1 : -1), distance) : 'missing')
  }
}

/** What a position could be closed at right now. Its stops trigger there, too. */
export const exit = (side: Side, q: Prices) => (side === 'buy' ? q.bid : q.ask)
export const entry = (side: Side, q: Prices) => (side === 'buy' ? q.ask : q.bid)

/** Where an order opens its position. null: not known yet. */
export function opens(o: Pick<OrderValues, 'side' | 'kind' | 'price' | 'limit'>, q: Prices | null): number | null {
  if (o.kind === 'market') return q && entry(o.side, q)
  const at = o.kind === 'stopLimit' ? o.limit : o.price
  return at !== null && good(at) ? at : null
}

/** The kind of order that waits at a price. */
export const kindAt = (side: Side, price: number, q: Prices): OrderKind => ((price - entry(side, q)) * up(side) < 0 ? 'limit' : 'stop')

function prices(check: Check, o: Omit<OrderValues, 'volume'>, c: Contract, q: Prices) {
  const distance = c.stopsDistance
  if (o.kind !== 'market') {
    const way = up(o.side) * (o.kind === 'limit' ? -1 : 1)
    if (o.price === null || !good(o.price)) check.price = 'missing'
    else put(check, 'price', beyond(o.price, entry(o.side, q), way, distance))
    if (o.kind === 'stopLimit') {
      if (o.limit === null || !good(o.limit)) check.limit = 'missing'
      else if (o.price !== null && good(o.price)) put(check, 'limit', beyond(o.limit, o.price, -way, distance))
    }
  }
  const from = o.kind === 'market' ? exit(o.side, q) : opens(o, q)
  if (from !== null) stops(check, o.side, from, o, distance)
}

/** Whether an order can have these lots, after rounding them down. */
export function isVolume(c: Contract, volume: number | null): boolean {
  if (volume === null || !good(volume) || !c.volumeStep || c.volumeMin === null || c.volumeMax === null) return false
  const lots = lotsDown(volume, c.volumeStep)
  return lots >= c.volumeMin && lots <= c.volumeMax
}

/** A new order. */
export function checkOrder(o: OrderValues, c: Contract | null, q: Prices | null): Check {
  if (!c) return { all: 'loading' }
  if (!q || (o.kind === 'market' && !q.fresh)) return { all: 'noQuote' }
  const check: Check = {}
  if (!(o.side === 'buy' ? c.canBuy : c.canSell)) check.all = 'direction'
  else if (!isVolume(c, o.volume)) check.all = 'volume'
  prices(check, o, c, q)
  return check
}

export interface Changes { price?: number; sl?: number | null; tp?: number | null }

/** A change of something that exists. For a position only what changes counts, the rest is there already. */
export function checkChange(item: Position | PendingOrder, to: Changes, c: Contract | null, q: Prices | null): Check {
  if (!c) return { all: 'loading' }
  if (!q) return { all: 'noQuote' }
  const check: Check = {}
  if (isOrder(item)) {
    const { side, kind, stopLimitPrice: limit, price, sl, tp } = item
    prices(check, { side, kind, price, limit, sl, tp, ...to }, c, q)
    // Its own limit cannot be moved, so it is the trigger that is wrong.
    if (check.limit) put(check, 'price', check.limit)
    delete check.limit
    // Without a new price the market may be anywhere.
    if (to.price === undefined) delete check.price
  } else stops(check, item.side, exit(item.side, q), to, c.stopsDistance)
  return check
}

export const problemOf = (check: Check): Problem | null => check.all ?? check.price ?? check.limit ?? check.sl ?? check.tp ?? null

/** What a stop loss or take profit earns, and what the one is worth against the other. */
export interface Estimate { money: number | null; percent: number | null }

export function estimate(side: Side, from: number | null, to: number, unitValue: number | null, balance: number): Estimate {
  const money = from === null ? null : earns(side, from, to, unitValue)
  return { money, percent: money === null || !(balance > 0) ? null : (money / balance) * 100 }
}

/** Reward by risk. null without both, or if the stop loss is not a loss. */
export function ratio(side: Side, from: number | null, sl: number | null, tp: number | null): number | null {
  if (from === null || sl === null || tp === null) return null
  const [risk, reward] = [(from - sl) * up(side), (tp - from) * up(side)]
  return risk > 0 && reward > 0 ? reward / risk : null
}
