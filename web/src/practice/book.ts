import { ApiError, type Bar, practiceId } from '../api'
import type { Contract, OrderRequest, OrderResult, PendingOrder, Portfolio, Position, Practice, Side } from '../core/trade'
import { lotsDown } from '../core/trade'
import { type Changes, checkChange, checkOrder, entry, exit, isOrder, type Prices, problemOf, type Problem } from '../trading/rules'

// An account that only exists in this window. Its orders are filled with the
// prices it gets, from ticks or from candles:
//
// - Candles are made of bids. The ask is the bid plus the spread.
// - Stop losses and stop orders get the price they ask for, or a worse one if
//   the price jumps over it. Take profits and limit orders get a better one then.
// - A candle does not tell what came first. If it touches both the stop loss
//   and the take profit, the stop loss counts.
// - A candle that opens a position only counts for its take profit if the
//   price must have come there afterwards.
// - The commission is per lot and side. There is no swap and no margin.

export interface Costs {
  /** Per lot, when opening and once more when closing, in the account's currency. */
  commission: number
}

export type Why = 'user' | 'sl' | 'tp'

/** A position that is over, or the part of one. */
export interface Closed {
  ticket: string
  symbol: string
  side: Side
  volume: number
  /** Seconds on the server's clock. */
  openTime: number
  openPrice: number
  closeTime: number
  closePrice: number
  why: Why
  /** The first stop loss that limited a loss. Missing in what older versions saved. */
  stopLoss?: number
  /** With both commissions. */
  profit: number
}

interface Extra {
  time: number
  /** What one lot earns if the price moves by 1. */
  unit: number
  /** Paid for what is still open. */
  paid: number
  /** See `Closed`. */
  stop?: number
}

export interface Saved {
  start: number
  balance: number
  next: number
  positions: Position[]
  orders: PendingOrder[]
  extra: Record<string, Extra>
  closed: Closed[]
}

const none = { sl: false, tp: false }
const mostClosed = 2000
const cents = (x: number) => Math.round(x * 100) / 100

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const finite = (x: unknown): x is number => typeof x === 'number' && Number.isFinite(x)
const numbers = (x: Record<string, unknown>, ...keys: string[]) => keys.every((k) => finite(x[k]))

export function fresh(start: number): Saved {
  return { start, balance: start, next: 1, positions: [], orders: [], extra: {}, closed: [] }
}

/** null if anything of it is not as it should be: half an account would show wrong numbers. */
export function readSaved(value: unknown): Saved | null {
  if (!isRecord(value) || !numbers(value, 'start', 'balance', 'next') || !isRecord(value.extra)) return null
  const { extra } = value
  const item = (x: unknown): x is Record<string, unknown> =>
    isRecord(x) && typeof x.ticket === 'string' && typeof x.symbol === 'string' && (x.side === 'buy' || x.side === 'sell') && numbers(x, 'volume')
  const lists = [value.positions, value.orders, value.closed]
  if (!lists.every((l) => Array.isArray(l) && l.every(item))) return null
  const [positions, orders, closed] = lists as Record<string, unknown>[][]
  const known = (x: Record<string, unknown>) => {
    const e = extra[x.ticket as string]
    return isRecord(e) && numbers(e, 'time', 'unit', 'paid')
  }
  const sound = positions!.every((p) => numbers(p, 'openPrice', 'unitValue') && known(p)) && orders!.every((o) => numbers(o, 'price') && known(o))
    && closed!.every((c) => numbers(c, 'openTime', 'openPrice', 'closeTime', 'closePrice', 'profit') && (c.stopLoss === undefined || finite(c.stopLoss)))
  return sound ? (value as unknown as Saved) : null
}

/** The server's codes for the same mistakes, so that the same words explain them. */
const codes: Record<Problem, number> = {
  loading: 10021, noQuote: 10021, direction: 10017, volume: 10014, missing: 10015, wrongSide: 10016, tooNear: 10016,
}

export interface Market {
  prices(symbol: string): Prices | null
  contract(symbol: string): Contract | null
  /** Seconds on the server's clock. */
  now(): number
}

/** A stop at the entry or beyond it says nothing about the risk. */
const firstStop = (extra: Extra, p: Pick<Position, 'side' | 'openPrice'>, sl: number | null): Pick<Extra, 'stop'> =>
  extra.stop === undefined && sl !== null && (p.side === 'buy' ? sl < p.openPrice : sl > p.openPrice) ? { stop: sl } : {}

export class Book implements Practice {
  /** Counts up when an account begins anew, so that no draft survives that. */
  private static count = 0
  readonly accountId = `${practiceId}${++Book.count}`
  private shown: Portfolio

  constructor(
    private data: Saved, readonly currency: string, private market: Market, private costs: () => Costs,
    private changed: () => void, private report: (result: OrderResult) => void,
  ) {
    this.shown = this.build()
  }

  /** The same object until something changes. */
  portfolio = () => this.shown
  saved = () => this.data
  symbols = () => [...new Set([...this.data.positions, ...this.data.orders].map((x) => x.symbol))]

