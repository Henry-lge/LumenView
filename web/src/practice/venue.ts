import { api, lockTrading, type Quote } from '../api'
import { type Contract, type OrderResult, type Portfolio, setPractice } from '../core/trade'
import { Cell, isStale, live } from '../live'
import type { Prices } from '../trading/rules'
import { watch } from '../watch'
import { Book, type Costs, fresh, readSaved, type Saved } from './book'
import { type Fetch, Tape } from './tape'

// Where orders go and where their prices come from: to the broker, to an
// account of this window with the live prices, or to one in the past. Forms,
// lines and tables only know this place.

export type Mode = 'broker' | 'paper' | 'replay'

/** What an account needs to be traded on. */
export interface Stage {
  portfolio: Cell<Portfolio | null>
  result: Cell<OrderResult | null>
  quote(symbol: string): Cell<Quote | null>
  /** null for the broker's. */
  book(): Book | null
}

/** Shows another cell, which can be exchanged. What is set goes there. */
class Follow<T> extends Cell<T> {
  private off = () => {}
  constructor(private source: Cell<T>) {
    super(source.value)
    this.point(source)
  }
  point(source: Cell<T>) {
    this.off()
    this.source = source
    this.off = source.subscribe(() => super.set(source.value))
    super.set(source.value)
  }
  override set(value: T) {
    this.source.set(value)
  }
}

export interface Choices extends Costs {
  /** What an account begins with. */
  start: number
  /** In the replay, in pips or points. null: as it is right now. */
  spread: number | null
}

const plain: Choices = { start: 10_000, commission: 0, spread: null }
const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const amount = (x: unknown): x is number => typeof x === 'number' && Number.isFinite(x) && x >= 0

const broker: Stage = { portfolio: live.portfolio, result: live.result, quote: (symbol) => live.quote(symbol), book: () => null }

/** A break that is longer than this may hide something, so candles have to tell what the price did. */
const longest = 120

/** The account that trades with the live prices. It only goes on while the program is open, and catches up afterwards. */
class Paper implements Stage {
  readonly portfolio = new Cell<Portfolio | null>(null)
  readonly result = new Cell<OrderResult | null>(null)
  quote = (symbol: string) => live.quote(symbol)
  private own: Book | null = null
  private key = ''
  private following = new Map<string, () => void>()
  /** The prices that came in while candles tell what was before. */
  private catching = new Map<string, Quote[]>()
  /** Until when each symbol's price was looked at, in seconds of the server's clock. */
  private seen: Record<string, number> = {}
  /** Before it is known what was stored, a new account would replace it. */
  private ready = false

  constructor(private venue: Venue) {
    live.portfolio.subscribe(() => this.choose())
    live.state.subscribe(() => this.choose())
  }

  book = () => this.own

  begin() {
    this.ready = true
    this.choose()
  }

  /** Every broker and currency has an account of its own: names and values differ. */
  choose() {
    if (!this.ready) return
    const account = live.portfolio.value
    const server = live.state.value?.server
    const key = account && server ? `${server} ${account.currency}` : ''
    if (key === this.key && (key === '' || this.own)) return
    this.keep()
    this.key = key
    this.own = null
    this.seen = {}
    if (account && key) {
      const saved = this.venue.books[key]
      const data = isRecord(saved) ? readSaved(saved.book) : null
      if (data && isRecord(saved!.seen)) this.seen = Object.fromEntries(Object.entries(saved!.seen).filter((e): e is [string, number] => amount(e[1])))
      this.open(data ?? fresh(this.venue.choices.value.start), account.currency)
    } else this.show()
    this.venue.renew()
  }

  private open(data: Saved, currency: string) {
    const book: Book = new Book(data, currency, this.venue.marketOf(this, () => this.clock()), () => this.venue.choices.value, () => {
      if (book !== this.own) return
      this.show()
      this.keep()
      this.venue.save()
    }, (r) => this.result.set(r))
    this.own = book
    this.show()
  }

  /** Begins anew with the balance that is set. */
  reset() {
    if (!this.own) return
    this.seen = {}
    this.result.set(null)
    this.open(fresh(this.venue.choices.value.start), this.own.currency)
    this.keep()
    this.venue.renew()
    this.venue.save()
  }

  private clock = () => Math.floor(Date.now() / 1000) + (live.state.value?.clockOffset ?? 0)

  private keep() {
    if (this.own && this.key) this.venue.books[this.key] = { book: this.own.saved(), seen: this.seen }
  }

