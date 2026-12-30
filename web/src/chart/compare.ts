import type { Bar } from '../api'
import type { Frame } from '../core/frames'
import { price as format, withPercent } from '../format'
import { t } from '../strings'
import { BarStore } from './bars'
import type { Source } from './engine'
import { type Area, type Context, type TimeView, visible } from './view'

/** More lines than this nobody can tell apart. */
export const mostCompared = 5
export const compareColors = ['#ff9800', '#4fc3d9', '#f06292', '#ffd54f', '#9ccc65']

interface Rival {
  symbol: string
  color: string
  bars: BarStore
  complete: boolean
  loading: boolean
  gone: boolean
  unfollow(): void
  row: HTMLElement
  name: HTMLElement
  change: HTMLElement
}
interface Reach { symbol: string; color: string; from: number; scale: number }

const page = 1000
/** Pages without news from the user. Then the next movement goes on. */
const mostPages = 20

export const percent = (by: number): string => withPercent(`${by > 0.004 ? '+' : ''}${format(Math.abs(by) < 0.005 ? 0 : by, 2)}`)

/**
 * Other symbols as lines. Each begins at the price of the chart's own symbol
 * at the first candle in view, so equal heights are equal changes in percent.
 */
export class Rivals {
  private all: Rival[] = []
  private timeframe: Frame = 'H1'
  readonly element = document.createElement('div')

  constructor(private source: Source, private changed: () => void, private onRemove: (symbol: string) => void) {
    this.element.className = 'chart-compare'
  }

  get empty() {
    return this.all.length === 0
  }

  set(symbols: readonly string[], timeframe: Frame) {
    const wanted = symbols.slice(0, mostCompared)
    const kept = timeframe !== this.timeframe ? [] : this.all.filter((r) => wanted.includes(r.symbol))
    for (const r of this.all) if (!kept.includes(r)) this.end(r)
    this.timeframe = timeframe
    // Colors in use stay where they are.
    const free = compareColors.filter((c) => !kept.some((r) => r.color === c))
    this.all = wanted.map((symbol) => kept.find((r) => r.symbol === symbol) ?? this.begin(symbol, timeframe, free.shift()!))
    this.element.replaceChildren(...this.all.map((r) => r.row))
    this.changed()
  }

  /** Loads all of them anew, as the candles are now those of another time. */
  restart() {
    const symbols = this.all.map((r) => r.symbol)
    this.destroy()
    this.set(symbols, this.timeframe)
  }

  recolor() {
    for (const r of this.all) r.name.style.color = visible(r.color)
  }

  destroy() {
    this.all.forEach((r) => this.end(r))
    this.all = []
  }

  private end(r: Rival) {
    r.gone = true
    r.unfollow()
  }

  private begin(symbol: string, timeframe: Frame, color: string): Rival {
    const row = document.createElement('div')
    const [name, change] = [document.createElement('span'), document.createElement('span')]
    name.textContent = symbol
    name.style.color = visible(color)
    const remove = document.createElement('button')
    remove.type = 'button'
    remove.title = t.chart.remove
    remove.setAttribute('aria-label', `${t.chart.remove}: ${symbol}`)
    remove.textContent = '×'
    remove.onclick = () => this.onRemove(symbol)
    row.append(name, change, remove)
    const own: Rival = { symbol, color, bars: new BarStore(), complete: false, loading: true, gone: false, unfollow: () => {}, row, name, change }
    let early: Bar[] = []
    own.unfollow = this.source.follow(symbol, timeframe, (bars) => {
      if (own.gone) return
      if (own.bars.length === 0) return void (early = early.concat(bars))
      own.bars.merge(bars)
      this.changed()
    })
    this.source.history(symbol, timeframe, 0, page).then((bars) => {
      if (own.gone) return
      own.bars.merge(bars)
      own.bars.merge(early)
      own.complete = bars.length === 0
      own.loading = false
      this.changed()
    }, () => {})
    return own
  }

  /** Loads what is missing back to a time. */
  reach(from: number) {
    for (const r of this.all) if (!r.loading && !r.complete && r.bars.time(0) > from) void this.older(r, from)
  }

  private async older(r: Rival, from: number) {
    r.loading = true
    try {
      for (let i = 0; i < mostPages && !r.complete && r.bars.time(0) > from; i++) {
        const got = await this.source.history(r.symbol, this.timeframe, r.bars.time(0) / 1000, 5 * page)
        if (r.gone) return
        if (r.bars.prepend(got) === 0) r.complete = true
      }
      this.changed()
    } catch {
      // The next movement tries again.
    } finally {
      r.loading = false
    }
  }

  /** Where each line begins, and what its prices are multiplied with. */
  private reaches(view: TimeView): (Reach & { bars: BarStore })[] {
    const [from, to] = view.visible()
    return this.all.flatMap((r) => {
      if (r.bars.length === 0) return []
      for (let i = Math.max(0, from); i <= to; i++) {
        const at = r.bars.find(view.time(i))
        const own = this.priceOf(view, i)
        if (at >= 0 && r.bars.close(at) > 0 && own > 0) return [{ symbol: r.symbol, color: visible(r.color), bars: r.bars, from: i, scale: own / r.bars.close(at) }]
      }
      return []
    })
  }

  private priceOf(view: TimeView, i: number): number {
    const at = view.source ? (view.source[i] ?? 0) : i
    return at < view.real.length ? view.real.close(at) : NaN
  }

  /** The lowest and highest place the lines need. */
  range(view: TimeView): [number, number] {
    let [low, high] = [Infinity, -Infinity]
    const [, to] = view.visible()
    for (const { bars, from, scale } of this.reaches(view)) {
      for (let i = from; i <= to; i++) {
        const y = bars.close(bars.find(view.time(i))) * scale
        low = Math.min(low, y)
        high = Math.max(high, y)
      }
    }
    return [low, high]
  }

  paint(ctx: Context, area: Area, view: TimeView) {
    const [, to] = view.visible()
    ctx.lineWidth = 1.5
    ctx.lineJoin = 'round'
    for (const { bars, from, scale, color } of this.reaches(view)) {
      ctx.strokeStyle = color
      ctx.beginPath()
      for (let i = from; i <= to; i++) ctx.lineTo(view.x(i), area.y(bars.close(bars.find(view.time(i))) * scale))
      ctx.stroke()
    }
  }

  /** The newest visible value of each line as a label, and the values of one candle in the legend. */
  values(view: TimeView, index: number | null): { price: number; color: string; text: string }[] {
    const [, to] = view.visible()
    const found = this.reaches(view)
    const changeAt = (r: (typeof found)[number], i: number) => {
      const start = r.bars.close(r.bars.find(view.time(r.from)))
      return (r.bars.close(r.bars.find(view.time(Math.max(r.from, i)))) / start - 1) * 100
    }
    for (const r of this.all) {
      const own = found.find((f) => f.symbol === r.symbol)
      r.change.textContent = own ? percent(changeAt(own, index ?? to)) : r.loading ? '…' : '–'
    }
    return found.map((r) => ({ price: r.bars.close(r.bars.find(view.time(to))) * r.scale, color: visible(r.color), text: percent(changeAt(r, to)) }))
  }

  /** Names and values as text, for pictures. */
  words = () => this.all.map((r) => ({ text: `${r.symbol} ${r.change.textContent}`, color: visible(r.color) }))
}