  private build(): Portfolio {
    const { balance, positions, orders } = this.data
    return { accountId: this.accountId, currency: this.currency, balance, credit: 0, kind: 'demo', blocked: null, positions, orders, unclear: [], checking: [], problem: null }
  }

  /** Takes over what was saved before, for going back in time. */
  restore(data: Saved) {
    this.set(data)
  }

  private set(part: Partial<Saved>) {
    this.data = { ...this.data, ...part }
    this.shown = this.build()
    this.changed()
  }

  private result(status: OrderResult['status'], ticket: string | null, more: Partial<OrderResult> = {}): OrderResult {
    return { clientOrderId: null, status, ticket, price: null, volume: null, retcode: null, ...more }
  }

  private equity(): number {
    return this.data.balance + this.data.positions.reduce((sum, p) => {
      const q = this.market.prices(p.symbol)
      return sum + (q ? (exit(p.side, q) - p.openPrice) * (p.side === 'buy' ? 1 : -1) * p.unitValue! : 0)
    }, 0)
  }

  async place(order: OrderRequest): Promise<OrderResult> {
    const { symbol, side, kind, price, stopLimitPrice, sl, tp } = order
    const contract = this.market.contract(symbol)
    const q = this.market.prices(symbol)
    // Without its value in the account's currency a profit would be invented.
    if (!contract?.unitValue || !contract.volumeStep) throw new ApiError('noQuote')
    const problem = problemOf(checkOrder({ side, kind, volume: order.volume, price, limit: stopLimitPrice, sl, tp }, contract, q))
    const refuse = (retcode: number) => this.result('rejected', null, { clientOrderId: order.clientOrderId, retcode })
    if (problem || !q) return refuse(codes[problem ?? 'noQuote'])
    if (this.equity() <= 0) return refuse(10019)
    const volume = lotsDown(order.volume, contract.volumeStep)
    // Unlike any ticket of a broker: what is said about those must never mean this one.
    const ticket = `P${this.data.next}`
    // Like everything that LumenView sends, so that nothing warns of a foreign program.
    const comment = `TU${this.data.next.toString(16).padStart(10, '0')}`
    const pending: PendingOrder = { ticket, symbol, side, kind, volume, price: price ?? 0, stopLimitPrice, sl, tp, unknown: none, comment }
    const extra = { ...this.data.extra, [ticket]: { time: this.market.now(), unit: contract.unitValue, paid: 0 } }
    if (kind !== 'market') {
      this.set({ next: this.data.next + 1, orders: [...this.data.orders, pending], extra })
      return this.result('placed', ticket, { clientOrderId: order.clientOrderId })
    }
    const at = entry(side, q)
    this.data = { ...this.data, next: this.data.next + 1, extra }
    this.open(pending, at, this.market.now())
    return this.result('filled', ticket, { clientOrderId: order.clientOrderId, price: at, volume })
  }

  private open(o: PendingOrder, at: number, time: number) {
    const extra = this.data.extra[o.ticket]!
    const paid = cents(this.costs().commission * o.volume)
    const position: Position = {
      ticket: o.ticket, symbol: o.symbol, side: o.side, volume: o.volume, openPrice: at, sl: o.sl, tp: o.tp, unknown: none,
      profit: null, swap: null, comment: o.comment, unitValue: extra.unit * o.volume,
    }
    this.set({
      balance: cents(this.data.balance - paid), orders: this.data.orders.filter((x) => x.ticket !== o.ticket),
      positions: [...this.data.positions, position], extra: { ...this.data.extra, [o.ticket]: { ...extra, time, paid, ...firstStop(extra, position, o.sl) } },
    })
  }

  private end(p: Position, volume: number, at: number, time: number, why: Why) {
    const { extra: all, balance, positions, closed } = this.data
    const extra = all[p.ticket]!
    const share = volume / p.volume
    const fee = cents(this.costs().commission * volume)
    const paid = share === 1 ? extra.paid : cents(extra.paid * share)
    const gross = cents((at - p.openPrice) * (p.side === 'buy' ? 1 : -1) * extra.unit * volume)
    const rest = Number((p.volume - volume).toFixed(8))
    const { [p.ticket]: _, ...others } = all
    this.set({
      balance: cents(balance + gross - fee),
      positions: positions.flatMap((x) => (x.ticket !== p.ticket ? [x] : rest > 0 ? [{ ...x, volume: rest, unitValue: extra.unit * rest }] : [])),
      extra: rest > 0 ? { ...all, [p.ticket]: { ...extra, paid: cents(extra.paid - paid) } } : others,
      closed: [...closed, {
        ticket: p.ticket, symbol: p.symbol, side: p.side, volume, openTime: extra.time, openPrice: p.openPrice, closeTime: time, closePrice: at, why, ...(extra.stop !== undefined && { stopLoss: extra.stop }),
        profit: cents(gross - fee - paid),
      }].slice(-mostClosed),
    })
  }

  private find(ticket: string): Position | PendingOrder {
    const item = [...this.data.positions, ...this.data.orders].find((x) => x.ticket === ticket)
    if (!item) throw new ApiError('notFound')
    return item
  }

