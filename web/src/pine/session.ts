import { theme, themed } from '../chart/view'
import type { Chart, Study } from '../chart/api'
import { t } from '../strings'
import { AlertWatch, type Fired } from './alerts'
import { ScriptTimeout, WorkerCrash, type PineClient } from './client'
import { toContent } from './content'
import { forEngine, needsTerms, type Terms } from './properties'
import type { Run } from './search'
import { barFields, type Inspected, type Outcome, type PackedBars, type Prepared, type Result, type SeriesKey, type Value } from './protocol'
import { ownTimeframe, pineTimeframe, stepOf } from './timeframes'

/** A mistake in the script, with its line (0: unknown). */
export class PineError extends Error {
  constructor(readonly line: number, readonly detail: string) {
    super(line > 0 ? t.pine.atLine(line, detail) : detail)
  }
}

export interface Settings {
  source: string
  inputs: Record<string, Value>
  properties: Record<string, Value>
  hidden: boolean
}

/** How long to wait for the broker's terms. */
const termsMs = 8000

export interface Handlers {
  prepared(script: Prepared): void
  result(result: Result, times: Float64Array): void
  /** `line` is 0 if it is unknown. */
  error(message: string, line: number): void
  alerts(fired: Fired[]): void
  settings(): void
  visible(visible: boolean): void
  removed(): void
}

/** How many candles a strategy is tested on at least, if the broker has them. */
export const testedBars = 5000
const olderBars = 500

const nothing: PackedBars = new Float64Array()
const timeOf = (bars: PackedBars, i: number) => bars[i * barFields]!
const countOf = (bars: PackedBars) => bars.length / barFields

function explain(err: unknown): string {
  if (err instanceof ScriptTimeout) return t.pine.tooSlow
  if (err instanceof WorkerCrash) return t.pine.crashed
  return err instanceof Error ? err.message : String(err)
}

function check(outcome: Outcome) {
  if (outcome.kind === 'fault') throw new PineError(outcome.fault.line, outcome.fault.message)
  if (outcome.kind === 'crashed') {
    console.warn('Pine:', outcome.why)
    throw new WorkerCrash(outcome.why)
  }
}

/** Runs one script for the chart. Every update computes the whole script again. */
export class Session {
  private stopped = new AbortController()
  private script: Prepared | null = null
  /** What `script` was prepared from. After a mistake the last good source goes on. */
  private source = ''
  private preparing = 0
  private mistake = false
  private running = false
  /** It took its worker down. Trying again would hold up the other scripts each time. */
  private broken = false
  private again = false
  private timer: ReturnType<typeof setTimeout> | undefined
  private lastCost = 0
  private lastEnd = 0
  private market = ''
  /** Counts how often the chart began anew, also with the same market. */
  private begins = 0
  private series = new Map<string, { key: SeriesKey; bars: PackedBars }>()
  private seriesFor = 0
  private older: { to: number; bars: PackedBars } | null = null
  private watch = new AlertWatch()
  private off: (() => void)[]
  private study: Study | null = null
  private area = ''
  private computed = false
  /** The last run with all it needed, for a search or a look inside. */
  last: (() => Run) | null = null

  /** `now` is the server's clock in Unix milliseconds. */
  constructor(
    private id: string, private client: PineClient, private now: () => number,
    private chart: Chart, private settings: Settings, private on: Handlers,
    /** null while the broker's terms are not known. */
    private terms: (symbol: string) => Terms | null = () => null,
  ) {
    this.market = this.marketName()
    this.off = [chart.on('market', () => {
      this.begins++
      this.changed()
    }), chart.on('bars', () => this.changed())]
    themed.add(this.recolored)
    void this.prepare()
  }

  /** Only scripts that ask for the colours of the chart run again. */
  private recolored = () => this.changed()

  stop() {
    themed.delete(this.recolored)
    this.stopped.abort()
    clearTimeout(this.timer)
    this.off.forEach((f) => f())
    this.study?.remove()
  }

  update(part: Partial<Settings>) {
    const { source, hidden } = this.settings
    this.settings = { ...this.settings, ...part }
    if (this.settings.source !== source || this.mistake) return void this.prepare()
    // What a changed script finds in the past isn't news.
    if (part.inputs || part.properties) this.watch = new AlertWatch()
    this.broken = false
    if (hidden !== this.settings.hidden) this.study?.setVisible(!this.settings.hidden)
    this.study?.setStatus({ kind: this.settings.hidden ? 'ready' : 'computing' })
    this.schedule(0)
  }

