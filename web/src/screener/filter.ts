import type { LevelKind } from '../analysis/types'
import type { Timeframe } from '../core/feed'

// The answers of crates/analysis/src/scan.rs, and what the user wants to see of them.

export interface Signal<K> { kind: K; up: boolean; price: number; ago: number }

export interface Finding {
  symbol: string
  /** Begin of the newest candle on the server's clock, and when it was asked for. */
  time: number
  at: number
  price: number
  change: number | null
  rsi: number | null
  atr: number | null
  volume: number | null
  trend: 'bullish' | 'bearish' | 'ranging' | null
  above: boolean | null
  sweep: Signal<LevelKind> | null
  break: Signal<'bos' | 'choch'> | null
}

export interface Scan {
  id: number
  state: 'idle' | 'running' | 'waiting' | 'done' | 'stopped' | 'failed'
  timeframe: Timeframe | null
  began: number
  ended: number | null
  total: number
  done: number
  empty: number
  from: number
  findings: Finding[]
}

/** Fewer symbols tell too little about the rest. */
const enough = 10

/** Minutes that are left at the pace so far, rounded up. `null`: nobody knows yet. */
export function minutesLeft(s: Scan, now: number): number | null {
  if (s.state !== 'running' || s.done < enough || now <= s.began) return null
  return Math.ceil(((now - s.began) / s.done) * (s.total - s.done) / 60_000)
}

/** The broker's list often begins with symbols that answer quickly, so the first half promises too much. */
export const isEarly = (s: Scan) => 2 * s.done < s.total

export const scanned = ['M5', 'M15', 'M30', 'H1', 'H4', 'D1'] as const satisfies readonly Timeframe[]
export type Scanned = (typeof scanned)[number]
export const trends = ['any', 'bullish', 'bearish', 'ranging'] as const
export const averages = ['any', 'above', 'below'] as const
export const signals = ['any', 'sweep', 'sweepUp', 'sweepDown', 'choch', 'chochUp', 'chochDown', 'bos', 'bosUp', 'bosDown'] as const
export const sorts = ['symbol', 'change', 'rsi', 'volume', 'atr'] as const
export type Sort = (typeof sorts)[number]

export interface Filter {
  rsiFrom: number | null
  rsiTo: number | null
  trend: (typeof trends)[number]
  average: (typeof averages)[number]
  signal: (typeof signals)[number]
  /** Closed candles since the signal, 0 for the newest. */
  within: number
  volumeFrom: number | null
  /** Also markets that are closed. */
  quiet: boolean
}

/** Where to look. A path is the first part of the broker's own groups. */
export type Scope = 'all' | 'watchlist' | { path: string }

export interface Screen extends Filter { timeframe: Scanned; scope: Scope; sort: Sort; down: boolean }

export const noFilter: Filter = { rsiFrom: null, rsiTo: null, trend: 'any', average: 'any', signal: 'any', within: 3, volumeFrom: null, quiet: false }
export const mostWithin = 20

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const oneOf = <T extends string>(all: readonly T[], x: unknown, or: T): T => all.find((a) => a === x) ?? or
const numberIn = (x: unknown, low: number, high: number) => (typeof x === 'number' && x >= low && x <= high ? x : null)

/** Takes what it understands. */
export function readScreen(value: unknown): Screen {
  const v = isRecord(value) ? value : {}
  const path = isRecord(v.scope) && typeof v.scope.path === 'string' ? v.scope.path : ''
  return {
    timeframe: oneOf(scanned, v.timeframe, 'H1'),
    scope: path ? { path } : v.scope === 'watchlist' ? 'watchlist' : 'all',
    sort: oneOf(sorts, v.sort, 'symbol'),
    down: v.down === true,
    rsiFrom: numberIn(v.rsiFrom, 0, 100),
    rsiTo: numberIn(v.rsiTo, 0, 100),
    trend: oneOf(trends, v.trend, 'any'),
    average: oneOf(averages, v.average, 'any'),
    signal: oneOf(signals, v.signal, 'any'),
    within: Math.round(numberIn(v.within, 0, mostWithin) ?? noFilter.within),
    volumeFrom: numberIn(v.volumeFrom, 0, 1000),
    quiet: v.quiet === true,
  }
}

export const pathOf = (path: string | null | undefined) => path?.split('\\')[0] ?? ''

export function symbolsIn(scope: Scope, all: Iterable<{ name: string; path?: string | null }>, watchlist: string[]): string[] {
  if (scope === 'watchlist') return watchlist
  return [...all].filter((s) => scope === 'all' || pathOf(s.path) === scope.path).map((s) => s.name)
}

/** The signal that the filter means, without one the newest. */
export function signalOf(f: Finding, wanted: Filter['signal']): { signal: Signal<string>; sweep: boolean } | null {
  const sweep = f.sweep && { signal: f.sweep, sweep: true }
  const broke = f.break && { signal: f.break, sweep: false }
  if (wanted === 'any') return sweep && broke ? (broke.signal.ago < sweep.signal.ago ? broke : sweep) : (sweep ?? broke)
  if (wanted.startsWith('sweep')) return sweep
  return broke && wanted.startsWith(broke.signal.kind) ? broke : null
}

const minutes: Record<Scanned, number> = { M5: 5, M15: 15, M30: 30, H1: 60, H4: 240, D1: 1440 }

/**
 * Markets without new candles. The clock of the broker is not known here, but
 * the market with the least delay tells it to within one candle.
 */
export function quietOnes(findings: readonly Finding[], timeframe: Timeframe | null): Set<string> {
  const length = 60_000 * (minutes[timeframe as Scanned] ?? 60)
  const least = findings.reduce((v, f) => Math.min(v, f.at - f.time), Infinity)
  return new Set(findings.filter((f) => f.at - f.time - least > 2 * length).map((f) => f.symbol))
}

export function matches(f: Finding, w: Filter): boolean {
  if (w.rsiFrom !== null && !(f.rsi !== null && f.rsi >= w.rsiFrom)) return false
  if (w.rsiTo !== null && !(f.rsi !== null && f.rsi <= w.rsiTo)) return false
  if (w.trend !== 'any' && f.trend !== w.trend) return false
  if (w.average !== 'any' && f.above !== (w.average === 'above')) return false
  if (w.volumeFrom !== null && !(f.volume !== null && f.volume >= w.volumeFrom)) return false
  if (w.signal === 'any') return true
  const found = signalOf(f, w.signal)?.signal
  if (!found || found.ago > w.within) return false
  return w.signal.endsWith('Up') ? found.up : w.signal.endsWith('Down') ? !found.up : true
}

/** What to show, in order. Unknown values come last either way. */
export function resultsOf(scan: Scan, screen: Screen): Finding[] {
  const quiet = screen.quiet ? new Set<string>() : quietOnes(scan.findings, scan.timeframe)
  const way = screen.down ? -1 : 1
  const { sort } = screen
  return scan.findings
    .filter((f) => !quiet.has(f.symbol) && matches(f, screen))
    .sort((a, b) => {
      const names = a.symbol.localeCompare(b.symbol)
      if (sort === 'symbol') return way * names
      const [x, y] = [a[sort], b[sort]]
      return x === null || y === null ? Number(x === null) - Number(y === null) || names : way * (x - y) || names
    })
}
