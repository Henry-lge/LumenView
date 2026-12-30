import { linesOf } from '../alarms/script'
import type { Dataset, Row } from '../analysis/studies'
import { api, type Bar } from '../api'
import type { Timeframe } from '../core/feed'
import { endOf, type Frame, pineFrame, withOwnFrames } from '../core/frames'
import type { PineClient } from '../pine/client'
import { inEnglish } from '../pine/library'
import { barFields, type Job, type PackedBars, type SeriesKey, type Value } from '../pine/protocol'
import { ownTimeframe, stepOf } from '../pine/timeframes'
import type { Outcome as Answer, Work } from '../plugins/types'

// The lines of the user's own indicators for the table to train models with.
// A script or plugin can use candles that came later. So each one also runs
// on histories that end earlier, and if a value is another one there, it
// stays out. That is a sample: what looks ahead very rarely can slip through.

export interface Line { title: string; values: ArrayLike<number | null> }
export interface Indicator {
  /** As the user knows it. */
  name: string
  /** What its columns begin with. */
  column: string
  inputs: Record<string, Value>
  /** It takes no more candles than that. */
  most: number
  /** On how many shorter histories it is tried. */
  tries: number
  /** When it learned more than candles, for example the end of a trade, in milliseconds. */
  learned?: () => number[]
  compute: (bars: readonly Bar[], signal: AbortSignal) => Promise<Line[]>
}
export interface Left { name: string; why: 'ahead' | 'failed' }
export interface Added { data: Dataset; left: Left[]; used: { name: string; inputs: Record<string, Value>; columns: string[] }[] }

/** Candles before the first row, for averages. */
export const warmUp = 500
/** Newest candles for the many tries. */
export const tested = 1500
const wholeTries = [0.36, 0.63, 0.88]
/** Of each line, so many of its changes are looked at from right after them. */
const changesTried = 3
const learnedTried = 4

/** For the name of a column: the same in every language and program. */
export const slug = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_|_$/g, '')

const same = (a: number | null | undefined, b: number | null | undefined) => (a == null || b == null || a === b ? a == b : Math.abs(a - b) <= 1e-9 * Math.max(Math.abs(a), Math.abs(b)))
const agrees = (short: Line[], long: Line[], count: number) =>
  short.length === long.length && short.every((l, k) => {
    for (let i = 0; i < count; i++) if (!same(l.values[i], long[k]!.values[i])) return false
    return true
  })

/** `count` of them, from the first to the last. */
const spread = <T>(all: readonly T[], count: number) => (all.length <= count ? [...all] : Array.from({ length: count }, (_, k) => all[Math.round((k * (all.length - 1)) / (count - 1))]!))

/** Histories that end right after a line got a new value. A mark set only later at its candle is missing there. */
function afterChanges(lines: readonly Line[], length: number, cuts: Set<number>) {
  for (const { values } of lines) {
    const after: number[] = []
    for (let i = 1; i < length - 1; i++) if (values[i] != null && !same(values[i], values[i - 1])) after.push(i + 1)
    // Lines that change with every candle share theirs.
    const missing = changesTried - after.filter((n) => cuts.has(n)).length
    // Not the first and the last ones, there a line often only begins.
    if (missing > 0) for (const n of spread(after, missing + 2).slice(after.length > missing + 1 ? 1 : 0).slice(0, missing)) cuts.add(n)
  }
}

