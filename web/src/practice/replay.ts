import { api, type Bar, type Quote } from '../api'
import type { Timeframe } from '../core/feed'
import { type Candles, type Frame, serverFrame } from '../core/frames'
import type { OrderResult, Portfolio } from '../core/trade'
import { Cell, live } from '../live'
import { Book, fresh, type Saved } from './book'
import { end, type Fetch, order, Tape } from './tape'
import { type DayTicks, Ticks, type Recorder } from './ticks'
import { type Stage, type Venue, venue } from './venue'

// Bar replay: one clock for all charts, a price for every symbol at that
// moment, and an account that trades with it. Going back takes the account
// back too. Times are in seconds on the server's clock.

/** 'tick': one tick of the symbol in the active chart. */
export type Pace = Timeframe | 'tick'

/** A price at a moment. `ask` only where it was recorded. */
interface Price { bid: number; ask?: number }

export interface ReplayState {
  /** 'choosing': the charts are live and the user picks where to begin. */
  phase: 'off' | 'choosing' | 'loading' | 'on'
  at: number
  playing: boolean
  /** Steps per second. */
  speed: number
  /** How far a step goes. null: the smallest timeframe that is shown. */
  step: Pace | null
  /** What a step really is right now. */
  used: Pace
  /** 'coarser': no candles as small as wanted from that time. 'noTicks': none were recorded there, so candles go on. 'loading': a random moment is searched while another one is shown. */
  note: null | 'loading' | 'coarser' | 'noTicks' | 'present' | 'noData' | 'notNow' | 'failed' | 'unsure'
}

export const speeds = [0.5, 1, 2, 5, 10, 20] as const
const off: ReplayState = { phase: 'off', at: 0, playing: false, speed: 1, step: null, used: 'M15', note: null }
const mostPast = 20_000

interface Follower { symbol: string; timeframe: Timeframe; onBars: (bars: Bar[]) => void }
/** An open chart. `reload(true)`: what it shows is from another time, so it must not stay until the new candles are there. */
export interface Shown { market: { symbol: string; timeframe: Frame; digits?: number }; reload(empty: boolean): void }

export class Replay {
  readonly state = new Cell<ReplayState>(off)
  /** Decides where a candle ends, because every market has its own breaks. */
  active = ''
  private charts = new Set<Shown>()
  private followers = new Set<Follower>()
  private tape!: Tape
  private ticks: Ticks | null
  private login = ''
  private quotes = new Map<string, Cell<Quote | null>>()
  private spreads = new Map<string, number>()
  private book: Book | null = null
  private portfolio = new Cell<Portfolio | null>(null)
  private result = new Cell<OrderResult | null>(null)
  private past: { at: number; saved: Saved }[] = []
  /** Counts jumps, so that what was loaded for an earlier one is dropped. */
  private turn = 0
  private busy = false

  constructor(private venue: Venue, private fetch: Fetch, private present: () => number, recorder: Recorder | null = null) {
    this.ticks = recorder && new Ticks(recorder)
    this.renew()
    this.signedIn()
    live.portfolio.subscribe(() => this.signedIn())
    live.state.subscribe(() => live.state.value?.phase === 'loggedOut' && this.forget())
    // Back to the present, whichever button it was.
    venue.mode.subscribe(() => venue.mode.value !== 'replay' && this.isOn() && this.end())
  }

  private renew() {
    this.ticks?.renew()
    this.tape = new Tape(this.fetch, this.present, this.ticks)
    this.spreads.clear()
  }

  /** Another account can mean another broker, with candles and spreads of its own. */
  private signedIn() {
    const account = live.portfolio.value
    if (!account) return
    const login = `${live.state.value?.server} ${account.accountId}`
    if (this.login && login !== this.login) this.forget()
    this.login = login
  }

  private forget() {
    if (this.isOn()) this.venue.dropPast()
    else if (this.state.value.phase !== 'off') this.leave()
    this.renew()
  }

  /** After an import. */
  moreTicks = () => this.ticks?.renew()

