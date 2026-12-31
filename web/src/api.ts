import type { Entry } from './journal/store'
import type { Deal } from './journal/trades'
import type { Depth } from './depth/book'
import type { Offers } from './market/types'
import type { Outcome, Plugin, Right, View as PluginView, Work } from './plugins/types'
import type { CarePlans, OrderResult, Portfolio, TradeError } from './core/trade'
import type { View } from './rules/model'

export type Phase = 'loggedOut' | 'connecting' | 'online' | 'reconnecting' | 'failed'

/** 'session' and 'program' come from this page, the others from the core. */
export type ErrorCode =
  | 'input' | 'busy' | 'notFound' | 'certificate' | 'auth' | 'timeout' | 'network' | 'loggedOut'
  | 'setup' | 'session' | 'program'

export interface State {
  phase: Phase
  server: string
  since: number
  error?: ErrorCode
  simulation: boolean
  clockOffset: number | null
  /** The login data came from .env or the environment. */
  fromEnv?: boolean
  /** Waits for the user's decision, only for such a login. */
  certificate?: Certificate
}

/** What the program tells about .env. It never sends login data. */
export interface EnvHint {
  server: string | null
  openPermissions: boolean
  problem: boolean
}

export interface Settings {
  server: string
  symbol: string
  timeframe: string
  pine?: unknown
  /** What `analysis/store.ts` stored. */
  analysis?: unknown
  /** What `desk.ts` stored. */
  layouts?: unknown
  /** What `appearance.ts` stored. */
  appearance?: unknown
  /** The accounts on which moved lines of orders are sent without asking. */
  confirmFreeAccounts?: string[]
}

import type { Scan } from './screener/filter'

export interface Quote {
  symbol: string
  bid: number
  ask: number
  digits: number
  serverTime: number
  received: number
}

/** time is in seconds on the server's clock. */
export interface Bar {
  time: number
  open: number
  high: number
  low: number
  close: number
  volume: number
}

/** Why there is no recording of a time. */
export type Missed = 'closed' | 'connection' | 'notFollowed' | 'lost'

/** The ticks that were recorded on one day. All times in milliseconds on the server's clock. */
/** How well the connection to the broker works. null: nobody knows. */
export interface Pulse {
  answerMs: number | null
  /** Over the last hour, `at` in Unix milliseconds. */
  answers: { at: number; ms: number | null }[]
  /** Of the symbol asked for, over the last minute. */
  ticksPerSecond: number | null
}

export interface RecordedDay {
  day: number
  count: number
  first: number
  last: number
  gaps: { from: number; to: number; kind: { notRecorded: Missed } }[]
  damaged: boolean
}

export interface RecordedTick {
  time: number
  /** Arrival in UTC. */
  at: number
  bid: number
  ask: number
  /** null: the server does not tell. */
  last: number | null
  volume: number | null
  gap: Missed | null
}

export interface Recording {
  ticks: RecordedTick[]
  /** There are older ones in the time asked for. */
  more: boolean
  damaged: boolean
}

/** Ticks from files that the user imported, on the server's clock. They are not from the broker. */
export interface ImportedTimes {
  /** false: there are some, but the clock of the broker is not known yet, so nobody can tell where they belong. */
  placed: boolean
  /** false: the clock of the broker is derived for that time, not measured. */
  certain: boolean
  /** The times without a gap in milliseconds, their ends exclusive. */
  spans: [from: number, to: number][]
}

/** One symbol in the archive. All times in milliseconds on the server's clock. */
export interface Recorded {
  source: string
  /** Of the account that is logged in. */
  own: boolean
  symbol: string
  recording: boolean
  /** What the user chose. null: whenever its prices come anyway. */
  choice: boolean | null
  bytes: number
  /** The first and the last day with ticks. */
  ticks: [from: number, to: number] | null
  tickDays: number
  /** The first candle of any timeframe. */
  candles: number | null
  timeframes: string[]
}

export interface RecordLimits { on: boolean; megabytes: number; tickDays: number | null; candleDays: number | null }

export interface Records {
  limits: RecordLimits
  bytes: number
  problem: 'write' | 'read' | 'full' | null
  clock: { offsetMinutes: number; certain: boolean; summer: string | null } | null
  symbols: Recorded[]
}

/** The search for candles that were missed. `last` in UTC. */
export interface RecordChecks { on: boolean; last: number | null; running: boolean; failed: boolean }

