import { pick } from '../lang'
import type { Timeframe } from '../core/feed'
import { csv, stampOf } from '../table'
import type { Direction, LevelKind } from './types'
import { levelName, ownWords, w } from './words'

// The events of one or more symbols in full, as `analysis/eventLog` answers. Free of state.

export type HappenedKind = 'swept' | 'broken' | 'bos' | 'choch' | 'spreadHigh' | 'setupActive' | 'divergence' | 'orderBlock' | 'fairValueGap' | 'absorption'

export interface Happened {
  /** Begin of the candle, or the moment, on the server's clock. */
  time: number
  /** When it was certain. */
  known: number
  kind: HappenedKind
  timeframe: Timeframe | null
  level: LevelKind | null
  high: boolean | null
  /** What did not follow the price. */
  of: 'delta' | 'volume' | 'rsi' | null
  /** Where the price is expected to go. */
  direction: Direction | null
  price: number | null
  /** 1 to `scale`, null if not known. */
  strength: number | null
  scale: number
  /** How far the price went within the hour after `known`, null until it is over. */
  later: number | null
  outcome: 'running' | 'target' | 'stop' | null
}

export interface EventLog { symbol: string; digits: number; unit: 'pips' | 'points'; from: number | null; clock: boolean; events: Happened[] }

/** The groups of the window. */
export const groups = ['setup', 'bos', 'choch', 'sweep', 'divergence', 'orderBlock', 'fairValueGap', 'absorption', 'alarm'] as const
export type Group = (typeof groups)[number]
export const usualGroups: readonly Group[] = ['setup', 'bos', 'choch', 'sweep', 'divergence']
/** The others are in the short list on the page. */
const groupOf: Partial<Record<HappenedKind, Group>> = {
  setupActive: 'setup', bos: 'bos', choch: 'choch', swept: 'sweep', divergence: 'divergence', orderBlock: 'orderBlock', fairValueGap: 'fairValueGap', absorption: 'absorption',
}

/** A line of the table. `is` is null for an alarm, which has a text of its own. */
export interface Line { time: number; symbol: string; timeframe: string | null; group: Group; text: string; digits: number; unit: EventLog['unit']; is: Happened | null }

export function textOf(h: Happened): string {
  const way = h.direction === 'up' ? pick(' nach oben', ' up') : h.direction === 'down' ? pick(' nach unten', ' down') : ''
  const side = h.direction === null ? '' : h.direction === 'up' ? ', bullish' : ', bearish'
  switch (h.kind) {
    case 'swept': return `${levelName(h.level!, h.high === true)} ${w.swept}`
    case 'broken': return `${levelName(h.level!, h.high === true)} ${pick('gebrochen', 'broken')}`
    case 'bos': return `BOS${way}`
    case 'choch': return `CHoCH${way}`
    case 'spreadHigh': return w.spreadNote
    case 'setupActive': return `${pick('Setup aktiv', 'Setup active')}, ${h.direction === 'up' ? 'long' : 'short'}`
    case 'divergence': return `${ownWords.kinds[h.of!]}${pick('-Divergenz', ' divergence')}${side}`
    case 'orderBlock': return `Order Block${side}`
    case 'fairValueGap': return `FVG${side}`
    case 'absorption': return `Absorption${side}`
  }
}

export const linesOf = (log: EventLog): Line[] => log.events.flatMap((h) => {
  const group = groupOf[h.kind]
  return group ? [{ time: h.time, symbol: log.symbol, timeframe: h.timeframe, group, text: textOf(h), digits: log.digits, unit: log.unit, is: h }] : []
})

export interface Wanted { groups: readonly Group[]; timeframe: string | null; from: number; to: number; strength: number }

/** Newest first. What has no strength is not held back by one, and of 10 half as much counts. */
export const chosen = (lines: readonly Line[], x: Wanted): Line[] =>
  lines.filter(({ time, group, timeframe, is }) => time >= x.from && time <= x.to && x.groups.includes(group) && (x.timeframe === null || timeframe === x.timeframe)
    && (is?.strength == null || (is.strength * 5) / is.scale >= x.strength)).sort((a, b) => b.time - a.time)

/** Whether the price went the expected way. null if nothing was expected, or it is not known yet. */
export const asExpected = (h: Happened): boolean | null =>
  h.outcome ? h.outcome !== 'stop' : !h.later || !h.direction ? null : h.later > 0 === (h.direction === 'up')

const names = ['time', 'known', 'symbol', 'timeframe', 'kind', 'level', 'side', 'of', 'direction', 'price', 'strength', 'scale', 'after_1h', 'unit', 'outcome', 'text'] as const

/** Codes instead of words. Only an alarm has a text, as it is the user's own. */
export function fileOfLines(lines: readonly Line[], format: 'csv' | 'json'): string {
  const rows = lines.map(({ time, symbol, timeframe, group, unit, text, is: h }) => ({
    time: stampOf(time), known: h && stampOf(h.known), symbol, timeframe, kind: h?.kind ?? group, level: h?.level ?? null, side: h?.high == null ? null : h.high ? 'high' : 'low',
    of: h?.of ?? null, direction: h?.direction ?? null, price: h?.price ?? null, strength: h?.strength ?? null, scale: h?.strength == null ? null : h.scale,
    after_1h: h?.later ?? null, unit: h?.later == null ? null : unit, outcome: h?.outcome ?? null, text: h ? null : text,
  }))
  return format === 'json' ? `${JSON.stringify({ clock: 'server', events: rows }, null, 2)}\n` : csv(names, rows)
}

/** Asks for all, a few at a time. One that fails does not stop the others. */
export async function askAll<T>(keys: readonly string[], ask: (key: string) => Promise<T>, got: (key: string, answer: T | null) => void, wanted: () => boolean, most = 3): Promise<void> {
  const left = [...keys]
  const work = async () => {
    for (let key = left.shift(); key !== undefined && wanted(); key = left.shift()) {
      const answer = await ask(key).catch(() => null)
      if (wanted()) got(key, answer)
    }
  }
  await Promise.all(Array.from({ length: most }, work))
}
