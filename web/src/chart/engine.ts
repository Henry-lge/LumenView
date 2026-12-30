import { screen } from './screen'
import type { Bar } from '../api'
import { endOf, type Frame, stepOf } from '../core/frames'
import { price as format } from '../format'
import { t } from '../strings'
import type { Bars, Chart, ChartEvents, Line, LineOptions, Market, PlaceEvent, Study, StudyContent, StudyOptions } from './api'
import { BarStore } from './bars'
import { paintPrices, paintVolume } from './candles'
import { percent, Rivals } from './compare'
import { derive, resample, usualBox, usualVolume, volumeBars } from './derive'
import { Legend } from './legend'
import { PriceLines } from './lines'
import { day, type Flow, footHeight, paintFoot, paintPrints, paintProfile, profileLeft, showsPrints, showsProfile, tickBars } from './flow'
import { hasBox, isByPrice, isByVolume, isCounted, isFlow, type Look } from './look'
import type { Rect } from './marks'
import { digitsFor, fullTime, indexOf, logMarks, priceMarks, spread, shortDay, timeAt, timeMarks } from './scale'
import { axisValues, candleColors, ringAt, StudyPainter, studyRange, type StudyState } from './study'
import { DrawingLayer, type Tools } from './tools'
import type { Clock } from './zone'
import { Area, type Context, crisp, fontOf, type Grip, type Layer, type Point, readable, minSpacing, maxSpacing, theme, themed, TimeView } from './view'

/** Where the candles come from. Times are in seconds, as the core sends them. */
export interface Source {
  /** The last `count` candles before `before`, 0 for the newest. Empty: nothing older. */
  history(symbol: string, timeframe: Frame, before: number, count: number): Promise<Bar[]>
  follow(symbol: string, timeframe: Frame, onBars: (bars: Bar[]) => void): () => void
}

const page = 1000
const axisHeight = 26
const least = 40
/** Candles that `showRange` loads at most. */
const most = 200_000
const plusWidth = 20
/** Candles behind a chart of bricks. A few bricks can take very many. */
const mostBehind = 20_000
/** Minutes that bars of volume are made of, at most. */
const mostMinutes = 60_000
const minutePage = 5000

type Listener = (value: never) => void

/**
 * A chart on two canvases: one for candles, studies and axes, and one for
 * the crosshair above it, so that moving the pointer draws no candles.
 */
export class CandleChart implements Chart {
  readonly bars = new BarStore()
  complete = false
  private view: TimeView
  private main = new Area(null, 3)
  private areas: Area[] = [this.main]
  private studies = new Map<string, StudyState>()
  private legends = new Map<Area, Legend>()
  private lines: PriceLines
  private drawings: DrawingLayer | null
  private rivals: Rivals
  private compared: readonly string[] = []
  /** The time another chart points at. */
  private ghost: number | null = null
  private layers: Layer[]
  private backdrop: ((ctx: Context, area: Area, view: TimeView) => void) | null = null
  private listeners = new Map<string, Set<Listener>>()
  /** The usual size of a brick for this market. It must not change while candles arrive. */
  private usual = 0
  /** The same for the volume of a bar. */
  private usualAmount = 0
  /** The candles of a minute, while bars of volume are drawn from them. */
  private minutes: { bars: BarStore; loading: boolean; complete: boolean; end: () => void } | null = null
  /** Counts how often the drawn bars were made anew. */
  private made = 0
  private moved = new WeakMap<StudyContent, { made: number; content: StudyContent }>()
  /** How much of the height the volume takes, 0 for none. */
  private volume = 0.16
  private quote: { bid: number | null; ask: number | null } | null = null
  private clock: Clock = (time) => time
  /** How long the newest candle goes on, as text. */
  private left = ''
  private tips: { rect: Rect; text: string }[] = []
  /** The studies as drawn last. */
  private shown: StudyState[] = []

  private root = document.createElement('div')
  private base = document.createElement('canvas')
  private top = document.createElement('canvas')
  private ctx: Context
  private over: Context
  private tip = document.createElement('div')
  private toNewest = document.createElement('button')
  /** The one that the chart is in, which need not be that of the program. */
  private window: Window & typeof globalThis
  private width = 0
  private height = 0
  private ratio = 1
  private axisWidth = 60

  private frame = 0
  private stale = { base: true, over: true }
  private pointer: { x: number; y: number } | null = null
  private hovered = -1
  private flow: Flow | null = null
  private abort = new AbortController()
  private observer: ResizeObserver
  /** Counts markets, so late answers for an earlier one are dropped. */
  private turn = 0
  /** Counts calls of `showRange`, only the last one moves the chart. */
  private ranges = 0
  private loading = false
  /** What is loading, or loaded last. */
  private work: Promise<void> = Promise.resolve()
  private dragging = false
  private unfollow = () => {}
  /** Gives up what the user drags. */
  private release = () => {}

  constructor(box: HTMLElement, public market: Market, private source: Source, tools?: Tools, private others: Source = source) {
    this.window = box.ownerDocument?.defaultView ?? window
    this.view = new TimeView(this.bars, market)
    this.lines = new PriceLines({
      repaint: () => this.repaint(),
      round: (price) => Number(price.toFixed(this.market.digits)),
      tip: (rect, text) => void this.tips.push({ rect, text }),
    })
    this.drawings = tools ? new DrawingLayer(tools, this.lines.host) : null
    this.drawings?.setSymbol(market.symbol)
    this.layers = this.drawings ? [this.drawings, this.lines] : [this.lines]
    this.root.className = 'own-chart'
    this.top.tabIndex = 0
    this.top.setAttribute('role', 'img')
    this.tip.className = 'chart-tip'
    this.tip.hidden = true
    this.toNewest.className = 'to-newest'
    this.toNewest.type = 'button'
    this.toNewest.textContent = '»'
    this.toNewest.title = t.chart.newest
    this.toNewest.setAttribute('aria-label', t.chart.newest)
    this.toNewest.hidden = true
    this.toNewest.onclick = () => this.showNewest()
    this.root.append(this.base, this.top, this.toNewest, this.tip)
    box.append(this.root)
    this.ctx = this.base.getContext('2d', { alpha: false })!
    this.over = this.top.getContext('2d')!
    this.rivals = new Rivals(others, () => this.repaint(), (symbol) => this.emit('uncompare', symbol))
    this.legendOf(this.main).element.prepend(this.rivals.element)
    this.listen()
    this.observer = new this.window.ResizeObserver(() => {
      this.resize()
      // A new size empties the canvas. Until the next frame it would be black.
      if (this.frame) this.flush()
    })
    this.observer.observe(this.root)
    this.resize()
    this.work = this.begin()
    themed.add(this.recolor)
  }

  private recolor = () => {
    this.rivals.recolor()
    this.repaint()
  }

  /** Whether it is in another window than the program. */
  get isElsewhere(): boolean {
    return this.window !== window
  }

  destroy() {
    themed.delete(this.recolor)
    this.release()
    this.turn++
    this.unfollow()
    this.minutes?.end()
    this.drawings?.destroy()
    this.rivals.destroy()
    this.abort.abort()
    this.observer.disconnect()
    this.window.cancelAnimationFrame(this.frame)
    this.listeners.clear()
    this.root.remove()
    // WebKit frees the memory of a canvas late unless it is made small.
    this.base.width = this.top.width = 0
  }