  async modify(ticket: string, to: { price?: number | null; sl: number | null; tp: number | null }): Promise<OrderResult> {
    const item = this.find(ticket)
    const changes: Changes = {
      ...(isOrder(item) && to.price != null && to.price !== item.price && { price: to.price }),
      ...(to.sl !== item.sl && { sl: to.sl }), ...(to.tp !== item.tp && { tp: to.tp }),
    }
    const problem = problemOf(checkChange(item, changes, this.market.contract(item.symbol), this.market.prices(item.symbol)))
    if (problem) return this.result('rejected', ticket, { retcode: codes[problem] })
    const put = <T extends Position | PendingOrder>(x: T): T => (x.ticket === ticket ? { ...x, ...changes } : x)
    const extra = this.data.extra[ticket]!
    this.set({
      positions: this.data.positions.map(put), orders: this.data.orders.map(put),
      ...(!isOrder(item) && { extra: { ...this.data.extra, [ticket]: { ...extra, ...firstStop(extra, item, to.sl), ...firstStop(extra, item, item.sl) } } }),
    })
    return this.result('placed', ticket)
  }

  async cancel(ticket: string): Promise<OrderResult> {
    if (!isOrder(this.find(ticket))) throw new ApiError('notFound')
    const { [ticket]: _, ...extra } = this.data.extra
    this.set({ orders: this.data.orders.filter((o) => o.ticket !== ticket), extra })
    return this.result('placed', ticket)
  }

  async close(ticket: string, volume: number | null): Promise<OrderResult> {
    const p = this.find(ticket)
    if (isOrder(p)) throw new ApiError('notFound')
    const q = this.market.prices(p.symbol)
    if (!q?.fresh) throw new ApiError('noQuote')
    const lots = volume ?? p.volume
    if (!(lots > 0) || lots > p.volume) throw new ApiError('invalidArgument')
    const at = exit(p.side, q)
    this.end(p, lots, at, this.market.now(), 'user')
    return this.result('filled', ticket, { price: at, volume: lots })
  }

  /** The way of the price since the last call: one tick, or one candle. `time` is when it ends. */
  feed(symbol: string, bar: Pick<Bar, 'open' | 'high' | 'low' | 'close'>, spread: number, time: number) {
    for (const p of this.data.positions) if (p.symbol === symbol) this.stops(p, bar, spread, time)
    for (const o of this.data.orders) if (o.symbol === symbol) this.wait(o, bar, spread, time)
  }

  /** As seen by one side: up is good. */
  private way(side: Side, bar: Pick<Bar, 'open' | 'high' | 'low'>, add: number) {
    const up = side === 'buy' ? 1 : -1
    const [open, high, low] = [bar.open + add, bar.high + add, bar.low + add]
    return { up, open, best: up > 0 ? high : low, worst: up > 0 ? low : high }
  }

  private stops(p: Position, bar: Pick<Bar, 'open' | 'high' | 'low'>, spread: number, time: number, entered?: { target: boolean }) {
    const { up, open, best, worst } = this.way(p.side, bar, p.side === 'buy' ? 0 : spread)
    const [behind, ahead] = [(a: number, b: number) => (a - b) * up <= 0, (a: number, b: number) => (a - b) * up >= 0]
    // In the candle that opened it the begin was before the position.
    const jump = (limit: number, over: boolean) => (!entered && over ? open : limit)
    const over = (at: number, why: Why) => {
      const { volume } = p
      this.end(p, volume, at, time, why)
      this.report(this.result('filled', p.ticket, { price: at, volume }))
    }
    if (p.sl !== null && behind(worst, p.sl)) over(jump(p.sl, behind(open, p.sl)), 'sl')
    else if (p.tp !== null && (!entered || entered.target) && ahead(best, p.tp)) over(jump(p.tp, ahead(open, p.tp)), 'tp')
  }

  private wait(o: PendingOrder, bar: Pick<Bar, 'open' | 'high' | 'low'>, spread: number, time: number) {
    const { up, open, best, worst } = this.way(o.side, bar, o.side === 'buy' ? spread : 0)
    const limit = o.kind === 'limit'
    if (limit ? (worst - o.price) * up > 0 : (best - o.price) * up < 0) return
    if (o.kind === 'stopLimit') {
      // From the next price on it waits as a limit order.
      this.set({ orders: this.data.orders.map((x) => (x === o ? { ...o, kind: 'limit', price: o.stopLimitPrice!, stopLimitPrice: null } : x)) })
      return this.report(this.result('placed', o.ticket))
    }
    const jumped = limit ? (open - o.price) * up <= 0 : (open - o.price) * up >= 0
    const at = jumped ? open : o.price
    this.open(o, at, time)
    this.report(this.result('filled', o.ticket, { price: at, volume: o.volume }))
    const p = this.data.positions.find((x) => x.ticket === o.ticket)!
    // Filled right at the begin, all of the candle came afterwards.
    this.stops(p, bar, spread, time, jumped ? undefined : { target: !limit })
  }
}