/** Whether a value changes once later candles are there. `lines`: what it gave for all of them. */
async function looksAhead(x: Indicator, bars: readonly Bar[], lines: Line[], signal: AbortSignal): Promise<boolean> {
  const differs = async (all: readonly Bar[], long: Line[], count: number) => {
    signal.throwIfAborted()
    return !agrees(await x.compute(all.slice(0, count), signal), long, count)
  }
  const recent = bars.length > tested ? bars.slice(-tested) : bars
  const long = recent.length === bars.length ? lines : await x.compute(recent, signal)
  const ends = new Set(Array.from({ length: x.tries }, (_, k) => Math.floor(recent.length * (1 - (0.7 * k) / x.tries)) - 1 - ((k * 7) % 5)))
  for (const n of ends) if (n > 0 && await differs(recent, long, n)) return true
  // Some need more candles than that before they tell anything, or tell it rarely.
  const cuts = new Set(recent.length < bars.length ? wholeTries.map((part) => Math.floor(bars.length * part)) : ends)
  afterChanges(lines, bars.length, cuts)
  // Up to the candle before the one in which it learned something.
  const learned = (x.learned?.() ?? []).map((at) => bars.findLastIndex((b) => b.time * 1000 < at)).filter((n) => n > 0 && n < bars.length)
  for (const n of spread([...new Set(learned)].sort((a, b) => a - b), learnedTried)) cuts.add(n)
  for (const n of cuts) if (n > 0 && !(bars === recent && ends.has(n)) && await differs(bars, lines, n)) return true
  return false
}

/** `bars`: up to the last row, with some from before the first one. */
export async function withOwn(data: Dataset, indicators: readonly Indicator[], bars: readonly Bar[], signal: AbortSignal): Promise<Added> {
  const names = new Set(data.columns)
  const columns: string[] = []
  const found: Map<number, number | null>[] = []
  const left: Left[] = []
  const used: Added['used'] = []
  for (const x of indicators) {
    try {
      signal.throwIfAborted()
      const own = bars.slice(-x.most)
      const lines = await x.compute(own, signal)
      if (await looksAhead(x, own, lines, signal)) {
        left.push({ name: x.name, why: 'ahead' })
        continue
      }
      const added = lines.map((l) => {
        const base = [x.column, slug(inEnglish(l.title))].filter(Boolean).join('_')
        let name = base
        for (let n = 2; names.has(name); n++) name = `${base}_${n}`
        names.add(name)
        found.push(new Map(own.map((b, i) => [b.time * 1000, l.values[i] ?? null])))
        return name
      })
      columns.push(...added)
      used.push({ name: x.name, inputs: x.inputs, columns: added })
    } catch {
      signal.throwIfAborted()
      left.push({ name: x.name, why: 'failed' })
    }
  }
  const rows = data.rows.map((r): Row => ({ ...r, values: [...r.values, ...found.map((f) => f.get(r.time) ?? null)] }))
  return { data: { ...data, columns: [...data.columns, ...columns], rows }, left, used }
}

const candles = withOwnFrames({ history: async (symbol, frame, before, count) => (await api.history(symbol, frame, before, count)) ?? [], follow: () => () => {} })
const page = 5000

export type Load = (symbol: string, frame: Frame, last: number, enough: (bars: readonly Bar[]) => boolean) => Promise<Bar[]>
/** Candles that begin at `last` (in seconds) or before, back until there are enough. */
export const loadBars: Load = async (symbol, frame, last, enough) => {
  let out: Bar[] = []
  for (;;) {
    const got = (await candles.history(symbol, frame, out[0]?.time ?? last + 1, page)).filter((b) => b.time < (out[0]?.time ?? last + 1))
    out = [...got, ...out]
    if (got.length === 0 || enough(out)) return out
  }
}

const packed = (bars: readonly Bar[]): PackedBars => {
  const out: PackedBars = new Float64Array(bars.length * barFields)
  bars.forEach((b, i) => out.set([b.time * 1000, b.open, b.high, b.low, b.close, b.volume], i * barFields))
  return out
}
const flat = (time: number, at: number): Bar => ({ time, open: at, high: at, low: at, close: at, volume: 0 })

/** A series as it was at `end`: of a candle that still ran only its open was certain. */
export function knownBy(bars: readonly Bar[], frame: Frame, end: number): Bar[] {
  return bars.filter((b) => b.time * 1000 < end).map((b) => (endOf(frame, b.time * 1000) <= end ? b : flat(b.time, b.open)))
}