/** A file with ticks, before it is stored. Times in UTC. */
export interface ImportFile {
  ticks: number
  first: number | null
  last: number | null
  broken: number
  brokenLines: number[]
  gaps: [from: number, to: number][]
  moreGaps: boolean
  /** Ticks that the archive has from its time. */
  already: number
}
export type ImportZone = 'est' | 'utc'

export interface SymbolInfo {
  name: string
  description: string
  path: string
  digits: number
}

export interface Broker {
  company: string
  servers: string[] | null
}

export interface Certificate {
  server: string
  address: string
  sha256: string
  subject: string
  issuer: string
  notAfter: string
  /** Names a public authority vouches for, null if none does. */
  validFor: string[] | null
  changed: boolean
}

export interface Batch {
  state?: State
  quotes?: Quote[]
  chart?: { symbol: string; timeframe: string; bars: Bar[] }
  portfolio?: Portfolio
  results?: OrderResult[]
  plans?: CarePlans
  rules?: View
  /** The whole book of each symbol that changed. */
  depth?: Depth[]
}

/** An account that the program remembers. Its number never comes here as a whole, and its password is nowhere. */
export interface KnownAccount { id: string; server: string; /** The last digits. */ ending: string }

export class ApiError extends Error {
  constructor(
    readonly code: ErrorCode | TradeError,
    readonly certificate?: Certificate,
  ) {
    super(code)
  }
}

export function codeOf(err: unknown): ErrorCode {
  return err instanceof ApiError ? (err.code as ErrorCode) : 'network'
}

/** What may go to the program about trading while the user practises. Everything else is new or sends something. */
const harmless = new Set(['trade/contract', 'trade/dismiss'])
/** Accounts that only exist in this window begin like this. The core knows none of them. */
export const practiceId = 'practice:'
/** Until `practice/venue.ts` knows which account the user chose, nothing trades. */
let practising = true
/** Whether the window trades on an account of its own. Then nothing that trades leaves it, see `practice/venue.ts`. */
export const lockTrading = (on: boolean) => void (practising = on)

function mayLeave(name: string, body: object): boolean {
  if (!name.startsWith('trade/') || name === 'trade/contract') return true
  const id = 'accountId' in body ? body.accountId : undefined
  return !(typeof id === 'string' && id.startsWith(practiceId)) && (!practising || harmless.has(name))
}

export async function call<T>(name: string, body: object = {}): Promise<T> {
  if (!mayLeave(name, body)) throw new ApiError('tradingDisabled')
  let resp: Response
  try {
    const init = { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }
    const send = (keepalive: boolean) => fetch(`/api/${name}`, { ...init, keepalive })
    // Settings are also saved while the window closes. Browsers limit the size
    // of such requests, so a large one goes out the normal way.
    resp = await (name.startsWith('settings/') ? send(true).catch(() => send(false)) : send(false))
  } catch {
    throw new ApiError('program')
  }
  if (resp.status === 204) return undefined as T
  const data = await resp.json().catch(() => null)
  if (!resp.ok) throw new ApiError(data?.code ?? 'input', data?.certificate)
  return data as T
}

