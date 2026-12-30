import type { PineClient } from './client'
import { barFields, type Job, type Outcome, type PackedBars, type Summary, type Value } from './protocol'

// Tries a strategy with many settings. The best one of many always looks good,
// so the search only sees the first part of the candles and the rest shows
// what became of it afterwards.

export interface Axis { key: string; from: number; to: number; step: number }
export const goals = ['netProfit', 'profitFactor', 'calm', 'sharpe'] as const
export type Goal = (typeof goals)[number]
export interface Setup { axes: Axis[]; goal: Goal; minTrades: number; byAi?: boolean }
export interface Trial {
  inputs: Record<string, Value>
  /** null: it failed. */
  summary: Summary | null
  /** Higher is better. null: failed or too few trades. */
  score: number | null
  /** What it earned in the rest of the candles. Only the best ones are tried there. */
  later: { profit: number; trades: number } | null
}
export interface SearchState {
  phase: 'running' | 'checking' | 'done' | 'stopped'
  setup: Setup
  done: number
  total: number
  /** How many there would be if all were tried. */
  all: number
  /** Best first. */
  trials: Trial[]
  /** The values that are set now, tried the same way. */
  current: Trial | null
  /** Where the search ends and the rest begins, in Unix milliseconds. */
  split: number
  /** Why nothing worked. */
  error: string | null
}

/** A run of the strategy as the chart did it last. */
export type Run = Extract<Job, { kind: 'run' }>

export const mostTrials = 1000
const mostValues = 10_000
/** Of the candles, for the search. */
const part = 0.7
const checked = 20

/** Every value of an axis, without the noise of adding fractions. */
export function valuesOf({ from, to, step }: Axis): number[] {
  if (![from, to, step].every(Number.isFinite) || step <= 0 || to < from) return []
  const count = Math.floor((to - from) / step + 1e-9) + 1
  return count > mostValues ? [] : Array.from({ length: count }, (_, i) => Number((from + i * step).toPrecision(12)))
}
export const countOf = (axes: Axis[]) => (axes.length ? axes.reduce((n, a) => n * valuesOf(a).length, 1) : 0)

/** All combinations, or as many different ones by chance as may be tried. The same ones each time. */
export function combinations(axes: Axis[], most = mostTrials): Record<string, number>[] {
  const values = axes.map(valuesOf)
  const all = countOf(axes)
  const at = (n: number) => Object.fromEntries(axes.map((a, i) => {
    const own = values[i]!
    const x = own[n % own.length]!
    n = Math.floor(n / own.length)
    return [a.key, x]
  }))
  if (all <= most) return Array.from({ length: all }, (_, n) => at(n))
  let seed = 1
  const random = () => (seed = (seed * 48271) % 2147483647) / 2147483647
  const chosen = new Set<string>()
  const out: Record<string, number>[] = []
  while (out.length < most) {
    // Each axis by itself: together there can be more than a number counts exactly.
    const next = Object.fromEntries(axes.map((a, i) => [a.key, values[i]![Math.floor(random() * values[i]!.length)]!]))
    const key = Object.values(next).join()
    if (chosen.has(key)) continue
    chosen.add(key)
    out.push(next)
  }
  return out
}

export function scoreOf(s: Summary, goal: Goal, minTrades: number): number | null {
  if (s.trades < Math.max(1, minTrades)) return null
  if (goal === 'netProfit') return s.netProfit
  if (goal === 'sharpe') return s.sharpe
  // Without any loss there is nothing to divide by, and nothing better.
  if (goal === 'profitFactor') return s.profitFactor ?? (s.netProfit > 0 ? Number.MAX_VALUE : null)
  return s.maxDrawdown > 0 ? s.netProfit / s.maxDrawdown : s.netProfit > 0 ? Number.MAX_VALUE : null
}

const better = (a: Trial, b: Trial) => (b.score ?? -Infinity) - (a.score ?? -Infinity) || 0
export const until = (bars: PackedBars, end: number): PackedBars => {
  let n = bars.length / barFields
  while (n > 0 && bars[(n - 1) * barFields]! >= end) n--
  return bars.slice(0, n * barFields)
}
/** Also without the candle that was still open then: its close is from later. */
export const finished = (bars: PackedBars, end: number): PackedBars => {
  const some = until(bars, end)
  return some.length === bars.length || bars[some.length] === end ? some : some.slice(0, -barFields)
}

/** Workers of their own, so that the charts go on meanwhile. */
export class Crew {
  ended = false
  constructor(private clients: PineClient[]) {}

