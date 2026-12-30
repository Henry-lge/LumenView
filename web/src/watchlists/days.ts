import { api, type Bar } from '../api'
import { Cell } from '../live'

/** The last day of a symbol. */
export interface Day {
  /** The close of the day before, null if the broker has none. */
  before: number | null
  /** Closing prices of the last 24 hours with trades, the newest last. */
  closes: number[]
}

const [hour, day] = [3600, 86_400]
/** Enough to reach over a weekend and a holiday. */
const count = 60
const shown = 24
/** The first candle of an hour comes with its first tick. */
const lag = 30
const retry = 60_000

export function dayOf(bars: readonly Bar[]): Day | null {
  const last = bars.at(-1)
  if (!last) return null
  const start = last.time - (last.time % day)
  return { before: bars.findLast((b) => b.time < start)?.close ?? null, closes: bars.slice(-shown).map((b) => b.close) }
}

/** The change in percent. */
export const changeOf = (now: number, { before }: Day): number | null => (before ? (100 * (now - before)) / before : null)

/**
 * Loads the days of the wanted symbols, one after the other and once per
 * hour: all of LumenView shares one connection to the broker.
 */
export class Days {
  private cells = new Map<string, Cell<Day | null>>()
  /** The hour each was loaded for, or when to try again. */
  private loaded = new Map<string, number>()
  private failed = new Map<string, number>()
  private wanted: string[] = []
  private running = false
  private timer: ReturnType<typeof setInterval> | undefined

  constructor(private history: (symbol: string, count: number) => Promise<Bar[] | null>, private visible: () => boolean, private now = Date.now) {}

  of(symbol: string): Cell<Day | null> {
    let cell = this.cells.get(symbol)
    if (!cell) this.cells.set(symbol, (cell = new Cell<Day | null>(null)))
    return cell
  }

  /** Keeps these up to date until the next call. */
  want(symbols: string[]) {
    this.wanted = symbols
    clearInterval(this.timer)
    this.timer = symbols.length ? setInterval(() => void this.run(), 5000) : undefined
    void this.run()
  }

  private due = (symbol: string) =>
    this.loaded.get(symbol) !== this.period() && (this.failed.get(symbol) ?? 0) <= this.now()
  private period = () => Math.floor((this.now() / 1000 - lag) / hour)

  private async run() {
    if (this.running) return
    this.running = true
    // `wanted` may change meanwhile, so it is looked at anew each time.
    for (let next; this.visible() && (next = this.wanted.find(this.due)); ) {
      const period = this.period()
      try {
        const got = dayOf((await this.history(next, count)) ?? [])
        this.loaded.set(next, period)
        if (got) this.of(next).set(got)
      } catch {
        this.failed.set(next, this.now() + retry)
      }
    }
    this.running = false
  }
}

export const days = new Days((symbol, n) => api.history(symbol, 'H1', 0, n), () => !document.hidden)
