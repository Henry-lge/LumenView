import { call } from '../api'
import type { OrderRequest, Side } from '../core/trade'

// What crates/prop knows about the rules of an account. The program keeps them
// and checks every order, this window only shows them.

export interface Amount { value: number; /** Of the starting balance, otherwise money. */ percent: boolean }
export const zones = ['broker', 'utc', 'london', 'berlin', 'newYork'] as const
export type Zone = (typeof zones)[number]
export type Base = 'balance' | 'equity' | 'higher'
export type Follows = 'nothing' | 'equity' | 'balance' | 'dayEnd'
export type Unlock = 'nextDay' | 'confirmed'
export type Limit = 'daily' | 'max'
export interface Own { name: string; text: string; done: boolean }

/** null: no such rule. */
export interface Profile {
  name: string
  startBalance: number
  /** Unix milliseconds, UTC, like all times here. */
  since: number
  reset: { minutes: number; zone: Zone }
  daily: { limit: Amount; base: Base } | null
  max: { limit: Amount; follows: Follows; stopsAtStart: boolean } | null
  target: Amount | null
  tradingDays: number | null
  gainDays: { count: number; gain: Amount } | null
  bestDay: number | null
  lots: { perOrder: number | null; perSymbol: number | null; total: number | null }
  openTrades: number | null
  noHedging: boolean
  /** Missing: off. */
  requireStop?: boolean
  news: number | null
  weekend: number | null
  own: Own[]
  warnAt: number | null
  lock: boolean
  early: number
  unlock: Unlock
}

export interface LimitStatus {
  level: 'fine' | 'warn' | 'broken' | 'unknown'
  limit: number
  from: number
  /** `from` is only the best that is known. */
  approximate: boolean
  floor: number
  left: number | null
  used: number | null
}

export interface DayCount { needed: number; done: number; today: boolean; gain: number | null }
export interface Count { now: number; limit: number; kept: boolean }
export interface Day { begin: number; balance: number; result: number; opened: number; gained: boolean; floor: number | null }

export interface Status {
  at: number
  balance: number
  equity: number | null
  dayBegin: number
  nextReset: number
  today: number
  daily: LimitStatus | null
  max: LimitStatus | null
  target: { target: number; gained: number; left: number; reached: boolean } | null
  tradingDays: DayCount | null
  gainDays: DayCount | null
  bestDay: { percent: number | null; limit: number; kept: boolean } | null
  lots: Count | null
  tooManyLots: { symbol: string; volume: number }[]
  openTrades: Count | null
  hedged: string[]
  openAtWeekend: boolean
  locked: Limit | null
  lockedUntil: number | null
  mayLift: boolean
  waiting: number
  mismatch: number | null
  days: Day[]
}

export type Problem =
  | 'locked' | 'unknown' | 'noStop' | 'dailyLoss' | 'maxLoss' | 'lotsPerOrder' | 'lotsPerSymbol' | 'lotsTotal'
  | 'openTrades' | 'hedging' | 'news' | 'weekend'

export type Entry = { at: number } & (
  | { kind: 'warned' | 'broken'; limit: Limit }
  | { kind: 'refused'; symbol: string; volume: number; side: Side; problems: Problem[] }
  | { kind: 'lifted' | 'created' | 'changed' | 'corrected' | 'restarted' }
)

export interface Verdict { loss: number | null; others: number | null; unlimited: boolean; problems: Problem[]; refused: boolean }

/** Of the account that is logged in. */
export interface View {
  accountId: string | null
  profile: Profile | null
  /** Its days come from `rulesApi.read`. */
  status: Status | null
  noted: number | null
  unreadable: boolean
  unsaved: boolean
}

export interface Details { profile: Profile | null; status: Status | null; log: Entry[]; unreadable: boolean }
/** `status` is from the last time that the account was logged in. */
export interface Overview { accountId: string; profile: Profile; locked: Limit | null; lockedUntil: number | null; status: Status | null }

export const rulesApi = {
  all: () => call<Overview[]>('rules'),
  read: (accountId: string) => call<Details>('rules/read', { accountId }),
  set: (accountId: string, profile: Profile) => call<void>('rules/set', { accountId, profile }),
  remove: (accountId: string) => call<void>('rules/remove', { accountId }),
  lift: (accountId: string) => call<void>('rules/lift', { accountId }),
  restart: (accountId: string, startBalance: number) => call<void>('rules/restart', { accountId, startBalance }),
  correct: (accountId: string, base: number | null, peak: number | null) => call<void>('rules/correct', { accountId, base, peak }),
  /** null: there are no rules. */
  check: (accountId: string, order: OrderRequest) =>
    call<Verdict | null>('rules/check', { accountId, order: { ...order, maxDeviationPoints: null, comment: null } }),
}