  isOn = () => this.state.value.phase === 'on'
  private put = (part: Partial<ReplayState>) => this.state.set({ ...this.state.value, ...part })

  attach(chart: Shown) {
    this.charts.add(chart)
    return () => void this.charts.delete(chart)
  }

  choose() {
    if (this.state.value.phase === 'off') this.put({ phase: 'choosing', note: null })
  }

  /** Ends it, or gives up choosing. Returns whether that worked. */
  leave(): boolean {
    if (this.isOn()) return this.venue.leavePast()
    this.turn++
    this.busy = false
    this.put({ phase: 'off', playing: false, note: null })
    return true
  }

  private end() {
    this.turn++
    this.busy = false
    this.book = null
    this.past = []
    this.put({ phase: 'off', playing: false, note: null })
    this.quotes.forEach((c) => c.set(null))
    this.portfolio.set(null)
    this.result.set(null)
    this.reload(true)
  }

  private reload(empty = false) {
    this.followers.clear()
    this.charts.forEach((c) => c.reload(empty))
  }

  // The candles for the charts

  readonly source: Candles<Timeframe> = {
    history: (symbol, timeframe, before, count) => this.tape.history(symbol, timeframe, before, count, this.state.value.at),
    follow: (symbol, timeframe, onBars) => {
      const own = { symbol, timeframe, onBars }
      this.followers.add(own)
      // A chart that shows another symbol now needs its price.
      if (!this.quote(symbol).value) void this.price(symbol).catch(() => {})
      return () => void this.followers.delete(own)
    },
  }

  private async price(symbol: string) {
    const { turn } = this
    const { at } = this.state.value
    const price = await this.priceAt(symbol, at)
    if (price && turn === this.turn && at === this.state.value.at && this.isOn()) this.quote(symbol).set(this.quoteOf(symbol, price, at))
  }

  private async priceAt(symbol: string, at: number): Promise<Price | null> {
    const tick = await this.ticks?.last(symbol, at)
    if (tick) return tick
    const bid = await this.tape.price(symbol, at)
    return bid === null ? null : { bid }
  }

  /** What was recorded on the day of the replay. */
  recorded = async (symbol: string): Promise<DayTicks | null> => (await this.ticks?.day(symbol, this.state.value.at)) ?? null

  private quote = (symbol: string) => {
    let cell = this.quotes.get(symbol)
    if (!cell) this.quotes.set(symbol, (cell = new Cell<Quote | null>(null)))
    return cell
  }

  /** Candles are made of bids. How far the ask was away then nobody knows. */
  private spread(symbol: string): number {
    const { spread } = this.venue.choices.value
    const now = live.quote(symbol).value
    if (spread !== null) return spread * 10 ** -this.digits(symbol)
    let own = this.spreads.get(symbol)
    if (own === undefined && now && now.ask >= now.bid && now.bid > 0) this.spreads.set(symbol, (own = now.ask - now.bid))
    return own ?? 0
  }

  private digits = (symbol: string) => live.quote(symbol).value?.digits ?? [...this.charts].find((c) => c.market.symbol === symbol)?.market.digits ?? 5

  /** A spread that the user chose counts more than the one of then. */
  private spreadOf = (symbol: string, known?: number) => (this.venue.choices.value.spread === null && known !== undefined ? known : this.spread(symbol))

  private quoteOf(symbol: string, { bid, ask }: Price, at: number): Quote {
    const digits = this.digits(symbol)
    const away = this.spreadOf(symbol, ask === undefined ? undefined : ask - bid)
    return { symbol, bid, ask: Number((bid + away).toFixed(digits)), digits, serverTime: Math.floor(at), received: Date.now() }
  }

  /** What has to have a price: everything that is shown or traded. */
  private symbols = () => new Set([...[...this.charts].map((c) => c.market.symbol), ...(this.book?.symbols() ?? []), this.lead()].filter(Boolean))
  private lead = () => this.active || [...this.charts][0]?.market.symbol || ''

