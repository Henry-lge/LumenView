import type { PineClient } from './client'
import { barFields, type PackedBars, type Value } from './protocol'
import { type Axis, before, combinations, Crew, failure, type Goal, mostTrials, type Run, scoreOf } from './search'

// Searches again and again: the best values of some weeks trade the weeks that
// follow, which the search does not know. Then both move on by those weeks.
// What is left of the profit there tells how much of it was chance.

export interface WalkSetup { axes: Axis[]; goal: Goal; minTrades: number; /** Weeks to search in. */ search: number; /** Weeks to trade after that. */ test: number; byAi?: boolean }
export interface Window {
  /** Where the search begins, where it ends and the test begins, and where that ends. Unix milliseconds. */
  from: number
  split: number
  to: number
  /** The best values of the search. null: not searched yet, or none made enough trades. */
  inputs: Record<string, Value> | null
  /** What the account earned, as a share of what it had when the search or the test began. */
  searched: number | null
  tested: number | null
  /** Closed in the weeks of the test. */
  trades: number
  /** The same as `tested`, after each candle of the test. */
  curve: number[]
}
export interface WalkState {
  phase: 'running' | 'done' | 'stopped'
  setup: WalkSetup
  windows: Window[]
  done: number
  total: number
  /** Why nothing worked. */
  error: string | null
}
export interface Verdict {
  /** Windows with a test. */
  count: number
  positive: number
  /** Profit of all tests, each begun with the same money. */
  together: number
  /** From the highest value on, over all tests in a row. */
  drawdown: number
  /** Profit per week of the tests to that of the searches. null: the searches earned nothing. */
  kept: number | null
}

const week = 7 * 86_400_000
/** Of a market with a long past only the newest ones. */
export const mostWindows = 24
/** Fewer say little. */
export const fewWindows = 3
/** Below this the values most likely only fit the past. */
export const enough = 0.5

const timeOf = (bars: PackedBars, i: number) => bars[i * barFields]!
/** The first candle from `time` on. */
function firstFrom(bars: PackedBars, time: number): number {
  let [low, high] = [0, bars.length / barFields]
  while (low < high) {
    const mid = (low + high) >> 1
    if (timeOf(bars, mid) < time) low = mid + 1
    else high = mid
  }
  return low
}

/** How many weeks the candles cover. */
export const weeksOf = (bars: PackedBars) => (bars.length ? (timeOf(bars, bars.length / barFields - 1) - timeOf(bars, 0)) / week : 0)

/** Where the windows are. Only whole ones, the first begins with the first candle. */
export function windowsOf(bars: PackedBars, { search, test }: Pick<WalkSetup, 'search' | 'test'>): Pick<Window, 'from' | 'split' | 'to'>[] {
  if (!(search > 0) || !(test > 0)) return []
  const count = Math.floor((weeksOf(bars) - search) / test + 1e-9)
  // At a candle: one that began before a border is not over yet there.
  const at = (weeks: number) => timeOf(bars, firstFrom(bars, timeOf(bars, 0) + weeks * week))
  return Array.from({ length: Math.max(0, count) }, (_, i) => ({ from: at(i * test), split: at(i * test + search), to: at((i + 1) * test + search) })).slice(-mostWindows)
}

export function verdict(windows: Window[], { search, test }: Pick<WalkSetup, 'search' | 'test'>): Verdict {
  const own = windows.filter((w) => w.tested !== null && w.searched !== null)
  const sum = (of: (w: Window) => number) => own.reduce((n, w) => n + of(w), 0)
  const [searched, together] = [sum((w) => w.searched!), sum((w) => w.tested!)]
  let [base, high, drawdown] = [1, 1, 0]
  for (const w of own) {
    for (const x of w.curve) {
      high = Math.max(high, base + x)
      drawdown = Math.max(drawdown, (high - base - x) / high)
    }
    base += w.tested!
  }
  return {
    count: own.length, positive: own.filter((w) => w.tested! > 0).length, together, drawdown,
    kept: searched > 0 ? together / test / (searched / search) : null,
  }
}