  private async prepare() {
    const turn = ++this.preparing
    const { source } = this.settings
    try {
      const outcome = await this.client.request({ kind: 'prepare', source, market: null }, this.stopped.signal)
      if (turn !== this.preparing) return
      check(outcome)
      if (outcome.kind !== 'prepared') throw new Error(`unexpected ${outcome.kind}`)
      this.script = outcome.prepared
      this.source = source
      this.mistake = this.broken = false
      this.watch = new AlertWatch()
      this.computed = false
      this.on.prepared(this.script)
      this.show(this.script)
      this.schedule(0)
    } catch (err) {
      if (this.stopped.signal.aborted || turn !== this.preparing) return
      this.mistake = true
      this.failed(err)
    }
  }

  private failed(err: unknown) {
    const message = explain(err)
    this.study?.setStatus({ kind: 'error', message })
    this.on.error(message, err instanceof PineError ? err.line : 0)
  }

  private show(script: Prepared) {
    const title = script.shorttitle || script.title
    const area = script.overlay ? 'price' : 'own'
    if (this.study && this.area !== area) {
      this.study.remove()
      this.study = null
    }
    this.area = area
    this.study?.setTitle(title)
    this.study ??= this.chart.addStudy({
      id: this.id, title, area, precision: script.precision ?? undefined,
      onSettings: () => this.on.settings(), onVisible: (visible) => this.on.visible(visible), onRemove: () => this.on.removed(),
    })
    this.study.setVisible(!this.settings.hidden)
    this.study.setStatus({ kind: this.settings.hidden ? 'ready' : 'computing' })
  }

  private marketName() {
    const { symbol, timeframe } = this.chart.market
    const colors = /\bchart\.[bf]g_color\b|^\s*import\s/m.test(this.source) ? theme.background : ''
    return `${symbol}|${timeframe}|${this.begins}|${colors}`
  }

  private changed() {
    const name = this.marketName()
    if (name !== this.market) {
      this.market = name
      this.broken = false
      this.computed = false
      this.last = null
      this.older = null
      this.series.clear()
      this.seriesFor = 0
      this.watch = new AlertWatch()
      if (!this.settings.hidden && !this.mistake) this.study?.setStatus({ kind: 'computing' })
    }
    if (this.broken) return
    // Slow scripts update less often, so that they never take more than
    // about a third of one processor core.
    const wait = Math.max(250, this.lastCost * 2)
    this.schedule(this.computed ? Math.max(0, this.lastEnd + wait - performance.now()) : 0)
  }

  private schedule(delay: number) {
    if (this.stopped.signal.aborted || this.settings.hidden || !this.script) return
    if (this.running) {
      this.again = true
      return
    }
    if (this.timer !== undefined && delay > 0) return
    clearTimeout(this.timer)
    this.timer = setTimeout(() => {
      this.timer = undefined
      void this.run()
    }, delay)
  }

  private async run() {
    this.running = true
    this.again = false
    const began = performance.now()
    const turn = [this.source, this.settings, this.market]
    const current = () => !this.stopped.signal.aborted && [this.source, this.settings, this.market].every((x, i) => x === turn[i])
    try {
      await this.compute(current)
    } catch (err) {
      if (current()) {
        this.broken = err instanceof ScriptTimeout || err instanceof WorkerCrash
        // The mistake in the newer source matters more than one in the old.
        if (!this.mistake) this.failed(err)
      }
    }
    this.lastEnd = performance.now()
    this.lastCost = this.lastEnd - began
    this.running = false
    if (this.again && !this.broken) this.schedule(current() ? Math.max(250, this.lastCost * 2) : 0)
  }

