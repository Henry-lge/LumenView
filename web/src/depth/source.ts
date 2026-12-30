import { call } from '../api'
import { Cell, live } from '../live'
import { type Depth, type DepthMoment, type DepthState, filtered, type HeatFilter, type Heatmap, heatmapOf, isFiltered, joined, noFilter, usualWalls, type Wall, type WallRule, wallsOf, withdrawnOf } from './book'

// Who looks at the market depth of which symbol. All parts of the page go
// through here, as the program knows one list for the whole connection.

/** The program takes no more. */
export const mostSymbols = 4

/** 'full': others are shown already, so this one has no place. */
export type Known = DepthState | 'full'

/** The last hour, and until when it holds on the server's clock. */
export interface History { moments: DepthMoment[]; until: number }

export interface Tools {
  send: (symbols: string[]) => void
  history: (symbol: string, from: number) => Promise<{ moments: DepthMoment[] }>
  /** How far the server is ahead of UTC, in milliseconds. */
  offset: () => number | null
  /** Whether anybody can see the page. */
  visible: () => boolean
  /** How often to ask for the history. */
  every: number
  /** How long a symbol stays after the last one looked away, so that a change of the page does not end its history. */
  linger: number
}

interface Entry {
  users: number
  /** Those with the symbol that the user works with. */
  first: number
  histories: number
  leaves?: ReturnType<typeof setTimeout>
  /** Ends the questions for the history. */
  stop: (() => void) | null
}

export class DepthSource {
  private entries = new Map<string, Entry>()
  private books = new Map<string, Cell<Depth | null>>()
  private states = new Map<string, Cell<Known>>()
  private histories = new Map<string, Cell<History | null>>()
  private sent: string[] = []

  constructor(private tools: Tools) {}

  private cell<T>(all: Map<string, Cell<T>>, symbol: string, begin: T): Cell<T> {
    let cell = all.get(symbol)
    if (!cell) all.set(symbol, (cell = new Cell(begin)))
    return cell
  }
  /** null while nothing has come. */
  book = (symbol: string) => this.cell<Depth | null>(this.books, symbol, null)
  /** Changes less often than the book. */
  state = (symbol: string) => this.cell<Known>(this.states, symbol, 'waiting')
  history = (symbol: string) => this.cell<History | null>(this.histories, symbol, null)

  /** Looks at a symbol until the returned function runs. */
  follow(symbol: string, { first = false, history = false } = {}): () => void {
    let entry = this.entries.get(symbol)
    if (!entry) this.entries.set(symbol, (entry = { users: 0, first: 0, histories: 0, stop: null }))
    const mine = entry
    clearTimeout(mine.leaves)
    mine.users++
    if (first) mine.first++
    if (history) mine.histories++
    this.arrange()
    let ended = false
    return () => {
      if (ended) return
      ended = true
      mine.users--
      if (first) mine.first--
      if (history) mine.histories--
      if (mine.users > 0) return this.arrange()
      mine.leaves = setTimeout(() => {
        this.drop(symbol, mine)
        this.arrange()
      }, this.tools.linger)
    }
  }

  private drop(symbol: string, e: Entry) {
    clearTimeout(e.leaves)
    this.entries.delete(symbol)
    e.stop?.()
    e.stop = null
  }

  /** Those in use first, of these the ones the user works with, then whoever came first. */
  private arrange() {
    const rank = (e: Entry) => (e.users === 0 ? 0 : e.first > 0 ? 2 : 1)
    // Every other list makes all books uncertain for up to half a minute. So
    // whoever nobody looks at any more leaves together with the next change.
    if ([...this.entries].some(([symbol, e]) => e.users > 0 && !this.sent.includes(symbol))) {
      for (const [symbol, e] of this.entries) if (e.users === 0) this.drop(symbol, e)
    }
    const chosen = [...this.entries].sort(([, a], [, b]) => rank(b) - rank(a)).slice(0, mostSymbols).map(([symbol]) => symbol)
    for (const symbol of this.sent) if (!chosen.includes(symbol)) this.forget(symbol)
    for (const [symbol, e] of this.entries) {
      const inside = chosen.includes(symbol)
      const state = this.state(symbol)
      if (!inside && state.value !== 'full') state.set('full')
      if (inside && state.value === 'full') state.set('waiting')
      if (inside && e.histories > 0) e.stop ??= this.ask(symbol)
      else if (!inside || e.users > 0) {
        e.stop?.()
        e.stop = null
      }
    }
    if (chosen.length === this.sent.length && chosen.every((s) => this.sent.includes(s))) return
    this.sent = chosen
    this.tools.send(chosen)
  }

