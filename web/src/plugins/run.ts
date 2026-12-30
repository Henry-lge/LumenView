import type { Bars, Chart, Study, StudyContent } from '../chart/api'
import type { CardContent, Drawn, Manifest, Outcome, Work } from './types'

/** Older candles are left out, as each run sends all of them. */
export const mostBars = 5000
/** Every run starts a process, so live prices wait. */
const pause = 2000
export const colors = ['#4c8dff', '#f2a33c', '#a06bff', '#2bb3a3', '#e2578a', '#8a94a6']

export function barsOf(bars: Bars): Work['bars'] {
  const from = Math.max(0, bars.length - mostBars)
  const list = (of: (i: number) => number) => Array.from({ length: bars.length - from }, (_, i) => of(from + i))
  return { time: list(bars.time), open: list(bars.open), high: list(bars.high), low: list(bars.low), close: list(bars.close), volume: list(bars.volume) }
}

/** `start`: the time of the first candle that was computed. */
export const contentOf = ({ plots, levels }: Drawn, start: number): StudyContent => ({
  start,
  plots: plots.map((p, i) => ({
    kind: p.style, title: p.title, values: p.values, color: p.color ?? colors[i % colors.length]!, colors: null, width: 2, dash: 'solid', base: 0, bridged: false,
    offset: 0, pane: true, priceScale: true, legend: true, overlay: false,
  })),
  levels: levels.map((l) => ({ title: l.title, price: l.price, color: l.color ?? colors[5]!, dash: 'dashed', width: 1, visible: true })),
})

export type State = { kind: 'computing' } | { kind: 'ready'; /** How long it took. */ ms: number } | { kind: 'error'; message: string; /** 0: unknown. */ line: number }

export interface Tools {
  run: (id: string, work: Work) => Promise<Outcome>
  /** In words. */
  explain: (err: unknown) => string
  trades: (symbol: string) => object[]
  onState?: (state: State) => void
  /** null: what it told before is about another market. */
  onCard?: (card: CardContent | null) => void
  onNotes?: (notes: string) => void
  onRemove?: () => void
}

/** One plugin in one chart. After a failure it stands still until the candles, the inputs or the market change. */
export class PluginStudy {
  /** null: it has nothing for the chart, only a card. */
  private study: Study | null
  private off: () => void
  private timer: ReturnType<typeof setTimeout> | undefined
  private running = false
  private again = false
  private ended = false
  private halted = false
  private last = 0
  /** Nothing of it was drawn yet, or the last try failed. */
  private fresh = true
  /** Counts what makes a running answer worthless. */
  private turn = 0
  private newest = 0

  constructor(id: string, private manifest: Manifest, private inputs: Work['inputs'], private chart: Chart, private on: Tools) {
    this.study = !manifest.draws ? null : chart.addStudy({ id, title: manifest.title, area: manifest.overlay ? 'price' : 'own', ...(on.onRemove && { onRemove: on.onRemove }), onVisible: (v) => this.study?.setVisible(v) })
    const offs = [
      chart.on('market', () => { this.on.onCard?.(null); this.begin() }),
      chart.on('bars', (what) => {
        if (what !== 'live') return this.begin()
        const time = chart.bars.time(chart.bars.length - 1)
        // Another candle is another chance.
        if (time !== this.newest) this.halted = false
        this.soon()
      }),
    ]
    this.off = () => offs.forEach((f) => f())
    this.begin()
  }

  change(inputs: Work['inputs']) {
    this.inputs = inputs
    this.begin()
  }

  stop() {
    this.ended = true
    this.turn++
    clearTimeout(this.timer)
    this.off()
    this.study?.remove()
  }

  private begin() {
    this.turn++
    this.halted = false
    this.last = 0
    clearTimeout(this.timer)
    this.timer = undefined
    this.soon()
  }

  private soon() {
    if (this.ended || this.halted) return
    if (this.running) return void (this.again = true)
    if (this.timer !== undefined) return
    this.timer = setTimeout(() => {
      this.timer = undefined
      void this.compute()
    }, Math.max(0, this.last + pause - Date.now()))
  }

  private async compute() {
    const { bars, market } = this.chart
    if (bars.length === 0) return
    const { turn } = this
    this.running = true
    this.again = false
    this.newest = bars.time(bars.length - 1)
    this.study?.setStatus({ kind: 'computing' })
    const began = Date.now()
    if (this.fresh) this.on.onState?.({ kind: 'computing' })
    try {
      const work = { symbol: market.symbol, timeframe: String(market.timeframe), digits: market.digits, bars: barsOf(bars), inputs: this.inputs, trades: this.manifest.rights.includes('trades') ? this.on.trades(market.symbol) : [] }
      const outcome = await this.on.run(this.manifest.id, work)
      if (turn === this.turn) {
        this.on.onNotes?.(outcome.notes)
        if (outcome.kind === 'drawn') {
          this.study?.draw(contentOf(outcome.drawn, work.bars.time[0]!))
          this.study?.setStatus({ kind: 'ready' })
          this.on.onCard?.(outcome.drawn.card ?? null)
          this.fresh = false
          this.on.onState?.({ kind: 'ready', ms: Date.now() - began })
        } else this.fail(outcome.message, outcome.line)
      }
    } catch (err) {
      if (turn === this.turn) this.fail(this.on.explain(err))
    }
    this.running = false
    this.last = Date.now()
    if (turn !== this.turn) this.last = 0
    if (this.again || turn !== this.turn) this.soon()
  }

  private fail(message: string, line = 0) {
    this.halted = true
    this.fresh = true
    this.study?.setStatus({ kind: 'error', message: line > 0 ? `${line}: ${message}` : message })
    this.on.onState?.({ kind: 'error', message, line })
  }
}