  private wantedStep(): Timeframe {
    const { step } = this.state.value
    // Where there are no ticks, the smallest candles are closest to them.
    if (step === 'tick') return 'M1'
    const shown = [...this.charts].map((c) => order.indexOf(serverFrame(c.market.timeframe)))
    return step ?? order[Math.min(...shown, order.length - 1)]!
  }

  // Moving through time

  /** Begins at a moment, or jumps there if it is on already. */
  async start(at: number): Promise<void> {
    if (this.isOn()) return this.seek(at)
    // The smallest candles are minutes, so nobody can tell more exactly.
    at = Math.floor(at / 60) * 60
    // What was recorded since the last time.
    this.ticks?.renew()
    const turn = ++this.turn
    this.put({ phase: 'loading', note: null, playing: false })
    const back = (note: ReplayState['note']) => turn === this.turn && this.put({ phase: 'choosing', note })
    try {
      at = Math.min(at, Math.floor(this.present() / 60) * 60)
      const prices = await this.load(at)
      if (turn !== this.turn) return
      const account = live.portfolio.value
      if (!prices.has(this.lead()) || !account) return void back('noData')
      const stage: Stage = { portfolio: this.portfolio, result: this.result, quote: this.quote, book: () => this.book }
      this.result.set(null)
      this.book = this.account(fresh(this.venue.choices.value.start), account.currency, stage)
      this.portfolio.set(this.book.portfolio())
      this.past = []
      const before = this.state.value
      this.put({ phase: 'on', at, used: this.wantedStep() })
      this.tell(prices)
      if (!this.venue.usePast(stage)) {
        this.state.set(before)
        this.book = null
        return void back('notNow')
      }
      this.reload(true)
    } catch {
      back('failed')
    }
  }

  private account(data: Saved, currency: string, stage: Stage): Book {
    const book: Book = new Book(data, currency, this.venue.marketOf(stage, () => this.state.value.at), () => this.venue.choices.value,
      () => this.book === book && this.portfolio.set(book.portfolio()), (r) => this.result.set(r))
    return book
  }

  /** The prices at a moment. */
  private async load(at: number): Promise<Map<string, Price>> {
    const all = await Promise.all([...this.symbols()].map(async (s) => [s, await this.priceAt(s, at)] as const))
    return new Map(all.filter((x): x is [string, Price] => x[1] !== null))
  }

  private tell(prices: Map<string, Price>) {
    const { at } = this.state.value
    for (const [symbol, cell] of this.quotes) if (!prices.has(symbol) && cell.value) cell.set(null)
    for (const [symbol, price] of prices) this.quote(symbol).set(this.quoteOf(symbol, price, at))
  }

  /** Everything the prices did in between, for what is open. Ends with nothing more to wait for. */
  private async way(from: number, to: number) {
    const ways = new Map<string, Awaited<ReturnType<Tape['path']>>>()
    for (;;) {
      // An order can come in meanwhile.
      const missing = this.book?.symbols().find((s) => !ways.has(s))
      if (!missing) return ways
      ways.set(missing, await this.tape.path(missing, from, to))
    }
  }

  private travel(ways: Awaited<ReturnType<Replay['way']>>) {
    const all = [...ways].flatMap(([symbol, path]) => path.steps.map((p) => ({ symbol, ...p }))).sort((a, b) => a.end - b.end)
    for (const p of all) this.book?.feed(p.symbol, p.bar, this.spreadOf(p.symbol, p.spread), p.end)
  }

  private unsure = (ways: Awaited<ReturnType<Replay['way']>>) => ([...ways.values()].every((w) => w.sure) ? null : 'unsure' as const)

  /** That stays until the user has seen it: at 20 steps per second nobody reads it otherwise. */
  private doubt = () => (this.state.value.note === 'unsure' ? 'unsure' as const : null)
  seen = () => this.put({ note: null })

  /** Whether all that is open was looked at. If not, an order came in at the last moment. */
  private covers = (ways: Map<string, unknown>) => this.book?.symbols().every((s) => ways.has(s)) ?? true