/** Candles of another symbol or timeframe, at most. */
const mostOfSeries = 40_000

/** Runs a script without a chart. */
export function pineIndicator(
  client: Pick<PineClient, 'request'>, load: Load, market: { symbol: string; timeframe: Timeframe; digits: number },
  script: { name: string; column: string; source: string; inputs: Record<string, Value> },
): Indicator {
  const { symbol, timeframe, digits } = market
  const series = new Map<string, Promise<{ key: SeriesKey; frame: Frame; bars: Bar[] }>>()
  // For all runs, also when only a shorter one asks for a series.
  let [first, last] = [Infinity, 0]
  const read = async (key: SeriesKey) => {
    const frame = ownTimeframe(key.timeframe)
    if (!frame) throw new Error('unknown timeframe')
    const reach = first - (warmUp * stepOf(frame)) / 1000
    return { key, frame, bars: await load(key.symbol.slice(key.symbol.lastIndexOf(':') + 1), frame, last, (b) => b[0]!.time <= reach || b.length >= mostOfSeries) }
  }
  return {
    ...script, most: 100_000, tries: 24,
    async compute(bars, signal) {
      if (bars.length === 0) return []
      const newest = bars.at(-1)!
      const end = endOf(timeframe, newest.time * 1000)
      first = Math.min(first, bars[0]!.time)
      last = Math.max(last, end / 1000 - 1)
      // The engine takes the last candle for one that still runs, and here all are over.
      const all = [...bars, flat(end / 1000, newest.close)]
      for (let round = 0; round < 8; round++) {
        const known = await Promise.all(series.values())
        const job: Job = {
          kind: 'run', source: script.source, inputs: script.inputs, properties: {}, now: end, bars: packed(all),
          market: { symbol, description: '', mintick: Number((10 ** -digits).toFixed(digits)), timeframe: pineFrame(timeframe) },
          series: known.map((s) => ({ key: s.key, bars: packed(knownBy(s.bars, s.frame, end)) })),
        }
        const outcome = await client.request(job, signal)
        if (outcome.kind === 'result') return linesOf(outcome.result)
        if (outcome.kind !== 'needs') throw new Error(outcome.kind === 'fault' ? outcome.fault.message : outcome.kind)
        for (const key of outcome.series) series.set(`${key.symbol}|${key.timeframe}`, read(key))
      }
      throw new Error('too many series')
    },
  }
}

/** The program takes no more for a plugin. */
export const mostForPlugins = 20_000

export interface PluginToRun { title: string; id: string; inputs: Work['inputs']; trades: ((symbol: string) => object[]) | null; run: (work: Work) => Promise<Answer> }

export function pluginIndicator({ title, id, inputs, trades, run }: PluginToRun, { symbol, timeframe, digits }: { symbol: string; timeframe: Timeframe; digits: number }): Indicator {
  return {
    name: title, column: `plugin_${slug(id)}`, inputs, most: mostForPlugins, tries: 10,
    learned: () => (trades?.(symbol) ?? []).map((x) => (x as { closeTime: number }).closeTime),
    async compute(bars) {
      if (bars.length === 0) return []
      const end = endOf(timeframe, bars.at(-1)!.time * 1000)
      const list = (of: keyof Bar) => bars.map((b) => b[of])
      const answer = await run({
        symbol, timeframe, digits, inputs,
        bars: { time: bars.map((b) => b.time * 1000), open: list('open'), high: list('high'), low: list('low'), close: list('close'), volume: list('volume') },
        // A trade counts once it is over.
        trades: (trades?.(symbol) ?? []).filter((x) => (x as { closeTime: number }).closeTime <= end),
      })
      if (answer.kind === 'failed') throw new Error(answer.message)
      return answer.drawn.plots
    },
  }
}
