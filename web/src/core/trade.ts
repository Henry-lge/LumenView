import { call, practiceId } from '../api'

// Everything the interface needs to trade, see docs/core-api.md. A rejected
// promise means that certainly nothing was sent, except for 'program': then
// the program stopped answering and the order may be on its way.

export type Side = 'buy' | 'sell'
export type OrderKind = 'market' | 'limit' | 'stop' | 'stopLimit'
export type OrderStatus = 'filled' | 'partial' | 'placed' | 'rejected' | 'unknown'
export type Blocked = 'noAccount' | 'readOnly' | 'notHedging'
/** Whose money it is, only from what the server says. `unknown` is to be treated as real. */
export type AccountKind = 'demo' | 'real' | 'unknown'

export type TradeError =
  | 'notConnected' | 'unknownSymbol' | 'noQuote' | 'invalidArgument' | 'tradingDisabled' | 'limitExceeded'
  | 'notOwned' | 'notFound' | 'notSent' | 'unconfirmed' | 'unclearOrder' | 'notTighter' | 'ruleBroken' | 'rulesUnknown'
  | 'timeout' | 'protocol' | 'internal'

/** The server does not say whether there is one. The value is null then. */
export interface Unknown { sl: boolean; tp: boolean }

export interface Position {
  ticket: string
  symbol: string
  side: Side
  volume: number
  openPrice: number
  sl: number | null
  tp: number | null
  unknown: Unknown
  profit: number | null
  swap: number | null
  comment: string | null
  /** What it earns if the price rises by 1 (falls, for a short one), in the account's currency. */
  unitValue: number | null
}

export interface PendingOrder {
  ticket: string
  symbol: string
  side: Side
  kind: OrderKind
  volume: number
  price: number
  stopLimitPrice: number | null
  sl: number | null
  tp: number | null
  unknown: Unknown
  comment: string | null
}

export interface OrderRequest {
  /** One per intended order. The same id is never sent twice. */
  clientOrderId: string
  symbol: string
  side: Side
  kind: OrderKind
  volume: number
  price: number | null
  stopLimitPrice: number | null
  sl: number | null
  tp: number | null
}

export interface OrderResult {
  clientOrderId: string | null
  status: OrderStatus
  ticket: string | null
  price: number | null
  volume: number | null
  retcode: number | null
}

export interface Portfolio {
  accountId: string
  currency: string
  balance: number
  credit: number
  kind: AccountKind
  /** null: orders can be sent. */
  blocked: Blocked | null
  positions: Position[]
  orders: PendingOrder[]
  /** Orders whose fate is not known. `at` is in Unix milliseconds. */
  unclear: (OrderRequest & { at: number })[]
  /** Reported as executed, but not listed by the server so far. */
  checking: Checking[]
  /** Why positions and orders may be wrong or old. null: they are certain. */
  problem: TradeError | null
}

/** What a position is looked after for, as long as the program runs. Differences of prices, not pips. */
export interface Rules {
  breakEven: { at: number | null; afterTarget: boolean; plus: number } | null
  trail: { distance: number; from: number; step: number } | null
  /** Parts to close, the nearest first. `percent` is of the volume at first. */
  targets: { price: number; percent: number }[]
}

/** See crates/manager. */
export interface CarePlan {
  ticket: string
  symbol: string
  rules: Rules
  progress: ({ is: 'waiting' | 'skipped' } | { is: 'sending'; before: number; lots: number } | { is: 'done'; lots: number })[]
  volume: number | null
  paused: { why: 'unclear' | 'changed' | 'unknownStops' | 'lost' } | { why: 'refused'; retcode: number | null } | null
}

export interface CarePlans {
  accountId: string
  plans: CarePlan[]
  /** Why plans of earlier are missing. */
  problem?: 'damaged' | 'unreadable' | null
}

export interface Checking extends OrderRequest {
  ticket: string
  filled: number
  filledPrice: number | null
  /** Unix milliseconds. */
  at: number
  /** It should have shown up by now. */
  missing: boolean
}