  end() {
    this.ended = true
    this.clients.forEach((c) => c.close())
  }

  /** One after another on each worker. */
  async share<T>(items: T[], work: (client: PineClient, item: T, nth: number) => Promise<void>) {
    let next = 0
    await Promise.all(this.clients.map(async (client) => {
      while (next < items.length && !this.ended) {
        const nth = next++
        await work(client, items[nth]!, nth)
      }
    }))
  }

  ask(client: PineClient, run: Run, inputs: Record<string, Value>): Promise<Outcome> {
    // The worker takes the numbers it gets.
    const own: Run = { ...run, inputs, bars: run.bars.slice(), series: run.series.map((s) => ({ ...s, bars: s.bars.slice() })) }
    return client.request(own).catch((err: unknown) => ({ kind: 'crashed' as const, why: err instanceof Error ? err.message || err.constructor.name : String(err) }))
  }
}
/** Why there is no result. */
export const failure = (outcome: Outcome) => (outcome.kind === 'fault' ? outcome.fault.message : outcome.kind === 'crashed' ? outcome.why : outcome.kind)

/** Nothing of what came later, also not in the other series. */
export const before = (run: Run, split: number): Run => ({
  ...run, now: split, bars: until(run.bars, split), series: run.series.map((s) => ({ ...s, bars: finished(s.bars, split) })),
})

export class Search {
  state: SearchState
  private listeners = new Set<() => void>()
  private crew: Crew
  readonly market: Run['market']

  constructor(private run: Run, setup: Setup, clients: PineClient[]) {
    this.crew = new Crew(clients)
    this.market = run.market
    const count = run.bars.length / barFields
    this.state = {
      phase: 'running', setup, done: 0, total: 0, all: countOf(setup.axes), trials: [], current: null, error: null,
      split: run.bars[Math.floor(count * part) * barFields] ?? 0,
    }
  }

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  private put(part: Partial<SearchState>) {
    this.state = { ...this.state, ...part }
    this.listeners.forEach((f) => f())
  }
  busy = () => this.state.phase === 'running' || this.state.phase === 'checking'

  stop() {
    this.crew.end()
    if (this.busy()) this.put({ phase: 'stopped' })
  }

  async start(): Promise<void> {
    const { setup, split } = this.state
    const { goal, minTrades } = setup
    const early: Run = { ...before(this.run, split), brief: true }
    const jobs = [{}, ...combinations(setup.axes)]
    this.put({ total: jobs.length })
    let error: string | null = null
    let trials: Trial[] = []
    let told = 0
    await this.crew.share(jobs, async (client, own, nth) => {
      const inputs = { ...this.run.inputs, ...own }
      const outcome = await this.crew.ask(client, early, inputs)
      if (this.crew.ended) return
      const summary = outcome.kind === 'scored' ? outcome.summary : null
      if (outcome.kind !== 'scored') error ??= failure(outcome)
      const trial: Trial = { inputs, summary, score: summary && scoreOf(summary, goal, minTrades), later: null }
      if (nth === 0) this.put({ current: trial })
      else trials.push(trial)
      const done = this.state.done + 1
      // Drawing the table for each one would take longer than computing it.
      if (performance.now() - told > 200) {
        told = performance.now()
        this.put({ done, trials: trials.toSorted(better).slice(0, checked) })
      } else this.state = { ...this.state, done }
    })
    if (this.crew.ended) return
    trials = trials.toSorted(better)
    const worked = trials.some((x) => x.summary)
    this.put({ phase: 'checking', trials, error: worked ? null : error })
    const later = new Map<Trial, Trial>()
    const best = [this.state.current, ...trials.slice(0, checked)].filter((x): x is Trial => x !== null && x.score !== null)
    await this.crew.share(best, async (client, trial) => {
      const outcome = await this.crew.ask(client, { ...this.run, brief: false }, trial.inputs)
      if (outcome.kind !== 'result' || !outcome.result.tested) return
      const { equity, trades } = outcome.result.tested
      const from = this.state.split
      const cut = Math.floor((this.run.bars.length / barFields) * part)
      const profit = (equity.at(-1) ?? 0) - (equity[cut - 1] ?? 0)
      later.set(trial, { ...trial, later: { profit, trades: trades.filter((x) => x.exit && x.exit.time >= from).length } })
    })
    if (this.crew.ended) return
    const { current } = this.state
    this.put({ phase: 'done', trials: trials.map((x) => later.get(x) ?? x), current: current && (later.get(current) ?? current) })
    this.crew.end()
  }
}