  private forget(symbol: string) {
    if (this.book(symbol).value) this.book(symbol).set(null)
    if (this.state(symbol).value !== 'waiting') this.state(symbol).set('waiting')
    if (this.history(symbol).value) this.history(symbol).set(null)
  }

  /** What the program sent. null: the connection is gone, and with it everything that was known. */
  receive(books: readonly Depth[] | null) {
    if (books === null) return this.sent.forEach((symbol) => this.forget(symbol))
    for (const d of books) {
      if (!this.sent.includes(d.symbol)) continue
      this.book(d.symbol).set(d)
      if (this.state(d.symbol).value !== d.state) this.state(d.symbol).set(d.state)
    }
  }

  /** Asks for what is new again and again. */
  private ask(symbol: string): () => void {
    let ended = false
    let timer: ReturnType<typeof setTimeout> | undefined
    const cell = this.history(symbol)
    const run = async () => {
      let pause = this.tools.every
      if (this.tools.visible()) {
        const before = cell.value
        const old = before?.moments ?? []
        try {
          const got = await this.tools.history(symbol, old.at(-1)?.at ?? 0)
          if (ended) return
          // While waiting the connection may have been lost, then the answer has nothing to follow on.
          const moments = cell.value === before ? joined(old, got.moments) : null
          if (moments === null) {
            cell.set(null)
            pause = 0
          } else if (moments.length > 0) cell.set({ moments, until: this.untilOf(symbol, moments) })
          else if (cell.value) cell.set(null)
        } catch {
          if (ended) return
          // At first the program may not know yet that anybody looks.
          if (!cell.value) pause = Math.min(pause, 1000)
        }
      }
      timer = setTimeout(run, pause)
    }
    void run()
    return () => {
      ended = true
      clearTimeout(timer)
    }
  }

  /** What came last holds until now, but only while the program is certain of it. */
  private untilOf(symbol: string, moments: DepthMoment[]): number {
    const last = moments.at(-1)!.time
    const offset = this.tools.offset()
    return this.state(symbol).value === 'live' && offset !== null ? Math.max(last, Date.now() + offset) : last
  }
}

// Several parts show the same, so it is computed once.
const known = new WeakMap<History, Map<string, unknown>>()
function once<T>(h: History, key: string, compute: () => T): T {
  let all = known.get(h)
  if (!all) known.set(h, (all = new Map()))
  if (!all.has(key)) all.set(key, compute())
  return all.get(key) as T
}

export const wallsIn = (h: History, rule: WallRule = usualWalls): Wall[] => once(h, `walls ${rule.times} ${rule.minutes}`, () => wallsOf(h.moments, h.until, rule))

export function heatmapIn(h: History, step: number, rule: WallRule = usualWalls, filter: HeatFilter = noFilter): Heatmap | null {
  const whole = once(h, `map ${step} ${rule.times} ${rule.minutes}`, () => heatmapOf(h.moments, h.until, step, wallsIn(h, rule)))
  if (!whole || (!isFiltered(filter) && filter.contrast)) return whole
  const withdrawn = filter.gone ? null : once(h, `withdrawn ${whole.step}`, () => withdrawnOf(h.moments, h.until, whole.step))
  return once(h, `map ${step} ${rule.times} ${rule.minutes} ${Object.values(filter).join()}`, () => filtered(whole, filter, withdrawn))
}

export const depth = new DepthSource({
  send: (symbols) => live.watchDepth(symbols),
  history: (symbol, from) => call('depth/history', { symbol, from }),
  offset: () => { const x = live.state.value?.clockOffset; return x == null ? null : x * 1000 },
  visible: () => !globalThis.document?.hidden,
  every: 3000,
  linger: 2000,
})
live.depth.subscribe(() => depth.receive(live.depth.value))