  on<K extends keyof ChartEvents>(event: K, listener: (value: ChartEvents[K]) => void): () => void {
    let set = this.listeners.get(event)
    if (!set) this.listeners.set(event, (set = new Set()))
    set.add(listener as Listener)
    return () => void set.delete(listener as Listener)
  }

  private emit<K extends keyof ChartEvents>(event: K, value: ChartEvents[K]) {
    for (const l of [...(this.listeners.get(event) ?? [])]) (l as (value: ChartEvents[K]) => void)(value)
  }

  private heard = (event: keyof ChartEvents) => (this.listeners.get(event)?.size ?? 0) > 0

  private place(p: { x: number; y: number }, touch = false): PlaceEvent {
    const r = this.top.getBoundingClientRect()
    return {
      price: this.lines.host.round(this.main.price(p.y)),
      // Bricks of one candle are milliseconds apart.
      time: Math.floor(this.view.time(Math.round(this.view.index(p.x))) / 1000) * 1000,
      x: r.left + p.x, y: r.top + p.y,
      line: this.lines.find({ ...p, area: this.main, touch })?.line ?? null,
      reset: () => {
        this.main.auto = true
        this.resetTime()
      },
    }
  }

  private resetTime() {
    this.view.spacing = 8
    this.view.offset = 6
    this.repaint()
  }

  // Candles

  setMarket(market: Market) {
    const old = this.market
    if (old.symbol === market.symbol && old.timeframe === market.timeframe) return
    // A price for one symbol must never be dropped on another.
    this.release()
    this.unfollow()
    this.market = this.view.market = market
    if (old.symbol !== market.symbol) this.drawings?.setSymbol(market.symbol)
    this.bars.clear()
    this.setCompare(this.compared)
    this.usual = this.usualAmount = 0
    this.flow = null
    this.follow()
    this.remake()
    this.main.auto = true
    this.view.offset = 6
    for (const s of this.studies.values()) s.content = null
    this.emit('market', market)
    this.repaint()
    this.work = this.begin()
  }

  /**
   * All candles anew, because the source tells another past now. The old ones
   * stay in sight until then, but nobody gets them mixed with the new ones.
   * With `empty` they go at once.
   */
  reload(empty = false) {
    this.release()
    this.unfollow()
    if (empty) {
      // Another time can have other prices, and bricks of another size.
      this.usual = this.usualAmount = 0
      this.main.auto = true
      this.wipe()
    }
    this.rivals.restart()
    this.follow()
    this.work = this.begin(!empty)
    this.repaint()
  }

  /** Whether the scale shows any of the prices, as one that was set by hand can be far away after a jump. */
  private inSight(): boolean {
    const { view, main } = this
    const [from, to] = view.visible()
    for (let i = from; i <= to; i++) if (view.bars.high(i) >= main.min && view.bars.low(i) <= main.max) return true
    return false
  }

  private wipe() {
    this.bars.clear()
    this.remake()
    if (this.view.offset < 0) this.view.offset = 6
    for (const s of this.studies.values()) s.content = null
    this.emit('market', this.market)
  }

  private async begin(again = false) {
    const turn = ++this.turn
    const { symbol, timeframe } = this.market
    this.complete = false
    this.loading = true
    let early: Bar[] = []
    let loaded = false
    this.unfollow = this.source.follow(symbol, timeframe, (bars) => {
      if (turn !== this.turn) return
      if (loaded) this.live(bars)
      else early = early.concat(bars)
    })
    try {
      const bars = await this.source.history(symbol, timeframe, 0, page)
      if (turn !== this.turn) return
      if (again) this.wipe()
      this.bars.merge(bars)
      this.bars.merge(early)
      this.complete = bars.length === 0
      loaded = true
      this.remake()
      if (isFlow(this.view.look.style)) this.fitFlow()
      this.view.clamp()
      if (again && !this.inSight()) this.main.auto = true
      this.emit('bars', 'loaded')
    } catch {
      // Only for good: signed out or an unknown symbol. The page shows that.
      return
    } finally {
      if (turn === this.turn) this.loading = false
    }
    this.repaint()
  }

  /** Loads the minutes if bars of volume are to be seen, or lets them go. */
  private follow() {
    this.minutes?.end()
    this.minutes = null
    if (!isByVolume(this.view.look.style) || this.market.timeframe === 'M1') return
    const { symbol } = this.market
    const own = { bars: new BarStore(), loading: false, complete: false, end: () => {} }
    let early: Bar[] = []
    own.end = this.others.follow(symbol, 'M1', (bars) => {
      if (this.minutes !== own) return
      if (own.bars.length === 0) return void (early = early.concat(bars))
      const last = own.bars.time(own.bars.length - 1)
      own.bars.merge(bars)
      this.renew()
      // After an interruption minutes can be missing in between.
      if (bars.length && bars[0]!.time * 1000 > last + 60_000) {
        void this.others.history(symbol, 'M1', 0, page).then((more) => {
          if (this.minutes !== own) return
          own.bars.merge(more.slice(0, -1).filter((b) => b.time * 1000 >= last))
          this.renew()
        }, () => {})
      }
    })
    this.minutes = own
    void this.loadMinutes().then(() => {
      if (this.minutes !== own || own.bars.length === 0) return
      own.bars.merge(early)
      this.renew()
    })
  }

  private async loadMinutes() {
    const own = this.minutes
    if (!own || own.loading || own.complete || own.bars.length >= mostMinutes) return
    own.loading = true
    try {
      const older = await this.others.history(this.market.symbol, 'M1', own.bars.length ? own.bars.time(0) / 1000 : 0, minutePage)
      if (this.minutes !== own) return
      if (own.bars.prepend(older) === 0) own.complete = true
      this.renew()
    } catch {
      // The next movement tries again.
    } finally {
      own.loading = false
    }
  }

  /** The drawn bars anew. Whoever looks at the past stays there. */
  private renew() {
    const { view } = this
    const time = view.offset < 0 && view.bars.length > 0 ? view.time(view.bars.length - 1 + Math.round(view.offset)) : null
    this.remake()
    if (time !== null) view.offset = view.indexOf(time) - (view.bars.length - 1)
    this.repaint()
  }

  private live(bars: Bar[]) {
    if (bars.length === 0) return
    const last = this.bars.length ? this.bars.time(this.bars.length - 1) : 0
    const expected = timeAt(this.bars, this.market.timeframe, this.bars.length)
    const gap = this.bars.length > 0 && bars[0]!.time * 1000 > expected
    this.take(bars)
    // After an interruption candles can be missing in between. A weekend
    // looks the same, asking once more does no harm.
    if (gap) void this.fillGap(last)
  }

  private async fillGap(after: number) {
    const turn = this.turn
    const { symbol, timeframe } = this.market
    const bars = await this.source.history(symbol, timeframe, 0, page).catch(() => [])
    // The newest one may have moved on since.
    if (turn === this.turn) this.take(bars.slice(0, -1).filter((b) => b.time * 1000 >= after))
  }