  private async compute(current: () => boolean) {
    const script = this.script!
    const { symbol, timeframe, digits } = this.chart.market
    const shown = this.chart.bars.packed()
    if (shown.length === 0) return
    const older = script.strategy ? await this.earlier(shown) : nothing
    if (!current()) return
    const count = countOf(older) + countOf(shown)
    const newest = timeOf(shown, countOf(shown) - 1)
    if (newest !== this.seriesFor) {
      this.series.clear()
      this.seriesFor = newest
    }
    // The worker takes the numbers it gets, so each round needs its own.
    const all = () => {
      const bars: PackedBars = new Float64Array(older.length + shown.length)
      bars.set(older)
      bars.set(shown, older.length)
      return bars
    }
    const first = timeOf(older.length ? older : shown, 0)
    const market = { symbol, description: '', mintick: Number((10 ** -digits).toFixed(digits)), timeframe: pineTimeframe(timeframe), background: theme.background, foreground: theme.bright }
    const properties = script.strategy ? await this.properties(script, symbol, market.mintick, current) : {}
    if (!current()) return
    // Each round may find another series the script reads.
    for (let round = 0; round < 8; round++) {
      const run: Run = {
        kind: 'run', source: this.source, market, now: this.now(), bars: all(),
        inputs: { ...Object.fromEntries(script.inputs.map((i) => [i.key, i.defval])), ...this.settings.inputs },
        properties,
        series: [...this.series.values()].map((s) => ({ key: s.key, bars: s.bars.slice() })),
      }
      const outcome = await this.client.request(run, this.stopped.signal)
      if (!current()) return
      // The worker took the numbers of the run itself.
      const series = [...this.series.values()]
      if (outcome.kind === 'result' || outcome.kind === 'fault') this.last = () => ({ ...run, bars: all(), series: series.map((s) => ({ ...s, bars: s.bars.slice() })) })
      check(outcome)
      if (outcome.kind === 'result') {
        this.computed = true
        this.study?.draw(toContent(outcome.result, timeOf(shown, 0), countOf(older)))
        if (!this.mistake) {
          this.study?.setStatus({ kind: 'ready' })
          const bars = all()
          this.on.result(outcome.result, Float64Array.from({ length: count }, (_, i) => timeOf(bars, i)))
        }
        const fired = this.watch.next(outcome.result, newest)
        if (fired.length) this.on.alerts(fired)
        return
      }
      if (outcome.kind !== 'needs') throw new Error(`unexpected ${outcome.kind}`)
      await Promise.all(outcome.series.map((key) => this.load(key, first, current)))
      if (!current()) return
    }
    throw new PineError(0, t.pine.tooManySeries)
  }

  /** What the script's variables held at a candle, null: at the newest one. */
  async inspect(time: number | null): Promise<Inspected | null> {
    const run = this.last?.()
    if (!run) return null
    try {
      const outcome = await this.client.request({ ...run, inspect: time ?? timeOf(run.bars, countOf(run.bars) - 1) }, this.stopped.signal)
      return outcome.kind === 'inspected' ? outcome.inspected : null
    } catch {
      // The run itself already tells when a script takes too long.
      return null
    }
  }

  /** What the user set, as the engine takes it. */
  private async properties(script: Prepared, symbol: string, mintick: number, current: () => boolean) {
    const own = this.settings.properties
    const until = performance.now() + termsMs
    for (;;) {
      const found = forEngine(script.properties ?? {}, own, mintick, needsTerms(own) ? this.terms(symbol) : null)
      if (found || !current()) return found ?? {}
      if (performance.now() > until) throw new PineError(0, t.pine.noTerms(symbol))
      await new Promise((r) => setTimeout(r, 200))
    }
  }

  /** Candles from before the chart's first one, so that a test covers enough trades. */
  private async earlier(shown: PackedBars): Promise<PackedBars> {
    const { symbol, timeframe } = this.chart.market
    const to = timeOf(shown, 0)
    const missing = testedBars - countOf(shown)
    if (missing <= 0 || this.chart.complete) return nothing
    if (this.older?.to !== to) {
      let bars = nothing
      try {
        // Markets close at weekends, so look back further than the candles need.
        const loaded = await this.chart.load(symbol, timeframe, to - missing * stepOf(timeframe) * 1.6)
        const end = loaded.find(to - 1) + 1
        bars = loaded.packed().slice(Math.max(0, end - missing) * barFields, end * barFields)
      } catch (err) {
        console.warn('Pine:', err)
      }
      this.older = { to, bars }
    }
    return this.older.bars
  }

  private async load(key: SeriesKey, from: number, current: () => boolean) {
    // An empty series counts as loaded: the script then sees `na`.
    let bars = nothing
    const timeframe = ownTimeframe(key.timeframe)
    try {
      if (!timeframe) throw new Error('unknown timeframe')
      // Averages of a longer timeframe need candles from before the chart.
      const earlier = from - olderBars * stepOf(timeframe)
      bars = (await this.chart.load(key.symbol.slice(key.symbol.lastIndexOf(':') + 1), timeframe, earlier)).packed()
    } catch (err) {
      console.warn('Pine:', t.pine.noSeries(key.symbol, key.timeframe, String(err)))
    }
    if (current()) this.series.set(`${key.symbol}|${key.timeframe}`, { key, bars })
  }
}