/** What an order form needs to know. null means unknown. */
export interface Contract {
  tickSize: number | null
  volumeMin: number | null
  volumeMax: number | null
  volumeStep: number | null
  /** What one lot earns if the price moves by 1, in the account's currency. */
  unitValue: number | null
  /** How many units one lot is. */
  contractSize?: number | null
  /** Of the account. The broker may ask for more margin with some symbols. */
  leverage?: number | null
  /** How far prices of orders and stops must be from the market at least. */
  stopsDistance: number
  canBuy: boolean
  canSell: boolean
}

type Change = 'keep' | 'clear' | { set: number }
const change = (now: number | null, before: number | null, unknown: boolean): Change =>
  now === before && !unknown ? 'keep' : now === null ? 'clear' : { set: now }

/** An account in this window that takes orders instead of the broker. */
export interface Practice {
  accountId: string
  place(order: OrderRequest): Promise<OrderResult>
  modify(ticket: string, to: { price?: number | null; sl: number | null; tp: number | null }): Promise<OrderResult>
  cancel(ticket: string): Promise<OrderResult>
  close(ticket: string, volume: number | null): Promise<OrderResult>
}

let practice: Practice | null = null
/** Only for `practice/venue.ts`. */
export const setPractice = (account: Practice | null) => void (practice = account)

/**
 * The account in this window if the order is for one, null for the broker.
 * An order for the broker still ends at the lock in `api.ts` while the user
 * practises, and so does one for an account that is not in use any more.
 */
const own = (accountId: string) => (accountId.startsWith(practiceId) && practice?.accountId === accountId ? practice : null)

export const trade = {
  contract: (symbol: string) => call<Contract>('trade/contract', { symbol }),
  place: (accountId: string, order: OrderRequest) => own(accountId)?.place(order) ?? call<OrderResult>('trade/place', { accountId, order }),
  /** Only sends what differs from `before` or was unknown. `onlyTighter`: and only if the stop loss is closer than the present one. */
  modify: (
    accountId: string,
    before: Position | PendingOrder,
    to: { price?: number | null; sl: number | null; tp: number | null },
    onlyTighter = false,
  ) =>
    own(accountId)?.modify(before.ticket, to) ?? call<OrderResult>('trade/modify', {
      accountId,
      ticket: before.ticket,
      change: { price: to.price ?? null, sl: change(to.sl, before.sl, before.unknown.sl), tp: change(to.tp, before.tp, before.unknown.tp), ...(onlyTighter && { onlyTighter }) },
    }),
  cancel: (accountId: string, ticket: string) => own(accountId)?.cancel(ticket) ?? call<OrderResult>('trade/cancel', { accountId, ticket }),
  close: (accountId: string, ticket: string, volume: number | null) =>
    own(accountId)?.close(ticket, volume) ?? call<OrderResult>('trade/close', { accountId, ticket, volume }),
  /** Replaces the plan of a position or a pending order. An error means that the old one stays. */
  setPlan: (accountId: string, ticket: string, rules: Rules) => call<void>('trade/plan/set', { accountId, ticket, rules }),
  removePlan: (accountId: string, ticket: string) => call<void>('trade/plan/remove', { accountId, ticket }),
  resumePlan: (accountId: string, ticket: string) => call<void>('trade/plan/resume', { accountId, ticket }),
  dismiss: (accountId: string, clientOrderId: string) => call<void>('trade/dismiss', { accountId, clientOrderId }),
}

/** Whole steps, never more than asked for. */
export function lotsDown(value: number, step: number): number {
  return Number((Math.floor(value / step + 1e-6) * step).toFixed(8))
}

/** What a move from one price to another earns, without costs. */
export function earns(side: Side, from: number, to: number, unitValue: number | null): number | null {
  return unitValue === null ? null : (side === 'buy' ? to - from : from - to) * unitValue
}