  private take(bars: Bar[]) {
    const before = this.view.bars.length
    this.bars.merge(bars)
    this.remake()
    const added = this.view.bars.length - before
    // Whoever looks at the past stays there.
    if (this.view.offset < 0) this.view.offset -= added
    this.emit('bars', 'live')
    this.repaint()
  }

  private loadOlder(count = page) {
    if (this.loading || this.complete || this.bars.length === 0) return
    this.loading = true
    this.work = this.fetchOlder(count)
  }

  private async fetchOlder(count: number) {
    const turn = this.turn
    const { symbol, timeframe } = this.market
    try {
      const older = await this.source.history(symbol, timeframe, this.bars.time(0) / 1000, count)
      if (turn !== this.turn) return
      if (this.bars.prepend(older) === 0) this.complete = true
      this.remake()
      this.emit('bars', 'older')
      this.repaint()
    } catch {
      // The next movement tries again.
    } finally {
      if (turn === this.turn) this.loading = false
    }
  }

  async load(symbol: string, timeframe: Frame, from: number): Promise<Bars> {
    const out = new BarStore()
    let before = 0
    do {
      const got = await this.source.history(symbol, timeframe, before, 5000)
      if (out.prepend(got) === 0) break
      before = out.time(0) / 1000
    } while (out.time(0) > from)
    return out
  }

  /** The volume of a bar right now, null if the bars do not go by it. */
  get amount(): number | null {
    const { style, box } = this.view.look
    if (!isCounted(style) || this.usualAmount === 0) return null
    return Math.round(box) || (isByVolume(style) ? this.usualAmount : this.suggested)
  }

  /** The volume that makes about as many bars as there are candles now. */
  get suggested(): number {
    // Ticks are recorded only since a while, so a bar for each minute.
    return usualVolume(this.bars, isByVolume(this.view.look.style) ? 1 : stepOf(this.market.timeframe) / 60_000)
  }

  /** The size of a brick right now, null if the bars have none. */
  get box(): number | null {
    return hasBox(this.view.look.style) && this.usual > 0 ? this.view.box : null
  }

  setLook(look: Look) {
    const { view } = this
    const before = view.look
    if (before === look) return
    view.look = look
    if (before.style !== look.style || before.box !== look.box) {
      // Another number of bars would show another time.
      const back = isByPrice(before.style) || isByPrice(look.style)
      if (back) this.release()
      if (isByVolume(before.style) !== isByVolume(look.style)) this.follow()
      if (before.style !== look.style) this.flow = null
      this.remake()
      if (back) view.offset = 6
      if (isFlow(look.style)) this.fitFlow()
      else if (isFlow(before.style)) {
        view.spacing = 8
        view.offset = 6
      }
    }
    if (before.scale !== look.scale || before.inverted !== look.inverted) {
      // A line in the hand would jump to another price.
      this.release()
      this.main.logarithmic = look.scale === 'log'
      this.main.inverted = look.inverted
      this.main.auto = true
    }
    this.repaint()
  }

  /** Room for the numbers of a footprint, or for three days of a market profile. */
  private fitFlow() {
    const { view, bars } = this
    const step = stepOf(this.market.timeframe)
    view.offset = 0.5
    if (view.look.style === 'footprint') view.spacing = 115
    else if (step < day && bars.length > 0) {
      const last = bars.time(bars.length - 1)
      view.spacing = Math.min(maxSpacing, Math.max(minSpacing, (view.width || 1080) / 3 / (day / step)))
      // The letters of today can go on until its end.
      view.offset = ((Math.floor(last / day) + 1) * day - last) / step - 0.5
    } else return
    this.main.auto = true
  }

  /** What `ticks`, `footprint` and `marketProfile` show. Without it they show the candles. */
  setFlow(flow: Flow | null) {
    if (flow === null && this.flow === null) return
    this.flow = flow
    if (this.view.look.style === 'ticks') this.renew()
    else this.repaint()
  }

  /** Makes the bars that are drawn from the candles. */
  private remake() {
    const { view, bars } = this
    const { digits } = this.market
    const { style, box } = view.look
    this.made++
    if (bars.length > 0 && this.usual === 0) this.usual = usualBox(bars, digits)
    if (bars.length > 1 && this.usualAmount === 0) this.usualAmount = usualVolume(bars)
    // Far smaller bricks than candles would be too many to draw.
    view.box = box > 0 ? Math.max(box, this.usual / 10) : this.usual
    // Until the minutes are there it shows the candles.
    const other = isByVolume(style) ? volumeBars(this.minutes?.bars ?? bars, box || this.usualAmount, bars)
      : this.flow?.kind === 'ticks' && style === 'ticks' ? tickBars(this.flow.bars, bars) : derive(bars, style, view.box, digits)
    view.bars = other?.bars ?? bars
    view.source = other?.source ?? null
    view.begin = other?.begin ?? 0
    view.strokes = other?.strokes ?? []
  }

  /** The studies with their content where the drawn bars are. */
  private placed(): StudyState[] {
    const { view, bars } = this
    const all = [...this.studies.values()]
    const { source } = view
    if (!source || bars.length === 0) return all
    return all.map((s) => {
      if (!s.content) return s
      let found = this.moved.get(s.content)
      if (found?.made !== this.made) {
        const start = indexOf(bars, this.market.timeframe, s.content.start)
        found = { made: this.made, content: resample(s.content, start, bars, view.bars, source, view.begin) }
        this.moved.set(s.content, found)
      }
      return { ...s, content: found.content }
    })
  }

  /** Shows the volume of each candle on a share of the height. With 0 the candles get that room. */
  setVolume(share: number) {
    if (share === this.volume) return
    this.volume = share
    this.repaint()
  }

  setQuote(quote: { bid: number | null; ask: number | null } | null) {
    this.quote = quote
    this.repaint()
  }

  /** Shows other symbols as lines. */
  setCompare(symbols: readonly string[]) {
    this.compared = symbols
    this.rivals.set(symbols.filter((s) => s !== this.market.symbol), this.market.timeframe)
  }

  /** What lies below the candles. */
  setBackdrop(paint: ((ctx: Context, area: Area, view: TimeView) => void) | null) {
    this.backdrop = paint
    this.repaint()
  }

  /** The clock of the time axis. Candles of a day and more keep the server's date. */
  setClock(clock: Clock) {
    this.clock = clock
    this.repaint()
  }

  private shownTime = (time: number) => (stepOf(this.market.timeframe) < 86_400_000 ? this.clock(time) : time)

  /** Shows how long the newest candle goes on, from the server's time in milliseconds. null hides it. */
  setNow(time: number | null) {
    const last = this.bars.length - 1
    const left = time === null || last < 0 ? '' : countdown(endOf(this.market.timeframe, this.bars.time(last)) - time)
    if (left === this.left) return
    this.left = left
    this.repaint()
  }

  /** Marks a time that the pointer shows in another chart. */
  setGhost(time: number | null) {
    if (time === this.ghost) return
    this.ghost = time
    this.repaint(true)
  }

  showNewest() {
    this.view.offset = 6
    this.repaint()
  }