  private show() {
    this.portfolio.set(this.own?.portfolio() ?? null)
    const symbols = this.own?.symbols() ?? []
    let changed = false
    for (const [symbol, off] of this.following) {
      if (symbols.includes(symbol)) continue
      off()
      this.following.delete(symbol)
      delete this.seen[symbol]
      changed = true
    }
    for (const symbol of symbols) {
      if (this.following.has(symbol)) continue
      this.following.set(symbol, live.quote(symbol).subscribe(() => this.tick(symbol)))
      changed = true
    }
    if (changed) this.watch()
  }

  watch = () => watch('paper', [...this.following.keys()])
  /** Whether a price can change something, so that `seen` is worth storing. */
  waits = () => this.following.size > 0

  private tick(symbol: string) {
    const { own } = this
    const q = live.quote(symbol).value
    const state = live.state.value
    if (!own || !q || !state || q.bid <= 0 || q.ask <= 0 || isStale(q, state, Date.now())) return
    const later = this.catching.get(symbol)
    if (later) return void later.push(q)
    const seen = this.seen[symbol]
    if (seen !== undefined && q.serverTime - seen > longest) return void this.catchUp(own, symbol, seen, q)
    this.take(own, symbol, q)
  }

  private take(own: Book, symbol: string, q: Quote) {
    this.seen[symbol] = Math.max(this.seen[symbol] ?? 0, q.serverTime)
    own.feed(symbol, { open: q.bid, high: q.bid, low: q.bid, close: q.bid }, q.ask - q.bid, q.serverTime)
  }

  /** Without the rest of the candle that was running at the time: nobody can tell which part of it was still to come. */
  private async catchUp(own: Book, symbol: string, seen: number, q: Quote) {
    const later = [q]
    this.catching.set(symbol, later)
    const { serverTime } = q
    const load: Fetch = async (name, tf, before, count) => (await api.history(name, tf, before, count)) ?? []
    // From the next minute on.
    const from = (Math.floor(seen / 60) + 1) * 60
    try {
      const { steps } = await new Tape(load, () => serverTime).path(symbol, from, Math.floor(serverTime / 60) * 60)
      const last = steps.at(-1)?.end ?? from
      const running = (await load(symbol, 'M1', 0, 3)).filter((b) => b.time >= last).map((bar) => ({ bar, end: Math.min(serverTime, bar.time + 60) }))
      if (own !== this.own) return
      for (const s of [...steps, ...running]) own.feed(symbol, s.bar, q.ask - q.bid, s.end)
      for (const x of later) if (this.following.has(symbol)) this.take(own, symbol, x)
    } catch {
      // The next price tries again, but not at once.
      await new Promise((r) => setTimeout(r, 5000))
    } finally {
      this.catching.delete(symbol)
    }
  }
}

interface Desk {
  contract(symbol: string): Contract | null
  /** Whether an order or a change is on its way, or a dialog about one is open. */
  sending(): boolean
  /** The choice could not be stored, so the next start may begin with another account. */
  unsaved(): void
}

export class Venue {
  readonly mode = new Cell<Mode>('broker')
  readonly choices = new Cell<Choices>(plain)
  readonly portfolio = new Follow<Portfolio | null>(live.portfolio)
  readonly result = new Follow<OrderResult | null>(live.result)
  /** By server and currency, as they are stored. */
  books: Record<string, { book: unknown; seen: unknown }> = {}
  private quotes = new Map<string, Follow<Quote | null>>()
  private stage: Stage = broker
  private paper = new Paper(this)
  private past: Stage | null = null
  /** Where the replay goes back to. */
  private before: 'broker' | 'paper' = 'broker'
  private desk: Desk = { contract: () => null, sending: () => false, unsaved: () => {} }
  private keep: ((value: unknown, atOnce: boolean) => Promise<boolean>) | null = null

  connect(desk: Desk) {
    this.desk = desk
  }

  /** The first one of a page counts. What cannot be read never leads to the broker's account. */
  load(saved: unknown, keep: (value: unknown, atOnce: boolean) => Promise<boolean>) {
    if (this.keep) return
    this.keep = keep
    if (saved !== undefined && saved !== null) this.read(saved)
    else this.enter('broker')
    this.paper.begin()
    setInterval(() => this.paper.waits() && this.save(), 30_000)
  }

