import type { Bars, Chart, ChartEvents, Line, Market, Study, StudyContent } from '../chart/api'
import { BarStore } from '../chart/bars'
import type { Source } from '../chart/engine'
import type { Frame } from '../core/frames'

type Changed = (what: 'loaded' | 'older' | 'live' | 'candle') => void

const page = 5000
/** Candles that a line may reach back. */
const most = 40_000

/** Candles that nobody sees. */
class Candles {
  readonly bars = new BarStore()
  readonly users = new Set<Changed>()
  complete = false
  private stop: () => void
  private ended = false
  private loading: Promise<void>
  private newest = 0

  constructor(private source: Source, readonly symbol: string, readonly timeframe: Frame, from: number) {
    this.stop = source.follow(symbol, timeframe, (bars) => {
      // Before the first page they would leave a gap.
      if (this.ended || this.bars.length === 0) return
      this.bars.merge(bars)
      this.tell(this.isNew() ? 'candle' : 'live')
    })
    this.loading = this.load(from).catch(() => {})
  }

  /** Loads older ones until this time. */
  reach(from: number) {
    this.loading = this.loading.then(() => this.load(from)).catch(() => {})
  }

  end() {
    this.ended = true
    this.stop()
  }

  private isNew() {
    const newest = this.bars.time(this.bars.length - 1)
    const is = newest > this.newest
    this.newest = newest
    return is
  }

  private async load(from: number) {
    while (!this.ended && !this.complete && this.bars.length < most && (this.bars.length === 0 || this.bars.time(0) > from)) {
      const first = this.bars.length === 0
      const got = await this.source.history(this.symbol, this.timeframe, first ? 0 : this.bars.time(0) / 1000, first && from === Infinity ? 1000 : page)
      if (this.ended) return
      if (this.bars.prepend(got) === 0) this.complete = true
      if (this.bars.length === 0) return
      this.isNew()
      this.tell(first ? 'loaded' : 'older')
    }
  }

  private tell(what: Parameters<Changed>[0]) {
    for (const f of [...this.users]) f(what)
  }
}

/** Alarms on the same symbol and timeframe share their candles. */
export class Markets {
  private all = new Map<string, Candles>()
  constructor(private source: Source) {}

  /** `from`: how far back they are needed, Infinity for a page. */
  follow(symbol: string, timeframe: Frame, from: number, changed: Changed): { bars: Bars; complete: () => boolean; end: () => void } {
    const key = `${symbol}|${timeframe}`
    let own = this.all.get(key)
    if (own) own.reach(from)
    else this.all.set(key, (own = new Candles(this.source, symbol, timeframe, from)))
    const candles = own
    // Each call is a user of its own.
    const user: Changed = (what) => changed(what)
    candles.users.add(user)
    return {
      bars: candles.bars,
      complete: () => candles.complete,
      end: () => {
        if (!candles.users.delete(user) || candles.users.size > 0) return
        candles.end()
        this.all.delete(key)
      },
    }
  }

  async load(symbol: string, timeframe: Frame, from: number): Promise<Bars> {
    const out = new BarStore()
    do {
      const got = await this.source.history(symbol, timeframe, out.length ? out.time(0) / 1000 : 0, page)
      if (out.prepend(got) === 0) break
    } while (out.time(0) > from && out.length < most)
    return out
  }
}

/** The server corrects a candle shortly after it closed. */
const settling = 3000

/** A chart without a picture, for a script that only an alarm needs. It computes once per candle. */
export class Unseen implements Chart {
  readonly market: Market
  readonly bars: Bars
  private listeners = new Set<(what: ChartEvents['bars']) => void>()
  private timer: ReturnType<typeof setTimeout> | undefined
  private candles: ReturnType<Markets['follow']>

  constructor(private markets: Markets, symbol: string, timeframe: Frame, digits: number, wait = settling) {
    this.market = { symbol, timeframe, digits }
    this.candles = markets.follow(symbol, timeframe, Infinity, (what) => {
      if (what === 'live') return
      clearTimeout(this.timer)
      this.timer = setTimeout(() => this.listeners.forEach((f) => f('live')), what === 'candle' ? wait : 0)
    })
    this.bars = this.candles.bars
  }

  get complete() {
    return this.candles.complete()
  }

  end() {
    clearTimeout(this.timer)
    this.candles.end()
  }

  on<K extends keyof ChartEvents>(event: K, listener: (value: ChartEvents[K]) => void): () => void {
    if (event !== 'bars') return () => {}
    const own = listener as (what: ChartEvents['bars']) => void
    this.listeners.add(own)
    return () => void this.listeners.delete(own)
  }

  load = (symbol: string, timeframe: Frame, from: number) => this.markets.load(symbol, timeframe, from)

  addStudy({ id }: { id: string }): Study {
    return { id, draw: (_: StudyContent) => {}, setStatus() {}, setTitle() {}, setVisible() {}, remove() {} }
  }

  addLine(): Line {
    return { set() {}, remove() {} }
  }
}