  private remember() {
    if (!this.book) return
    this.past.push({ at: this.state.value.at, saved: this.book.saved() })
    if (this.past.length > mostPast) this.past.splice(1, mostPast / 10)
  }

  /** One step on. Returns whether there was one. */
  async forward(): Promise<boolean> {
    if (!this.isOn() || this.busy) return false
    this.busy = true
    const { turn } = this
    const { at } = this.state.value
    try {
      const single = this.state.value.step === 'tick'
      const tick = single ? await this.ticks?.next(this.lead(), at) : null
      const wanted = this.wantedStep()
      let candle = wanted
      let next = tick ? tick.time : await this.tape.next(this.lead(), candle, at)
      while (next === 'none' && candle !== 'MN1') {
        candle = order[order.indexOf(candle) + 1]!
        next = await this.tape.next(this.lead(), candle, at)
      }
      const used: Pace = tick ? 'tick' : candle
      const less = single && !tick ? 'noTicks' : candle === wanted ? null : 'coarser'
      if (turn !== this.turn) return false
      if (next === 'none' || next === null) {
        this.put({ playing: false, note: 'present' })
        return false
      }
      const to = next
      let ways: Awaited<ReturnType<Replay['way']>>
      let prices: Map<string, Price>
      let news: { follower: Follower; bars: Bar[] }[]
      do {
        prices = await this.load(to)
        news = await Promise.all([...this.followers].map(async (follower) => ({ follower, bars: await this.news(follower, at, to) })))
        ways = await this.way(at, to)
        if (turn !== this.turn) return false
      } while (!this.covers(ways))
      this.remember()
      this.travel(ways)
      this.put({ at: to, used, note: this.unsure(ways) ?? this.doubt() ?? less })
      this.tell(prices)
      const seen = new Set(news.map((n) => n.follower))
      for (const { follower, bars } of news) if (bars.length && this.followers.has(follower)) follower.onBars(bars)
      // A chart that opened while this was loading knows nothing of the step.
      for (const f of this.followers) if (!seen.has(f)) void this.news(f, at, to).then((bars) => turn === this.turn && this.followers.has(f) && f.onBars(bars), () => {})
      return true
    } catch {
      if (turn === this.turn) this.put({ playing: false, note: 'failed' })
      return false
    } finally {
      if (turn === this.turn) this.busy = false
    }
  }

  /** The candles of a chart that came or changed between two moments. */
  private async news({ symbol, timeframe }: Follower, from: number, to: number): Promise<Bar[]> {
    // The longest candle is a month.
    const longest = timeframe === 'MN1' ? 32 * 86_400 : timeframe === 'W1' ? 8 * 86_400 : 86_400
    const over = (await this.tape.read(symbol, timeframe, from - longest, to)).filter((b) => end(b, timeframe) > from)
    const running = await this.tape.running(symbol, timeframe, to)
    return running ? [...over, running] : over
  }

  async back() {
    if (!this.isOn()) return
    const { turn } = this
    this.pause()
    const { at, used, step } = this.state.value
    const to = await this.earlier(at, step === 'tick' ? 'tick' : used).catch(() => null)
    if (to !== null && turn === this.turn) await this.seek(to, true)
  }

  private async earlier(at: number, by: Pace): Promise<number | null> {
    if (by !== 'tick') return this.tape.previous(this.lead(), by, at)
    const shown = await this.ticks?.last(this.lead(), at)
    // The moment of the tick before the one that is shown.
    const tick = shown && (await this.ticks!.last(this.lead(), shown.time < at ? at : shown.time - 1e-6))
    return tick ? tick.time : this.tape.previous(this.lead(), 'M1', at)
  }