  private read(saved: unknown) {
    const value = isRecord(saved) && saved.version === 1 ? saved : {}
    const c = isRecord(value.choices) ? value.choices : {}
    this.choices.set({
      start: amount(c.start) && c.start > 0 ? c.start : plain.start, commission: amount(c.commission) ? c.commission : plain.commission,
      spread: amount(c.spread) ? c.spread : null,
    })
    if (isRecord(value.books)) this.books = value.books as Venue['books']
    this.enter(value.mode === 'broker' ? 'broker' : 'paper')
  }

  save = (atOnce = false) => {
    // The past ends with the page. Afterwards it goes on with the paper account, not with the broker's by itself.
    const { value } = this.mode
    const kept = this.keep?.({ version: 1, mode: value === 'broker' ? value : 'paper', choices: this.choices.value, books: this.books }, atOnce)
    if (atOnce) void kept?.then((ok) => ok || this.desk.unsaved())
  }

  choose(part: Partial<Choices>) {
    this.choices.set({ ...this.choices.value, ...part })
    this.save()
  }

  /** The closed trades of the paper account, also while another account is chosen. */
  paperTrades = () => this.paper.book()?.saved().closed ?? []
  /** Changes with every trade of it. */
  get paperAccount(): Cell<Portfolio | null> { return this.paper.portfolio }

  /** Whether another account can be chosen now. An answer that comes late must not end up in the wrong one. */
  canSwitch = () => !this.desk.sending()

  /** Only from a click of the user. Returns whether it worked. */
  use(mode: 'broker' | 'paper'): boolean {
    if (!this.canSwitch()) return false
    this.enter(mode)
    this.past = null
    this.save(true)
    return true
  }

  /** The user goes into the past, or begins there anew. */
  usePast(stage: Stage): boolean {
    if (!this.canSwitch()) return false
    if (this.mode.value !== 'replay') this.before = this.mode.value
    this.past = stage
    this.enter('replay')
    this.save(true)
    return true
  }

  /** Where the end of the replay leads. */
  returnsTo = () => (this.mode.value === 'replay' ? this.before : this.mode.value)

  leavePast = () => (this.mode.value === 'replay' ? this.use(this.before) : true)

  /** The past is gone without the user leaving it. Never on to the broker's account by itself. */
  dropPast() {
    if (this.mode.value !== 'replay') return
    this.enter('paper')
    this.past = null
    this.save(true)
  }

  private enter(mode: Mode) {
    // First the lock, last its end.
    if (mode !== 'broker') lockTrading(true)
    this.stage = mode === 'broker' ? broker : mode === 'paper' ? this.paper : this.past!
    setPractice(this.stage.book())
    this.portfolio.point(this.stage.portfolio)
    this.result.point(this.stage.result)
    for (const [symbol, cell] of this.quotes) cell.point(this.stage.quote(symbol))
    if (mode === 'broker') lockTrading(false)
    this.mode.set(mode)
  }

  /** The account behind the stage is another one now. */
  renew() {
    setPractice(this.stage.book())
  }

  /** What was closed on an account of this window, whether it is in use or not. null: there is none. */
  closedOf = (mode: 'paper' | 'replay') => {
    const book = (mode === 'paper' ? this.paper : this.past)?.book()
    return book ? { closed: book.saved().closed, currency: book.currency } : null
  }

  resetPaper = () => this.paper.reset()
  book = () => this.stage.book()
  /** Asks for the quotes again, for a new connection. */
  watch = () => this.paper.watch()

  quote(symbol: string): Cell<Quote | null> {
    let cell = this.quotes.get(symbol)
    if (!cell) this.quotes.set(symbol, (cell = new Follow(this.stage.quote(symbol))))
    return cell
  }

  /** Whether a quote shows the market of the account's moment. */
  isFresh = (q: Quote, at = Date.now()) => this.stage === this.past || (live.state.value !== null && !isStale(q, live.state.value, at))

  prices(symbol: string): Prices | null {
    const q = this.quote(symbol).value
    return q && live.state.value && q.bid > 0 && q.ask > 0 ? { bid: q.bid, ask: q.ask, fresh: this.isFresh(q) } : null
  }

  marketOf(stage: Stage, now: () => number) {
    return {
      prices: (symbol: string) => {
        const q = stage.quote(symbol).value
        const fresh = q !== null && (stage !== this.paper || (live.state.value !== null && !isStale(q, live.state.value, Date.now())))
        return q && q.bid > 0 && q.ask > 0 ? { bid: q.bid, ask: q.ask, fresh } : null
      },
      contract: (symbol: string) => this.desk.contract(symbol),
      now,
    }
  }
}

export const venue = new Venue()