  /**
   * Scrolls and zooms to a period, in Unix milliseconds on the server's clock.
   * Loads older candles first if it has to. Returns whether all of the period
   * is in view: not if the server has no candles that old, if it is too long
   * for the window, or if another call or market came in between.
   */
  async showRange(from: number, to: number): Promise<boolean> {
    if (!(from <= to)) throw new RangeError('from is after to')
    const call = ++this.ranges
    const { turn } = this
    // More candles than fit would only cost time.
    const enough = () => this.bars.length > 0 && (this.bars.time(0) <= from || (this.view.source !== null && this.bars.length >= mostBehind) || this.view.indexOf(to) >= this.width / minSpacing)
    if (!(await this.fetchUntil(enough, call, turn))) return false
    const { view } = this
    if (this.bars.length === 0 || view.width === 0) return false
    const [first, last] = [view.indexOf(from), view.indexOf(to)]
    view.spacing = Math.min(maxSpacing, Math.max(minSpacing, view.width / (last - first + 1)))
    // Half a candle on each side. What is left over goes to both.
    const spare = Math.max(0, view.width / view.spacing - (last - first + 1)) / 2
    view.offset = last - (view.bars.length - 1) + 0.5 + spare
    this.main.auto = true
    view.clamp()
    this.repaint()
    return this.bars.time(0) <= from && view.x(first) >= 0 && view.x(last) <= view.width
  }

  /** Loads older candles until there are enough. Returns false if something else came in between. */
  private async fetchUntil(enough: () => boolean, call: number, turn: number): Promise<boolean> {
    while (!enough()) {
      const before = this.bars.length
      if (!this.loading) this.loadOlder(5000)
      if (!this.loading) break
      await this.work
      if (call !== this.ranges || turn !== this.turn) return false
      if (this.bars.length === before || this.bars.length > most) break
    }
    this.flush()
    return true
  }

  /** Shows what happened from a time until now, or the newest `count` candles if there are more since. */
  async showSince(from: (newest: number) => number, count = Infinity): Promise<void> {
    const { turn } = this
    if (this.bars.length === 0) await this.work
    if (turn !== this.turn || this.bars.length === 0) return
    const newest = this.bars.time(this.bars.length - 1)
    await this.showRange(from(newest), newest)
    if (turn !== this.turn) return
    const last = this.bars.length - 1
    const first = Math.max(0, last + 1 - count, this.bars.find(from(newest)))
    const room = Math.ceil((last - first) * 0.04) + 1
    await this.showRange(this.bars.time(first), timeAt(this.bars, this.market.timeframe, last + room))
  }

  /** Brings a time to the middle. Returns false if the candles do not go back so far. */
  async showTime(time: number): Promise<boolean> {
    const call = ++this.ranges
    const { turn, view } = this
    const ready = await this.fetchUntil(() => this.bars.length > 0 && (this.bars.time(0) <= time || (view.source !== null && this.bars.length >= mostBehind)), call, turn)
    if (!ready || this.bars.length === 0) return false
    view.offset = view.indexOf(time) - (view.bars.length - 1) + view.width / view.spacing / 2
    this.main.auto = true
    view.clamp()
    this.repaint()
    return this.bars.time(0) <= time
  }

  /**
   * The chart with its legends and without the crosshair. `head` goes above
   * it. null if it has no size.
   */
  picture(head = ''): HTMLCanvasElement | null {
    if (this.width === 0 || this.height === 0) return null
    this.flush()
    const above = head ? 30 : 0
    const out = document.createElement('canvas')
    out.width = this.base.width
    out.height = this.base.height + Math.round(above * this.ratio)
    const ctx = out.getContext('2d')!
    ctx.fillStyle = theme.background
    ctx.fillRect(0, 0, out.width, out.height)
    ctx.drawImage(this.base, 0, Math.round(above * this.ratio))
    ctx.setTransform(this.ratio, 0, 0, this.ratio, 0, 0)
    ctx.textBaseline = 'middle'
    if (head) {
      ctx.font = fontOf(13, true)
      ctx.fillStyle = theme.bright
      ctx.fillText(head, 12, above / 2)
    }
    ctx.font = fontOf(12)
    for (const [area, legend] of this.legends) {
      const rows = [...(area === this.main ? this.rivals.words().map((w) => [w]) : []), ...legend.words()]
      rows.forEach((words, i) => {
        let x = 12
        for (const { text, color } of words) {
          ctx.fillStyle = color ?? theme.bright
          ctx.fillText(text, x, above + area.top + 15 + i * 22)
          x += ctx.measureText(text).width + 8
        }
      })
    }
    return out
  }

  /** The same as a PNG in a data URL. Empty if it has no size. */
  image(): string {
    return this.picture()?.toDataURL('image/png') ?? ''
  }

  /** The page it is in, for what opens over it. */
  get page(): HTMLElement {
    return this.root.ownerDocument.body
  }

  /** What a study drew last. */
  contentOf(id: string): StudyContent | null {
    return this.studies.get(id)?.content ?? null
  }

  // Studies and lines

  addStudy(options: StudyOptions): Study {
    if (this.studies.has(options.id)) throw new Error(`study ${options.id} exists`)
    const state: StudyState = { options: { ...options }, content: null, visible: true, status: { kind: 'computing' } }
    this.studies.set(options.id, state)
    let area = this.main
    if (options.area === 'own') this.areas.push((area = new Area(options.id, options.weight === undefined ? 1 : options.weight * this.main.weight)))
    this.legendOf(area).add(state)
    this.repaint()
    const gone = () => this.studies.get(options.id) !== state
    return {
      id: options.id,
      draw: (content) => {
        state.content = content
        this.repaint()
      },
      setStatus: (status) => {
        state.status = status
        this.repaint()
      },
      setTitle: (title) => {
        state.options.title = title
        this.repaint()
      },
      setVisible: (visible) => {
        state.visible = visible
        this.repaint()
      },
      remove: () => {
        if (gone()) return
        this.studies.delete(options.id)
        this.legends.get(area)?.remove(options.id)
        if (area !== this.main) {
          this.areas = this.areas.filter((a) => a !== area)
          this.legends.get(area)?.element.remove()
          this.legends.delete(area)
        }
        this.repaint()
      },
    }
  }

  addLine(options: LineOptions): Line {
    return this.lines.add(options)
  }

  private legendOf(area: Area): Legend {
    let legend = this.legends.get(area)
    if (!legend) {
      legend = new Legend((s) => {
        s.visible = !s.visible
        s.options.onVisible?.(s.visible)
        this.repaint()
      })
      this.legends.set(area, legend)
      this.root.append(legend.element)
    }
    return legend
  }

  // Drawing

  private repaint(overOnly = false) {
    this.stale.over = true
    if (!overOnly) this.stale.base = true
    this.frame ||= this.window.requestAnimationFrame(() => this.flush())
  }

  /** Draws at once what waits for the next frame. In a hidden window there is none. */
  private flush() {
    this.window.cancelAnimationFrame(this.frame)
    this.frame = 0
    if (this.width === 0 || this.height === 0) return
    if (this.ratio !== this.window.devicePixelRatio) this.resize()
    screen.ratio = this.ratio
    if (this.stale.base) this.paint()
    if (this.stale.over) this.paintOver()
    this.stale = { base: false, over: false }
  }

