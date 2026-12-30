import type { Timeframe } from '../core/feed'
import { csv, stampOf } from '../table'
import type { Note } from './types'

// What happened in a market over the last weeks, as `analysis/events` answers. Free of state.

export interface Events {
  /** Complete since then, on the server's clock. null without candles. */
  from: number | null
  /** Without it the levels of sessions are missing. */
  clock: boolean
  /** Newest first. */
  events: Note[]
}

export const longestPeriod = 30
export const eventKinds = ['swept', 'broken', 'choch', 'bos', 'setupActive', 'spreadHigh'] as const satisfies readonly Note['kind'][]

export interface Filter {
  /** Empty: all. */
  kinds: readonly Note['kind'][]
  /** null: all, also those without one. */
  timeframe: Timeframe | null
  /** Milliseconds on the server's clock. */
  since: number | null
}

export const filtered = (events: readonly Note[], { kinds, timeframe, since }: Filter): Note[] =>
  events.filter((n) => (!kinds.length || kinds.includes(n.kind)) && (timeframe === null || n.timeframe === timeframe) && (since === null || n.time >= since))

const names = ['time', 'symbol', 'kind', 'timeframe', 'level', 'side', 'direction', 'price'] as const

/** Codes instead of words, so that a file is the same in every language. */
export function exportedEvents(symbol: string, events: readonly Note[], format: 'csv' | 'json'): string {
  const rows = events.map((n) => ({
    time: stampOf(n.time), symbol, kind: n.kind, timeframe: n.timeframe, level: n.level, side: n.high === null ? null : n.high ? 'high' : 'low', direction: n.direction, price: n.price,
  }))
  return format === 'json' ? `${JSON.stringify({ symbol, clock: 'server', events: rows }, null, 2)}\n` : csv(names, rows)
}