export const api = {
  session: (code: string) => call<void>('session', { code }),
  state: () => call<{ state: State; settings: Settings; env?: EnvHint }>('state'),
  search: (query: string) => call<Broker[]>('search', { query }),
  /** `remember`: for the list of accounts, never the password. */
  login: (server: string, login: number, password: string, remember: boolean) => call<void>('login', { server, login, password, remember }),
  accounts: () => call<KnownAccount[]>('accounts'),
  loginKnown: (id: string, password: string) => call<void>('login/known', { id, password }),
  forgetAccount: (id: string) => call<void>('accounts/forget', { id }),
  /** Repeats the login from .env after its certificate was confirmed. */
  loginFromEnv: () => call<void>('login/env'),
  trust: (server: string, sha256: string) => call<void>('trust', { server, sha256 }),
  /** Waits for orders that are on their way, 'busy' if that takes too long. `atOnce` does not wait. */
  logout: (atOnce = false) => call<void>('logout', { atOnce }),
  reconnect: () => call<void>('reconnect'),
  /** Times in Unix milliseconds on the server's clock. */
  deals: (accountId: string, from: number, to: number) => call<Deal[]>('account/deals', { accountId, from, to }),
  journal: (accountId: string) => call<Record<string, Entry>>('journal', { accountId }),
  setNote: (accountId: string, position: string, note: string) => call<void>('journal/note', { accountId, position, note }),
  /** Replaces the lists that are given, see `Stored` in `journal/tags.ts`. */
  setTags: (accountId: string, position: string, lists: { tags?: string[]; own?: string[]; hidden?: string[] }) => call<void>('journal/tags', { accountId, position, ...lists }),
  picture: (accountId: string, position: string) => call<string>('journal/picture', { accountId, position }),
  plugins: () => call<PluginView>('plugins'),
  pluginSource: (id: string) => call<string>('plugins/read', { id }),
  addPlugin: (source: string) => call<Plugin>('plugins/add', { source }),
  /** `hash` is that of the text that the user saw. */
  allowPlugin: (id: string, hash: string, rights: Right[]) => call<Plugin>('plugins/on', { id, hash, rights }),
  stopPlugin: (id: string) => call<void>('plugins/off', { id }),
  removePlugin: (id: string) => call<void>('plugins/remove', { id }),
  runPlugin: (id: string, work: Work) => call<Outcome>('plugins/run', { id, work }),
  market: () => call<Offers>('market'),
  /** The text of an entry. Certainly the one whose checksum is in the list. */
  marketRead: (id: string, version: string) => call<string>('market/read', { id, version }),
  /** As a data URL. null removes it. */
  setPicture: (accountId: string, position: string, picture: string | null) => call<void>('journal/picture/set', { accountId, position, picture }),
  symbols: () => call<SymbolInfo[]>('symbols'),
  setPine: (value: unknown) => call<void>('settings/pine', { value }),
  setLayouts: (value: unknown) => call<void>('settings/layouts', { value }),
  setAppearance: (value: unknown) => call<void>('settings/appearance', { value }),
  setWithoutConfirmation: (accountId: string, without: boolean) => call<void>('settings/confirmation', { accountId, without }),
  watchlist: () => call<string[]>('watchlist'),
  startScreener: (symbols: string[], timeframe: string) => call<void>('screener/start', { symbols, timeframe }),
  stopScreener: () => call<void>('screener/stop'),
  readScreener: (id: number, from: number) => call<Scan>('screener/read', { id, from }),
  /** What `watchlists/store.ts` stored for this broker. */
  watchlists: () => call<unknown>('watchlist/lists'),
  setWatchlist: (symbols: string[], lists: unknown) => call<void>('watchlist/set', { symbols, lists }),
  /** Quotes for these symbols, also if they are in no list and no chart. */
  watch: (symbols: string[]) => call<void>('watch', { symbols }),
  history: (symbol: string, timeframe: string, before: number, count: number) =>
    call<Bar[] | null>('history', { symbol, timeframe, before, count }),
  connection: (symbol: string) => call<Pulse | null>('connection', { symbol }),
  records: () => call<Records>('archive/state'),
  recordSymbol: (symbol: string, on: boolean | null) => call('archive/record', { symbol, on }),
  recordLimits: (limits: RecordLimits) => call('archive/limits', limits),
  recordChecks: () => call<RecordChecks>('archive/checks'),
  recordCheck: () => call<RecordChecks>('archive/check'),
  turnRecordChecks: (on: boolean) => call('archive/turn', { on }),
  openRecords: () => call('archive/open'),
  importBegin: (zone: ImportZone) => call<number>('import/begin', { zone }),
  importPiece: (id: number, text: string) => call('import/piece', { id, text }),
  importCheck: (id: number, symbol: string) => call<ImportFile>('import/check', { id, symbol }),
  importStore: (id: number, symbol: string) => call<ImportFile>('import/store', { id, symbol }),
  importDrop: (id: number) => call('import/drop', { id }),
  recordedDays: (symbol: string, from: number, to: number) => call<RecordedDay[]>('archive/days', { symbol, from, to }),
  importedTimes: (symbol: string, from: number, to: number) => call<ImportedTimes>('archive/imported', { symbol, from, to }),
  importedTicks: (symbol: string, from: number, to: number) => call<Recording>('archive/importedTicks', { symbol, from, to }),
  recordedTicks: (symbol: string, from: number, to: number) => call<Recording>('archive/ticks', { symbol, from, to }),
}