  /** Jumps to a moment, `exact` if it is one of a tick. What is open goes through everything in between, and going back undoes it. */
  async seek(wanted: number, exact = false) {
    if (!this.isOn() || !this.book) return
    const turn = ++this.turn
    this.busy = true
    const latest = Math.min(wanted, this.present())
    const to = exact ? latest : Math.floor(latest / 60) * 60
    // The end of a random jump, which stays told until the new moment is there.
    this.put({ playing: false, note: this.state.value.note === 'loading' ? 'loading' : null })
    try {
      const { at } = this.state.value
      const before = this.past.findLastIndex((p) => p.at <= to)
      const { currency } = this.book
      const back = to < at ? (this.past[before]?.saved ?? fresh(this.venue.choices.value.start)) : null
      const from = back ? (this.past[before]?.at ?? to) : at
      // What it was then decides which prices matter on the way.
      const own = back ?? this.book.saved()
      const symbols = [...new Set([...own.positions, ...own.orders].map((x) => x.symbol))]
      const ways = new Map(await Promise.all(symbols.map(async (s) => [s, await this.tape.path(s, from, to)] as const)))
      const prices = await this.load(to)
      if (turn !== this.turn || !this.book) return
      if (!prices.has(this.lead())) return this.put({ note: 'noData' })
      // An order that came in while this was loading would skip its prices.
      if (!back && !this.covers(ways)) return void setTimeout(() => turn === this.turn && void this.seek(to, exact))
      if (back) {
        this.past.length = before + 1
        if (this.book.currency === currency) this.book.restore(back)
        this.result.set(null)
      } else this.remember()
      this.travel(ways)
      this.put({ at: to, note: this.unsure(ways) })
      this.tell(prices)
      this.reload()
    } catch {
      if (turn === this.turn) this.put({ note: 'failed' })
    } finally {
      if (turn === this.turn) this.busy = false
    }
  }

  /** Somewhere in the past where the broker has candles as small as wanted, with room before and after. */
  async random() {
    const turn = ++this.turn
    this.busy = false
    // It may have interrupted a start.
    this.put({ playing: false, ...(this.isOn() ? { note: 'loading' } : { note: null, phase: 'loading' }) })
    // Looking for it can take a while.
    const none = (note: ReplayState['note']) => this.put({ note, ...(!this.isOn() && { phase: 'choosing' }) })
    try {
      const days = await this.tape.last(this.lead(), 'D1', this.present(), 1500)
      if (turn !== this.turn) return
      if (days.length < 30) return none('noData')
      const step = this.wantedStep()
      let first = Math.floor(days.length / 20)
      const last = days.length - 20
      for (;;) {
        const i = first + Math.floor(Math.random() * (last - first))
        const at = days[i]!.time + Math.floor(Math.random() * 24) * 3600
        const found = await this.tape.next(this.lead(), step, at)
        if (turn !== this.turn) return
        if (typeof found === 'number') return await this.start(found)
        if (i + 1 >= last) return none('noData')
        // The small ones only begin later.
        first = i + 1
      }
    } catch {
      if (turn === this.turn) none('failed')
    }
  }

  pause = () => this.state.value.playing && this.put({ playing: false })

  play() {
    if (!this.isOn() || this.state.value.playing) return
    this.put({ playing: true, note: this.doubt() })
    void this.run()
  }

  private running = false
  private async run() {
    if (this.running) return
    this.running = true
    while (this.state.value.playing) {
      const began = performance.now()
      const stepped = await this.forward()
      if (!stepped && !this.busy) break
      await new Promise((r) => setTimeout(r, Math.max(0, 1000 / this.state.value.speed - (performance.now() - began))))
    }
    this.running = false
    this.pause()
  }

  setSpeed = (speed: number) => this.put({ speed })
  setStep = (step: Pace | null) => this.put({ step, ...(this.isOn() && { note: this.doubt() }) })
}

export const replay = new Replay(
  venue, async (symbol, timeframe, before, count) => (await api.history(symbol, timeframe, before, count)) ?? [],
  // Until the server's clock is measured, assume the earliest one possible.
  () => Math.floor(Date.now() / 1000) + (live.state.value?.clockOffset ?? -14 * 3600),
  {
    days: (symbol) => api.recordedDays(symbol, 0, Number.MAX_SAFE_INTEGER), ticks: api.recordedTicks,
    importedTimes: (symbol) => api.importedTimes(symbol, 0, Number.MAX_SAFE_INTEGER), importedTicks: api.importedTicks,
  },
)