  private resize() {
    const { clientWidth, clientHeight } = this.root
    this.width = clientWidth
    this.height = clientHeight
    this.ratio = this.window.devicePixelRatio
    for (const canvas of [this.base, this.top]) {
      canvas.width = Math.round(clientWidth * this.ratio)
      canvas.height = Math.round(clientHeight * this.ratio)
    }
    this.repaint()
  }

  private arrange() {
    const height = Math.max(0, this.height - axisHeight)
    const all = this.areas.reduce((sum, a) => sum + a.weight, 0)
    let top = 0
    this.areas.forEach((a, i) => {
      a.top = top
      a.height = i === this.areas.length - 1 ? height - top : Math.round((a.weight / all) * height)
      top += a.height
    })
  }

  /** All bars have the same volume if they go by it, and a footprint tells it itself. */
  private get showsVolume(): boolean {
    const { style } = this.view.look
    return this.volume > 0 && !isByVolume(style) && !(this.flow && isFlow(style))
  }

  private scale(area: Area) {
    if (area.auto) {
      let [low, high] = [Infinity, -Infinity]
      if (area === this.main) {
        const [from, to] = this.view.visible()
        const { bars, look } = this.view
        const closes = look.style === 'line' || look.style === 'area' || look.style === 'baseline'
        for (let i = from; i <= to; i++) {
          low = Math.min(low, closes ? bars.close(i) : bars.low(i))
          high = Math.max(high, closes ? bars.close(i) : bars.high(i))
        }
      }
      if (area === this.main && !this.rivals.empty) {
        const [l, h] = this.rivals.range(this.view)
        low = Math.min(low, l)
        high = Math.max(high, h)
      }
      for (const s of this.shown) {
        const [l, h] = studyRange(s, area, this.view)
        low = Math.min(low, l)
        high = Math.max(high, h)
      }
      // Below the candles is the volume, or what stands below a footprint.
      const { foot } = this.view
      const noted = this.noted(area)
      // The line of text in it stays free.
      const text = Math.min(0.5, 34 / Math.max(1, area.height))
      area.fit(low, high, area !== this.main ? 0.08 : foot > 0 ? foot / Math.max(1, area.height) + 0.04 : this.showsVolume ? this.volume + 0.04 : 0.08, noted ? (text * 1.08) / (1 - text) : undefined)
    }
    const own = area.study === null ? null : this.studies.get(area.study)
    area.digits = own ? (own.options.precision ?? digitsFor(area.max - area.min)) : this.market.digits
  }

  private paint() {
    const { ctx, view } = this
    ctx.setTransform(this.ratio, 0, 0, this.ratio, 0, 0)
    this.arrange()
    view.width = Math.max(1, this.width - this.axisWidth)
    view.clamp()
    view.foot = showsPrints(this.flow, view) ? footHeight : 0
    const letters = showsProfile(this.flow, view, stepOf(this.market.timeframe))
    // Lines and zones over the letters would make both unreadable. Studies with an area of their own stay.
    this.shown = this.placed().filter((x) => !letters || x.options.area === 'own')
    this.areas.forEach((a) => this.scale(a))
    const wanted = this.measureAxis()
    if (wanted !== this.axisWidth) {
      this.axisWidth = wanted
      view.width = Math.max(1, this.width - wanted)
      view.clamp()
      this.areas.forEach((a) => this.scale(a))
    }
    ctx.fillStyle = theme.background
    ctx.fillRect(0, 0, this.width, this.height)
    if (this.bars.length === 0) {
      this.tips = []
      this.updateLegends()
      return
    }
    const [from, to] = view.range()
    const { flow } = this
    const days = showsProfile(flow, view, stepOf(this.market.timeframe)) ? flow.days : null
    const marks = days
      ? days.map((d) => ({ index: view.indexOf(d.from) - 0.5 + profileLeft / view.spacing, text: shortDay(d.from), strong: false, left: true }))
      : timeMarks((i) => this.shownTime(view.time(i)), this.market.timeframe, from, to, view.spacing, 74)
    this.tips = []
    for (const area of this.areas) this.paintArea(area, marks.map((m) => view.x(m.index) - (days ? profileLeft : 0)))
    this.paintTimeAxis(marks)
    this.updateLegends()
    this.toNewest.hidden = view.offset > -3
    this.toNewest.style.right = `${this.axisWidth + 12}px`
    if (!this.rivals.empty) this.rivals.reach(view.time(Math.max(0, from)))
    if (from < 300 && view.look.style !== 'ticks' && (!view.source || this.bars.length < mostBehind)) {
      // Older candles would show nothing as long as their minutes are missing.
      if (this.minutes && this.bars.length > 0 && this.minutes.bars.length > 0 && this.minutes.bars.time(0) > this.bars.time(0)) void this.loadMinutes()
      else this.loadOlder()
    }
  }

  private paintArea(area: Area, columns: number[]) {
    const { ctx, view } = this
    ctx.save()
    ctx.beginPath()
    ctx.rect(0, area.top, view.width, area.height)
    ctx.clip()
    ctx.strokeStyle = theme.grid
    ctx.lineWidth = 1 / this.ratio
    ctx.beginPath()
    const prices = this.priceMarks(area)
    for (const p of prices) {
      ctx.moveTo(0, crisp(area.y(p)))
      ctx.lineTo(view.width, crisp(area.y(p)))
    }
    for (const x of columns) {
      ctx.moveTo(crisp(x), area.top)
      ctx.lineTo(crisp(x), area.top + area.height)
    }
    ctx.stroke()

    const painters = this.shown.filter((s) => s.visible && s.content)
      .map((s) => new StudyPainter(ctx, s, s.content!, area, view, this.tips, this.clockText))
    painters.forEach((p) => p.behind())
    if (area === this.main) {
      const { flow } = this
      this.backdrop?.(ctx, area, view)
      if (this.showsVolume) paintVolume(ctx, area, view, this.volume)
      if (showsPrints(flow, view)) paintPrints(ctx, area, view, flow, candleColors(this.shown, view))
      else if (showsProfile(flow, view, stepOf(this.market.timeframe))) paintProfile(ctx, area, view, flow.days, t.look.legend)
      else paintPrices(ctx, area, view, candleColors(this.shown, view))
      this.rivals.paint(ctx, area, view)
      this.paintQuote()
    }
    painters.forEach((p) => p.over())
    if (area === this.main && showsPrints(this.flow, view)) paintFoot(ctx, area, view, this.flow, t.look.ticks)
    for (const layer of this.layers) layer.paint(ctx, area, view)
    ctx.restore()
    this.paintPriceAxis(area, prices)
  }

  /** The price of the newest candle, and the current bid and ask. */
  private priceLabels(): { price: number; color: string; line: string | null }[] {
    const last = this.bars.length - 1
    if (last < 0) return []
    const color = this.bars.close(last) >= this.bars.open(last) ? theme.up : theme.down
    const out: { price: number; color: string; line: string | null }[] = []
    // Candles are made of bids, so the bid is the line of the price itself.
    if (this.quote?.ask) out.push({ price: this.quote.ask, color: theme.label, line: theme.down })
    out.push({ price: this.quote?.bid || this.bars.close(last), color, line: color })
    return out
  }

