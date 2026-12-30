import type { Dataset, Goal, Row, SetupTrade } from '../analysis/studies'
import type { RecordedTick, Recording } from '../api'
import type { Candle } from '../core/feed'
import { csv, stampOf, type Value } from '../table'

// Tables as files. Names and numbers are for programs, so they are the same in every language.

export type Format = 'csv' | 'json'
export interface Table { names: string[]; rows: Value[][] }
/** What a file tells about itself, only in JSON. */
type About = Record<string, unknown>

export function fileOf({ names, rows }: Table, format: Format, about: About): string {
  if (format === 'csv') return csv(names, rows.map((r) => Object.fromEntries(names.map((n, i) => [n, r[i]!]))))
  return `${JSON.stringify({ ...about, columns: names, rows })}\n`
}

const utcOf = (time: number) => `${stampOf(time)}Z`

/** The time with its zone, or on the clock of the server while its zone is unknown. The name of the column tells which. */
const timeName = (known: boolean) => (known ? 'time_utc' : 'time_server')

export function datasetTable(columns: string[], rows: readonly Row[]): Table {
  const known = rows.length > 0 && rows.every((r) => r.utc !== null)
  return {
    names: [timeName(known), ...columns, 'label', known ? 'label_known_utc' : 'label_known_server', 'label_weight', 'part'],
    rows: rows.map((r) => {
      const at = (time: number) => (known ? utcOf(time - r.time + r.utc!) : stampOf(time))
      return [at(r.time), ...r.values, r.label, r.known === null ? null : at(r.known), r.weight, r.part]
    }),
  }
}

export const datasetAbout = (symbol: string, timeframe: string, { goal, gap }: Pick<Dataset, 'goal' | 'gap'>): About => ({ symbol, timeframe, goal, gap })

/** `utc` tells the UTC time of a time on the server's clock, null if nobody knows. */
export function candleTable(candles: readonly Candle[], utc: ((time: number) => number) | null): Table {
  return {
    names: [timeName(utc !== null), 'open', 'high', 'low', 'close', 'tick_volume'],
    rows: candles.map((k) => [utc ? utcOf(utc(k.time)) : stampOf(k.time), k.open, k.high, k.low, k.close, k.tickVolume]),
  }
}

export const tickColumns = 7

export function tickTable(ticks: readonly RecordedTick[], utc: ((time: number) => number) | null): Table {
  return {
    // `gap` tells why ticks can be missing right before this one.
    names: [timeName(utc !== null), 'arrived_utc', 'bid', 'ask', 'last', 'volume', 'gap'],
    rows: ticks.map((t) => [utc ? utcOf(utc(t.time)) : stampOf(t.time), new Date(t.at).toISOString(), t.bid, t.ask, t.last, t.volume, t.gap]),
  }
}

/** So many ticks fit into one file. */
export const mostTicks = 500_000

/** The newest ticks of a period, oldest first. An answer only has the newest ones, so it goes back in time. null: not wanted any more. */
export async function readTicks(read: (from: number, to: number) => Promise<Recording>, { from, to }: Period, most: number, on: (part: number) => boolean): Promise<RecordedTick[] | null> {
  const parts: RecordedTick[][] = []
  let count = 0
  let end = to + 1
  while (count < most) {
    const { ticks, more } = await read(from, end)
    const first = ticks[0]?.time
    // The answer may begin in the middle of a second. The next one has it whole.
    const whole = more ? ticks.filter((t) => t.time > first!) : ticks
    parts.unshift(whole)
    count += whole.length
    if (!on(Math.min(1, count / most))) return null
    if (!more || whole.length === 0) break
    end = first! + 1
  }
  return parts.flat().slice(-most)
}

/** What became of the setups in the chart, the oldest first. */
export function setupTable(trades: readonly SetupTrade[], utc: ((time: number) => number) | null): Table {
  const at = (time: number) => (utc ? utcOf(utc(time)) : stampOf(time))
  return {
    names: [timeName(utc !== null), 'triggers', 'side', 'entry', 'stop', 'target', 'ended_by', utc ? 'ended_utc' : 'ended_server', 'result_r'],
    rows: [...trades].reverse().map((x) => [at(x.time), x.triggers.join(' '), x.side, x.entry, x.stop, x.target, x.barrier, x.decided === null ? null : at(x.decided), x.result]),
  }
}

/** Reads page by page, so that no answer is too large. Stops with null if it is not wanted any more. */
export async function pages(read: (start: number) => Promise<Dataset | null>, on: (part: number) => boolean): Promise<Dataset | null> {
  let all = await read(0)
  while (all) {
    if (!on(all.rows.length / Math.max(1, all.total))) return null
    if (all.rows.length >= all.total) break
    const page = await read(all.rows.length)
    if (!page?.rows.length) break
    // Between two pages a new candle can change how the rows are split.
    if (page.total !== all.total) throw new Error('the table changed')
    all = { ...all, rows: [...all.rows, ...page.rows] }
  }
  return all
}

export interface Period { from: number; to: number }

/** Whole days on the clock of the server, the newest first. */
export function periods(now: number): Period[] {
  const day = 86_400_000
  const today = Math.floor(now / day) * day
  const year = Date.UTC(new Date(now).getUTCFullYear(), 0, 1)
  return [...new Set([year, today - 364 * day, today - 89 * day, today - 29 * day])].map((from) => ({ from, to: today + day - 1 }))
}

/** What the preview shows of so many columns. */
export function shownColumns(columns: readonly string[], most = 4): string[] {
  const best = ['atr', 'sweep', 'bias', 'vol_rel'].filter((n) => columns.includes(n))
  return [...best, ...columns.filter((n) => !best.includes(n))].slice(0, most)
}

/** Three rows with a result and the newest one, which has none yet. */
export function shownRows<T extends { label: number | null }>(rows: readonly T[]): T[] {
  const last = rows.at(-1)
  if (!last) return []
  const done = rows.filter((r) => r.label !== null)
  const step = Math.max(1, Math.floor(done.length / 3))
  return [...[2, 1, 0].flatMap((k) => done[done.length - 1 - k * step] ?? []).filter((r) => r !== last), last]
}

export const goalOf = (kind: 'tripleBarrier' | 'return', rule: { profit: number; stop: number; candles: number }): Goal =>
  kind === 'return' ? { by: 'return', candles: rule.candles } : { by: 'tripleBarrier', profit: rule.profit, stop: rule.stop, candles: rule.candles }