export class Walk {
  state: WalkState
  private listeners = new Set<() => void>()
  private crew: Crew
  readonly market: Run['market']
  /** The test counts the spread. */
  readonly spread: boolean
  /** The weeks there are candles of. */
  readonly weeks: number

  constructor(private run: Run, setup: WalkSetup, clients: PineClient[]) {
    this.crew = new Crew(clients)
    this.market = run.market
    this.spread = Number(run.properties.spread) > 0
    this.weeks = weeksOf(run.bars)
    const windows = windowsOf(run.bars, setup).map((w): Window => ({ ...w, inputs: null, searched: null, tested: null, trades: 0, curve: [] }))
    this.state = { phase: 'running', setup, windows, done: 0, total: 0, error: null }
  }

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  private put(part: Partial<WalkState>) {
    this.state = { ...this.state, ...part }
    this.listeners.forEach((f) => f())
  }
  busy = () => this.state.phase === 'running'

  stop() {
    this.crew.end()
    if (this.busy()) this.put({ phase: 'stopped' })
  }

  async start(): Promise<void> {
    const { setup, windows } = this.state
    const tries = combinations(setup.axes, Math.min(mostTrials, 500))
    this.put({ total: windows.length * tries.length })
    let [error, worked, told]: [string | null, boolean, number] = [null, false, 0]
    for (const [nth, window] of windows.entries()) {
      if (this.crew.ended) return
      const whole = this.between(window.from, window.to)
      const early: Run = { ...before(whole, window.split), brief: true }
      let best: { inputs: Record<string, Value>; score: number; nth: number } | null = null
      await this.crew.share(tries, async (client, own, i) => {
        const inputs = { ...this.run.inputs, ...own }
        const outcome = await this.crew.ask(client, early, inputs)
        if (this.crew.ended) return
        if (outcome.kind === 'scored') {
          worked = true
          const score = scoreOf(outcome.summary, setup.goal, setup.minTrades)
          // Of equal ones the first, whichever worker is faster.
          if (score !== null && (!best || score > best.score || (score === best.score && i < best.nth))) best = { inputs, score, nth: i }
        } else error ??= failure(outcome)
        const done = this.state.done + 1
        if (performance.now() - told > 200) {
          told = performance.now()
          this.put({ done })
        } else this.state = { ...this.state, done }
      })
      if (this.crew.ended) return
      const found = best as { inputs: Record<string, Value> } | null
      if (!found) continue
      await this.crew.share([found.inputs], async (client, inputs) => {
        const outcome = await this.crew.ask(client, { ...whole, brief: false }, inputs)
        if (this.crew.ended) return
        if (outcome.kind !== 'result' || !outcome.result.tested) return void (error ??= failure(outcome))
        const { equity, trades, summary } = outcome.result.tested
        const cut = firstFrom(whole.bars, window.split)
        const middle = equity[cut - 1] ?? summary.initialCapital
        // Nothing left to trade with.
        const curve = middle > 0 ? Array.from(equity.slice(cut), (x) => x / middle - 1) : [0]
        const next: Window = {
          ...window, inputs, curve, searched: middle / summary.initialCapital - 1, tested: curve.at(-1) ?? 0,
          trades: trades.filter((x) => x.exit && x.exit.time >= window.split).length,
        }
        this.put({ windows: this.state.windows.map((w, i) => (i === nth ? next : w)) })
      })
    }
    if (this.crew.ended) return
    this.put({ phase: 'done', done: this.state.total, error: worked ? null : error })
    this.crew.end()
  }

  /** The candles of a window, as if the chart had ended there. The other series keep their past. */
  private between(from: number, to: number): Run {
    const run = before(this.run, to)
    return { ...run, bars: run.bars.slice(firstFrom(run.bars, from) * barFields) }
  }
}