  private paintQuote() {
    const { ctx } = this
    ctx.lineWidth = 1 / this.ratio
    ctx.setLineDash([2, 3])
    for (const { price, line } of this.priceLabels()) {
      const y = crisp(this.main.y(price))
      ctx.strokeStyle = line!
      ctx.beginPath()
      ctx.moveTo(0, y)
      ctx.lineTo(this.view.width, y)
      ctx.stroke()
    }
    ctx.setLineDash([])
  }

  /** The first candle in view, which counts as 0 %. */
  private start(): number {
    const { real, source } = this.view
    const [from] = this.view.visible()
    const i = Math.min(real.length - 1, source ? (source[from] ?? 0) : from)
    return i < 0 ? NaN : real.close(i)
  }

  /** Whether a line of text has its own place at the top. */
  private noted = (area: Area) => area.study !== null && this.studies.get(area.study)?.options.note !== undefined

  private priceMarks(area: Area): number[] {
    if (this.noted(area)) {
      const seen = (p: number) => area.y(p) > area.top + 30 && area.y(p) < area.top + area.height - 8
      return priceMarks(area.min, area.max, area.height / 30, null).filter(seen)
    }
    const count = area.height / 44
    if (area !== this.main) return priceMarks(area.min, area.max, count, null)
    const { digits } = this.market
    const { scale } = this.view.look
    if (scale === 'log' && area.min > 0) return logMarks(area.price, area.top, area.height, 44, digits)
    const start = this.start()
    if (scale !== 'percent' || !(start > 0)) return priceMarks(area.min, area.max, count, digits)
    return priceMarks((area.min / start - 1) * 100, (area.max / start - 1) * 100, count, 2).map((p) => start * (1 + p / 100))
  }

  /** A price as the scale names it. Orders and quotes always show the price itself. */
  private named(area: Area, price: number): string {
    const start = area === this.main && this.view.look.scale === 'percent' ? this.start() : NaN
    const own = area.study === null ? undefined : this.studies.get(area.study)?.options.format
    if (own) return own(price, true)
    if (!(start > 0)) return format(price, area.digits)
    return percent((price / start - 1) * 100)
  }

  private measureAxis(): number {
    this.ctx.font = fontOf(11)
    const widest = Math.max(0, ...this.areas.flatMap((a) => [a.min, a.max].flatMap((p) => [format(p, a.digits), this.named(a, p)].map((text) => this.ctx.measureText(text).width))))
    // Only grow at once. Shrinking by a digit would make the chart jump.
    const wanted = Math.max(50, Math.ceil(widest / 8) * 8 + 16)
    return wanted > this.axisWidth || wanted < this.axisWidth - 12 ? wanted : this.axisWidth
  }

  private paintPriceAxis(area: Area, prices: number[]) {
    const { ctx } = this
    const x = this.view.width
    const bottom = area.top + area.height
    ctx.strokeStyle = theme.line
    ctx.lineWidth = 1 / this.ratio
    ctx.beginPath()
    ctx.moveTo(crisp(x), area.top)
    ctx.lineTo(crisp(x), bottom)
    ctx.moveTo(0, crisp(bottom))
    ctx.lineTo(this.width, crisp(bottom))
    ctx.stroke()
    ctx.save()
    ctx.beginPath()
    ctx.rect(x, area.top, this.axisWidth, area.height)
    ctx.clip()
    ctx.font = fontOf(11)
    ctx.fillStyle = theme.text
    ctx.textAlign = 'left'
    ctx.textBaseline = 'middle'
    for (const p of prices) ctx.fillText(this.named(area, p), x + 8, area.y(p))
    const labels: { price: number; color: string; text?: string }[] = this.shown.flatMap((s) => axisValues(s, area).map((v) => ({ price: v.value, color: v.color })))
    if (area === this.main) labels.push(...this.rivals.values(this.view, this.hovered >= 0 ? this.hovered : null))
    if (area === this.main) labels.push(...(this.drawings?.values() ?? []), ...this.lines.values(), ...this.priceLabels())
    const seen = labels.map((l) => ({ ...l, y: area.y(l.price) })).filter((l) => l.y >= area.top && l.y <= bottom)
    const last = labels.at(-1)
    // Only the price itself, which can be out of view.
    const newest = area === this.main && this.left && seen.at(-1)?.price === last?.price ? seen.at(-1) : undefined
    // Right below the price, or above it at the bottom.
    if (newest) seen.splice(-1, 0, { ...newest, y: newest.y + (newest.y < bottom - 27 ? 0.01 : -0.01), text: this.left })
    // The last label keeps its place, as it shows the price itself.
    const heights = spread(seen.map((l) => l.y), 18, area.top + 9, bottom - 9)
    seen.forEach((l, i) => axisLabel(ctx, x, heights[i]!, this.axisWidth, l.text ?? (area === this.main ? format(l.price, area.digits) : this.named(area, l.price)), l.color))
    ctx.restore()
  }

  private paintTimeAxis(marks: { index: number; text: string; strong: boolean; left?: boolean }[]) {
    const { ctx } = this
    ctx.textBaseline = 'middle'
    const y = this.height - axisHeight / 2
    for (const m of marks) {
      const x = this.view.x(m.index)
      if (x < 10 || x > this.view.width - 10) continue
      ctx.textAlign = m.left ? 'left' : 'center'
      ctx.font = fontOf(11, m.strong)
      ctx.fillStyle = m.strong ? theme.bright : theme.text
      ctx.fillText(m.text, x, y)
    }
  }

  private updateLegends() {
    const index = this.hovered >= 0 ? this.hovered : null
    if (!this.rivals.empty && this.bars.length > 0) this.rivals.values(this.view, index)
    for (const [area, legend] of this.legends) legend.update(this.shown, this.view, area, index)
  }

  /** The crosshair with its labels. */
  private paintOver() {
    const { over, view } = this
    over.setTransform(this.ratio, 0, 0, this.ratio, 0, 0)
    over.clearRect(0, 0, this.width, this.height)
    const p = this.pointer
    const area = p && this.areaAt(p.y)
    if (!p && this.ghost !== null && this.bars.length > 0) this.paintGhost(this.ghost)
    if (!p || !area || p.x > view.width || this.bars.length === 0) return this.hover(null)
    const index = Math.round(view.index(p.x))
    const x = crisp(view.x(index))
    over.strokeStyle = theme.crosshair
    over.lineWidth = 1 / this.ratio
    over.setLineDash([4, 4])
    // It would strike through the text of a line that is used right now.
    const quiet = this.lines.used({ ...p, area })
    over.beginPath()
    if (!quiet) {
      over.moveTo(x, 0)
      over.lineTo(x, this.height - axisHeight)
      over.moveTo(0, crisp(p.y))
      over.lineTo(view.width, crisp(p.y))
    }
    over.stroke()
    over.setLineDash([])
    if (this.showsPlus(p, area)) this.paintPlus(p.y)
    over.font = fontOf(11)
    if (!quiet) axisLabel(over, view.width, p.y, this.axisWidth, this.named(area, area.price(p.y)), theme.label)
    const text = fullTime(this.shownTime(view.time(index)), this.market.timeframe)
    const width = over.measureText(text).width + 14
    const left = Math.min(view.width - width, Math.max(0, x - width / 2))
    over.fillStyle = theme.label
    over.fillRect(left, this.height - axisHeight + 1, width, axisHeight - 3)
    over.fillStyle = theme.bright
    over.textAlign = 'center'
    over.fillText(text, left + width / 2, this.height - axisHeight / 2)
    this.hover(index >= 0 && index < view.bars.length ? index : null, area === this.main ? area.price(p.y) : NaN)
  }

