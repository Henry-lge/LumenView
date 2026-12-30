import { useSyncExternalStore } from 'react'
import { ApiError, call } from '../api'

// Data sources besides the broker, as crates/app/src/feeds.rs tells them. What
// the user enters goes to the program and is not kept here.

export type Problem = 'rejected' | 'unreachable' | 'limited' | 'unexpected' | 'unsupported' | 'locked'
type Support = 'yes' | 'no' | 'unmeasured'

/** What a source can do. Tools ask for this and never for its name. */
export interface Abilities {
  quotes: Support
  candles: Support
  volume: 'no' | 'ticks' | 'traded' | 'unclear'
  book: 'no' | 'unmeasured' | { levels: number }
  orders: Support
  sides: Support
  sentiment: Support
}

export interface Status {
  state: 'off' | 'ready' | { failed: Problem }
  kept: 'system' | 'untilExit' | null
  account: string | null
  /** Unix milliseconds. */
  since: number | null
  read: number | null
  /** Whether the user wants its sentiment. */
  sentiment: boolean
  abilities: Abilities
}

interface View {
  /** The key store of the system has not answered yet. */
  waiting: boolean
  mt5: Abilities
  capital: Status
}

/** The answer for an AI. The program leaves out what only the user may see. */
export interface Sources {
  mt5: Abilities
  capital: Pick<Status, 'state' | 'abilities' | 'read'> & { withheld: boolean }
}

export interface Share { symbol: string; instrument: string; long: number; short: number }

export interface Reading {
  shares: Share[]
  /** The source does not have them. */
  missing: string[]
  /** Nobody knows for certain what the source calls them. */
  unknown: string[]
}

export interface Checked { price: number | null; reading: Reading }
export interface Entered { login: string; key: string; password: string }

export interface Mood {
  /** What was asked for last, one symbol after another. */
  of: string
  reading: Reading & { at: number } | null
  problem: Problem | null
}

export interface Snapshot { view: View | null; mood: Mood }

/** The program asks the source at most this often, too. */
export const every = 5 * 60_000
/** Older than three questions. */
export const stale = (at: number, now: number) => now - at > 3 * every

const problems: readonly string[] = ['rejected', 'unreachable', 'limited', 'unexpected', 'unsupported', 'locked'] satisfies Problem[]
export const problemOf = (e: unknown): Problem => (e instanceof ApiError && problems.includes(e.code) ? (e.code as unknown as Problem) : 'unexpected')

const program = {
  state: () => call<View>('feeds/state'),
  test: (access: Entered | null, symbols: string[]) => call<Checked>('feeds/capital/test', { access, symbols }),
  connect: (access: Entered) => call<'system' | 'untilExit'>('feeds/capital/connect', access),
  turn: (on: boolean) => call<void>('feeds/capital/turn', { on }),
  remove: () => call<void>('feeds/capital/remove'),
  sentiment: (symbols: string[]) => call<Reading & { at: number }>('feeds/sentiment', { symbols }),
}
export type Tools = typeof program

const nobody: Mood = { of: '', reading: null, problem: null }

export class FeedStore {
  private now: Snapshot = { view: null, mood: nobody }
  private listeners = new Set<() => void>()
  /** What each card that is open wants to know. */
  private wanted = new Map<object, string[]>()
  private timer: ReturnType<typeof setInterval> | undefined

  constructor(private tools: Tools, private again = 1000) {}

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  snapshot = () => this.now

  private set(change: Partial<Snapshot>) {
    this.now = { ...this.now, ...change }
    this.listeners.forEach((f) => f())
  }

  async read() {
    const view = await this.tools.state()
    this.set({ view })
    if (view.waiting) setTimeout(() => void this.read().then(() => this.ask()).catch(() => {}), this.again)
  }

  test = (access: Entered | null, symbols: string[]) => this.tools.test(access, symbols).finally(() => this.read())

  /** Each of these changes what there is to see. */
  private async change<T>(work: Promise<T>): Promise<T> {
    try {
      return await work
    } finally {
      this.set({ mood: nobody })
      await this.read()
      void this.ask()
    }
  }
  connect = (access: Entered) => this.change(this.tools.connect(access))
  turn = (on: boolean) => this.change(this.tools.turn(on))
  remove = () => this.change(this.tools.remove())

  /** Keeps the sentiment of these symbols up to date until the returned function is called. */
  follow(symbols: string[]) {
    const me = {}
    this.wanted.set(me, symbols)
    this.timer ??= setInterval(() => void this.ask(), every)
    void (this.now.view ? this.ask() : this.read().then(() => this.ask()).catch(() => {}))
    return () => {
      this.wanted.delete(me)
      if (this.wanted.size) return
      clearInterval(this.timer)
      this.timer = undefined
    }
  }

  private async ask() {
    const symbols = [...new Set([...this.wanted.values()].flat())]
    const { view } = this.now
    if (!symbols.length || !view || view.capital.state === 'off' || !view.capital.sentiment) return
    const of = symbols.join()
    let mood: Mood
    try {
      mood = { of, reading: await this.tools.sentiment(symbols), problem: null }
    } catch (e) {
      // Old numbers stay, and tell their age.
      mood = { of, reading: this.now.mood.reading, problem: problemOf(e) }
    }
    if (this.now.view?.capital.state === 'off' || symbols.join() !== [...new Set([...this.wanted.values()].flat())].join()) return
    this.set({ mood })
    await this.read().catch(() => {})
  }
}

/** The one of this page. */
export const feeds = new FeedStore(program)
export const useFeeds = () => useSyncExternalStore(feeds.subscribe, feeds.snapshot)