  /** Whether the "+" is there, and the pointer can reach it. */
  private showsPlus = (p: { x: number; y: number }, area: Area) =>
    area === this.main && p.x <= this.view.width && !this.dragging && !this.drawings?.tools.kind && this.heard('plus')

  private paintPlus(y: number) {
    const { over, view } = this
    const x = view.width - plusWidth / 2
    over.fillStyle = theme.label
    over.beginPath()
    over.roundRect(view.width - plusWidth, y - 9, plusWidth, 18, [3, 0, 0, 3])
    over.fill()
    over.strokeStyle = theme.bright
    over.lineWidth = 1.5
    over.beginPath()
    over.moveTo(x - 4, y)
    over.lineTo(x + 4, y)
    over.moveTo(x, y - 4)
    over.lineTo(x, y + 4)
    over.stroke()
  }

  private paintGhost(time: number) {
    const { over, view } = this
    const x = crisp(view.x(view.indexOf(time)))
    if (x > view.width) return
    over.strokeStyle = theme.crosshair
    over.lineWidth = 1 / this.ratio
    over.setLineDash([2, 4])
    over.beginPath()
    over.moveTo(x, 0)
    over.lineTo(x, this.height - axisHeight)
    over.stroke()
    over.setLineDash([])
  }

  /** The time of day of a candle, in the zone of the axis. */
  clockText = (time: number) => new Date(this.shownTime(time)).toISOString().slice(11, 16)

  private hover(index: number | null, price = NaN) {
    const next = index ?? -1
    if (next === this.hovered && next === -1) return
    const moved = next !== this.hovered
    this.hovered = next
    if (moved) this.updateLegends()
    const at = index === null ? -1 : (this.view.source?.[index] ?? index)
    this.emit('hover', at < 0 || at >= this.bars.length ? null : { index: at, time: this.bars.time(at), price })
  }

  // Pointer, wheel and keys

  private areaAt = (y: number): Area | null => this.areas.find((a) => y >= a.top && y < a.top + a.height) ?? null

  private listen() {
    const { signal } = this.abort
    const el = this.top
    const at = (e: MouseEvent) => {
      const r = el.getBoundingClientRect()
      return { x: e.clientX - r.left, y: e.clientY - r.top }
    }
    const touches = new Map<number, { x: number; y: number }>()
    let held: { grip: Grip; id: number; x: number; y: number; moved: boolean; area: Area; last: Point; touch: boolean } | null = null
    const cancel = () => {
      const { grip } = held ?? {}
      held = null
      this.dragging = false
      grip?.cancel?.()
      this.repaint(true)
    }
    this.release = cancel

    el.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return
      const p = at(e)
      touches.set(e.pointerId, p)
      el.setPointerCapture(e.pointerId)
      if (touches.size > 1) return cancel()
      this.pointer = p
      const area = this.areaAt(p.y) ?? this.main
      const touch = e.pointerType === 'touch'
      held = { grip: this.gripAt(p, touch), id: e.pointerId, ...p, moved: false, area, last: { ...p, area }, touch }
    }, { signal })

    el.addEventListener('pointermove', (e) => {
      const p = at(e)
      const before = touches.get(e.pointerId)
      if (before && touches.size === 2) {
        const [, other] = [...touches].find(([id]) => id !== e.pointerId)!
        const apart = (a: { x: number }) => Math.max(20, Math.abs(a.x - other.x))
        this.view.zoom(apart(p) / apart(before), (p.x + other.x) / 2)
        this.view.pan((p.x - before.x) / 2)
        touches.set(e.pointerId, p)
        return this.repaint()
      }
      if (before) touches.set(e.pointerId, p)
      this.pointer = p
      if (held?.id === e.pointerId) {
        if (!held.moved && Math.hypot(p.x - held.x, p.y - held.y) < (held.touch ? 8 : 4)) return
        if (!held.moved && held.grip.moving) el.style.cursor = held.grip.moving
        held.moved = this.dragging = true
        this.tip.hidden = true
        held.last = { ...p, area: held.area, shift: e.shiftKey }
        held.grip.move?.(held.last)
      } else {
        const area = p.x <= this.view.width ? this.areaAt(p.y) : null
        this.drawings?.hover(area && { ...p, area }, this.view)
        el.style.cursor = this.gripAt(p).cursor
        this.showTip(p)
      }
      this.repaint(true)
    }, { signal })

    const up = (e: PointerEvent) => {
      touches.delete(e.pointerId)
      if (held?.id !== e.pointerId) return
      if (e.type === 'pointercancel') return cancel()
      const { grip, moved } = held
      held = null
      this.dragging = false
      grip.end?.(moved)
      if (e.pointerType !== 'touch') el.style.cursor = this.gripAt(at(e)).cursor
      this.repaint(true)
    }
    el.addEventListener('pointerup', up, { signal })
    el.addEventListener('pointercancel', up, { signal })
    el.addEventListener('pointerleave', () => {
      if (held) return
      this.pointer = null
      this.drawings?.hover(null, this.view)
      this.tip.hidden = true
      this.repaint(true)
    }, { signal })

    // On the window, as the focus can be elsewhere while the button is down.
    this.window.addEventListener('keydown', (e) => {
      if (!held || e.key !== 'Escape') return
      e.preventDefault()
      e.stopPropagation()
      cancel()
      el.style.cursor = ''
    }, { signal, capture: true })
    const shift = (e: KeyboardEvent) => {
      if (e.key !== 'Shift' || !held?.moved) return
      held.last = { ...held.last, shift: e.type === 'keydown' }
      held.grip.move?.(held.last)
    }
    this.window.addEventListener('keydown', shift, { signal })
    this.window.addEventListener('keyup', shift, { signal })

    el.addEventListener('contextmenu', (e) => {
      const p = at(e)
      if (!this.heard('menu') || p.x > this.view.width || this.areaAt(p.y) !== this.main || this.bars.length === 0) return
      e.preventDefault()
      const touch = held?.touch ?? false
      // Not in the middle of a drag with the mouse.
      if (held && !touch) return
      if (held) cancel()
      this.emit('menu', this.place(p, touch))
    }, { signal })

    el.addEventListener('dblclick', (e) => {
      const p = at(e)
      const area = this.areaAt(p.y)
      if (p.x > this.view.width && area) area.auto = true
      else if (!area) this.resetTime()
      this.repaint()
    }, { signal })

    el.addEventListener('wheel', (e) => {
      e.preventDefault()
      const unit = e.deltaMode === 1 ? 32 : e.deltaMode === 2 ? 400 : 1
      const [dx, dy] = [e.deltaX * unit, e.deltaY * unit]
      if (e.shiftKey || Math.abs(dx) > Math.abs(dy)) this.view.pan(-(dx || dy))
      else this.view.zoom(Math.exp(-Math.max(-120, Math.min(120, dy)) * 0.0016), Math.min(at(e).x, this.view.width))
      this.repaint()
    }, { signal, passive: false })

    el.addEventListener('keydown', (e) => {
      if (this.drawings?.key(e)) return e.preventDefault()
      if (e.ctrlKey || e.metaKey || e.altKey) return
      const far = e.shiftKey ? 200 : 40
      const middle = this.view.width / 2
      if (e.key === 'ArrowLeft') this.view.pan(far)
      else if (e.key === 'ArrowRight') this.view.pan(-far)
      else if (e.key === '+' || e.key === 'ArrowUp') this.view.zoom(1.15, middle)
      else if (e.key === '-' || e.key === 'ArrowDown') this.view.zoom(1 / 1.15, middle)
      else if (e.key === 'End') this.showNewest()
      else return
      e.preventDefault()
      this.repaint()
    }, { signal })
  }

  /** What a press at this place does. */
  private gripAt(p: { x: number; y: number }, touch = false): Grip {
    const grip = this.gripBelow(p, touch)
    const { width } = this.view
    const area = this.areaAt(p.y)
    if (area && p.x <= width && this.bars.length > 0 && this.heard('pick')) {
      return { ...grip, cursor: 'pointer', end: (moved) => (moved ? grip.end?.(true) : this.emit('pick', this.place(p))) }
    }
    const hot = this.heard('area') && !this.dragging && grip.cursor === 'crosshair' && !this.drawings?.tools.kind ? this.hotAt(p, area) : null
    if (hot) return { ...grip, cursor: 'pointer', end: (moved) => (moved ? grip.end?.(true) : this.emit('area', { ...this.place(p), ...hot })) }
    // A finger never sees the "+". Dragging there still does what it always does.
    if (touch || !area || p.x < width - plusWidth || this.bars.length === 0 || !this.showsPlus(p, area)) return grip
    return { ...grip, cursor: 'pointer', end: (moved) => (moved ? grip.end?.(true) : this.emit('plus', this.place(p))) }
  }

  /** The area of a study below the pointer, the one drawn last. */
  private hotAt(p: { x: number; y: number }, area: Area | null): { study: string; id: string } | null {
    if (area !== this.main || p.x >= this.view.width - plusWidth) return null
    for (const s of this.shown.toReversed()) {
      if (!s.visible || !s.content?.areas?.length) continue
      const start = this.view.indexOf(s.content.start)
      const found = s.content.areas.findLast((a) => {
        const ys = [area.y(a.top), area.y(a.bottom)]
        return p.x >= this.view.x(a.left + start) && p.x <= this.view.x(a.right + start) && p.y >= Math.min(...ys) && p.y <= Math.max(...ys)
      })
      if (found) return { study: s.options.id, id: found.id }
    }
    return null
  }

  private ringBelow(p: { x: number; y: number }, area: Area, touch: boolean): Grip | null {
    const { view } = this
    const s = this.shown.findLast((x) => {
      const at = x.visible && x.content?.ring && ringAt(x.content.ring, view, area)
      return at && Math.hypot(at.x - p.x, at.y - p.y) <= (touch ? 20 : 10)
    })
    if (!s) return null
    const drop = () => {
      const time = s.dragged
      s.dragged = undefined
      this.repaint()
      return time
    }
    return {
      cursor: 'grab', moving: 'grabbing',
      move: ({ x }) => {
        const { bars } = view
        s.dragged = bars.time(Math.max(0, Math.min(bars.length - 1, Math.round(view.index(x)))))
        this.repaint()
      },
      end: () => {
        const time = drop()
        if (time !== undefined) this.emit('ring', { study: s.options.id, time })
      },
      cancel: drop,
    }
  }

  private gripBelow(p: { x: number; y: number }, touch: boolean): Grip {
    const { view } = this
    let [x, y] = [p.x, p.y]
    const step = (to: Point) => {
      const by = { x: to.x - x, y: to.y - y }
      ;[x, y] = [to.x, to.y]
      return by
    }
    const lower = this.areas.findIndex((a, i) => i > 0 && Math.abs(p.y - a.top) <= 4)
    if (lower > 0) {
      const [a, b] = [this.areas[lower - 1]!, this.areas[lower]!]
      const both = { height: a.height + b.height, weight: a.weight + b.weight, first: a.height }
      return {
        cursor: 'ns-resize',
        move: (to) => {
          const first = Math.min(both.height - least, Math.max(least, both.first + to.y - p.y))
          a.weight = (first / both.height) * both.weight
          b.weight = both.weight - a.weight
          this.repaint()
        },
      }
    }
    const area = this.areaAt(p.y)
    if (!area) {
      return {
        cursor: 'ew-resize',
        move: (to) => {
          view.zoom(Math.exp(-step(to).x * 0.005), view.width)
          this.repaint()
        },
      }
    }
    if (p.x > view.width) {
      return {
        cursor: 'ns-resize',
        move: (to) => {
          area.stretch(Math.exp(step(to).y * 0.005))
          this.repaint()
        },
      }
    }
    // With a drawing tool in hand nobody wants to move an order.
    const layers = this.drawings?.tools.kind ? [this.drawings] : this.layers
    for (let i = layers.length - 1; i >= 0; i--) {
      const grip = layers[i]!.grip({ ...p, area, touch }, view)
      if (grip) return grip
    }
    const ring = this.heard('ring') && !this.drawings?.tools.kind ? this.ringBelow(p, area, touch) : null
    if (ring) return ring
    return {
      cursor: 'crosshair',
      move: (to) => {
        const by = step(to)
        view.pan(by.x)
        if (!area.auto) area.shift(by.y)
        this.repaint()
      },
    }
  }

  private showTip(p: { x: number; y: number }) {
    const found = this.tips.findLast(({ rect: r }) => p.x >= r.x && p.x <= r.x + r.width && p.y >= r.y && p.y <= r.y + r.height)
    this.tip.hidden = !found
    if (!found) return
    this.tip.textContent = found.text
    this.tip.style.left = `${Math.min(p.x + 14, this.width - 200)}px`
    this.tip.style.top = `${p.y + 14}px`
  }
}

/** Such as 04:31, 1:59:07 or 2 T 03 h. Empty when nothing is left. */
export function countdown(left: number): string {
  if (!(left > 0)) return ''
  const seconds = Math.floor(left / 1000)
  const two = (n: number) => String(Math.floor(n)).padStart(2, '0')
  if (seconds >= 86_400) return t.chart.daysLeft(Math.floor(seconds / 86_400), two((seconds % 86_400) / 3600))
  const rest = `${two((seconds % 3600) / 60)}:${two(seconds % 60)}`
  return seconds >= 3600 ? `${Math.floor(seconds / 3600)}:${rest}` : rest
}

function axisLabel(ctx: Context, x: number, y: number, width: number, text: string, color: string) {
  ctx.fillStyle = color
  ctx.fillRect(x + 1, y - 9, width - 2, 18)
  ctx.fillStyle = readable(color)
  ctx.textAlign = 'left'
  ctx.textBaseline = 'middle'
  ctx.fillText(text, x + 8, y + 0.5)
}
