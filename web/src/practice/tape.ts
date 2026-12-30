import type { Bar } from '../api'
import { merged, startOfMinutes } from '../core/aggregate'
import { endOf, type Timeframe } from '../core/feed'
import type { Ticks } from './ticks'

// The past as it was at a moment. Nothing in here ever gives away what came
// after it: a candle counts once it is over, and one that was still running is
// put together from smaller ones that were over. Times are in seconds.

/** The newest `count` candles that begin before `before`. Empty: nothing older. */
export type Fetch = (symbol: string, timeframe: Timeframe, before: number, count: number) => Promise<Bar[]>

/** From small to large. */
export const order = ['M1', 'M5', 'M15', 'M30', 'H1', 'H4', 'D1', 'W1', 'MN1'] as const satisfies readonly Timeframe[]
const minutes: Record<Timeframe, number> = { M1: 1, M5: 5, M15: 15, M30: 30, H1: 60, H4: 240, D1: 1440, W1: 10_080, MN1: 43_200 }
/** Weeks and months do not fit into each other. */
const smaller = (tf: Timeframe) => order.slice(0, order.indexOf(tf === 'MN1' ? 'W1' : tf)).toReversed()

/** Ticks tell more than candles, but a long way has too many of them. */
const longestInTicks = 3600

const page = 2000
const mostPages = 40
export const end = (b: { time: number }, tf: Timeframe) => endOf(b.time * 1000, tf) / 1000

/** A part of the way of the price. `spread` only where it is known, from a tick. */
export interface Step { bar: Bar; end: number; spread?: number }
const holes = (steps: Step[], from: number, to: number) => (steps.at(-1)?.end ?? from) < to || steps.some((s, i) => s.bar.time > (steps[i - 1]?.end ?? from))

/** Candles without a gap from `from` up to `to`. */
interface Known { from: number; to: number; bars: Bar[] }

const first = <T,>(bars: T[], ok: (b: T) => boolean) => {
  let [low, high] = [0, bars.length]
  while (low < high) {
    const middle = (low + high) >> 1
    if (ok(bars[middle]!)) high = middle
    else low = middle + 1
  }
  return low
}

export class Tape {
  private known = new Map<string, Known>()
  private queue = new Map<string, Promise<unknown>>()

  /** `now` is the present. A candle that is still running there does not count. `ticks`: what was recorded, if anything. */
  constructor(private fetch: Fetch, private now: () => number, private ticks: Ticks | null = null) {}

  /** One after another per series, so that two do not load the same. */
  private inTurn<T>(symbol: string, tf: Timeframe, what: (key: string) => Promise<T>): Promise<T> {
    const key = `${symbol} ${tf}`
    const next = (this.queue.get(key) ?? Promise.resolve()).then(() => what(key), () => what(key))
    this.queue.set(key, next)
    return next
  }

  /** All that begin before `before` and are over, together with how far that is certain. */
  private async get(symbol: string, tf: Timeframe, before: number, count: number): Promise<Known> {
    const now = this.now()
    const got = await this.fetch(symbol, tf, Math.ceil(before), count)
    const running = got.find((b) => end(b, tf) > now)
    const bars = running ? got.slice(0, got.indexOf(running)) : got
    const to = Math.min(before, now, running?.time ?? Infinity)
    return { from: got.length ? got[0]!.time : 0, to, bars }
  }

  /** The candles that begin from `from` on and are over at `to`. */
  read(symbol: string, tf: Timeframe, from: number, to: number): Promise<Bar[]> {
    return this.inTurn(symbol, tf, async (key) => {
      const far = 5 * page * minutes[tf] * 60
      let k = this.known.get(key)
      if (!k || from > k.to + far || to < k.from - far) k = await this.get(symbol, tf, Math.min(this.now(), from + page * minutes[tf] * 30), page)
      for (let i = 0; i < mostPages && k.from > from; i++) {
        const more = await this.get(symbol, tf, k.from, page)
        k = { ...k, from: more.from, bars: [...more.bars, ...k.bars] }
      }
      for (let i = 0; i < mostPages && k.to < Math.min(to, this.now()); i++) {
        const before: number = k.to
        const more: Known = await this.get(symbol, tf, Math.min(this.now(), before + page * minutes[tf] * 60), page)
        // The rest is still running.
        if (more.to <= before) break
        k = { from: k.from, to: more.to, bars: [...k.bars, ...more.bars.slice(first(more.bars, (b) => b.time >= before))] }
      }
      this.known.set(key, k)
      return k.bars.slice(first(k.bars, (b) => b.time >= from), first(k.bars, (b) => end(b, tf) > to))
    })
  }

  /** The last `count` that are over at `to`. Fewer only if there are no more. */
  last(symbol: string, tf: Timeframe, to: number, count: number): Promise<Bar[]> {
    return this.inTurn(symbol, tf, async (key) => {
      let k = this.known.get(key)
      if (!k || to > k.to || to < k.from) k = await this.get(symbol, tf, to, Math.max(count + 1, 500))
      const over = (all: Bar[]) => first(all, (b) => end(b, tf) > to)
      while (over(k.bars) < count && k.from > 0) {
        const more = await this.get(symbol, tf, k.from, Math.min(5000, Math.max(count, page)))
        k = { ...k, from: more.from, bars: [...more.bars, ...k.bars] }
      }
      this.known.set(key, k)
      const until = over(k.bars)
      return k.bars.slice(Math.max(0, until - count), until)
    })
  }

  /** When the candle begins that runs at `at`. null if that is where one ends. */
  private async begin(symbol: string, tf: Timeframe, at: number): Promise<number | null> {
    let start: number
    if (tf === 'MN1') {
      const d = new Date(at * 1000)
      start = Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), 1) / 1000
    } else if (tf === 'W1') {
      // The broker decides on which day a week begins.
      const known = (await this.last(symbol, tf, at, 1))[0]?.time ?? 3 * 86_400
      start = known + Math.floor((at - known) / 604_800) * 604_800
    } else start = startOfMinutes(minutes[tf])(at)
    return start < at ? start : null
  }

  /** The way of the price from `from` to `to` in candles that are as large as possible, but smaller than `tf`. */
  async pieces(symbol: string, tf: Timeframe, from: number, to: number): Promise<{ bar: Bar; end: number }[]> {
    const out: { bar: Bar; end: number }[] = []
    let at = from
    for (const s of smaller(tf)) {
      if (at >= to) break
      // Nothing of it can be over yet.
      if (to - at < minutes[s] * 60) continue
      for (const bar of await this.read(symbol, s, at, to)) out.push({ bar, end: (at = end(bar, s)) })
    }
    // The minute that is running. Without a recording nobody knows what happened in it so far.
    const minute = Math.max(from, Math.floor(to / 60) * 60)
    const rest = minute < to && at <= minute && (await this.ticks?.bar(symbol, minute, to))
    if (rest) out.push({ bar: rest, end: to })
    return out
  }

  /** The candle that is running at `at`, as far as it had come. null if there was no price in it. */
  async running(symbol: string, tf: Timeframe, at: number): Promise<Bar | null> {
    const start = await this.begin(symbol, tf, at)
    return start === null ? null : merged((await this.pieces(symbol, tf, start, at)).map((p) => p.bar), start)
  }

  /** What a chart gets at the moment `at`, like `Source.history`. */
  async history(symbol: string, tf: Timeframe, before: number, count: number, at: number): Promise<Bar[]> {
    const older = before > 0 && before < at
    if (older) {
      // A candle that begins earlier can still run then.
      const bars = await this.last(symbol, tf, at, 1)
      const newest = bars[0]
      if (newest && newest.time >= before) return this.before(symbol, tf, before, count)
    }
    const running = await this.running(symbol, tf, at)
    const bars = await this.last(symbol, tf, at, count)
    const all = running ? [...bars, running] : bars
    return (older ? all.filter((b) => b.time < before) : all).slice(-count)
  }

  /** Candles that begin before a time at which all of them are over. */
  private async before(symbol: string, tf: Timeframe, before: number, count: number): Promise<Bar[]> {
    // The one before `before` is over there, so it is the last that counts.
    return (await this.last(symbol, tf, before, count)).filter((b) => b.time < before)
  }

  /** When the first candle ends that is over after `at`. null at the present, 'none' if there are none so old. */
  async next(symbol: string, tf: Timeframe, at: number): Promise<number | 'none' | null> {
    if ((await this.last(symbol, tf, at, 1)).length === 0) {
      // Perhaps they begin right here.
      if ((await this.read(symbol, tf, at, at + 10 * minutes[tf] * 60)).length === 0) return 'none'
    }
    const now = this.now()
    // Longer than any holiday, in steps that load little.
    for (let step = 5; ; step *= 4) {
      const to = Math.min(now, at + step * minutes[tf] * 60)
      const bars = await this.read(symbol, tf, at - minutes[tf] * 60, to)
      const found = bars.find((b) => end(b, tf) > at)
      if (found) return end(found, tf)
      if (to >= now) return null
    }
  }

  /** The other way: when the last candle ended before `at`. */
  async previous(symbol: string, tf: Timeframe, at: number): Promise<number | null> {
    const found = (await this.last(symbol, tf, at, 2)).toReversed().find((b) => end(b, tf) < at)
    return found ? end(found, tf) : null
  }

  /**
   * The way of the price between two moments, as fine as the broker has it and as is sensible. Where the
   * moments lie within a candle, smaller ones fill the rest. `sure`: no part is left that nobody can tell about.
   */
  async path(symbol: string, from: number, to: number): Promise<{ steps: Step[]; sure: boolean }> {
    if (from >= to) return { steps: [], sure: true }
    if (to - from <= longestInTicks && (await this.ticks?.covers(symbol, from, to))) return { steps: await this.single(symbol, from, to), sure: true }
    // Between two ticks: the ends of the way are in the middle of a minute.
    const [a, b] = [Math.ceil(from / 60) * 60, Math.floor(to / 60) * 60]
    if (a > b) return { steps: [], sure: false }
    if (a !== from || b !== to) {
      const [first, middle, last] = [await this.short(symbol, from, a), await this.path(symbol, a, b), await this.short(symbol, b, to)]
      return { steps: [...first.steps, ...middle.steps, ...last.steps], sure: first.sure && middle.sure && last.sure }
    }
    const days = order.slice(0, 7)
    const best = days.findIndex((tf) => (to - from) / (minutes[tf] * 60) <= 3000)
    const base = best < 0 ? days.length - 1 : best
    let steps = await this.cover(symbol, base, from, to)
    // Small candles do not reach back as far as large ones, and single ones can be missing.
    for (const tf of days.slice(base + 1)) {
      if (minutes[tf] * 60 > to - from || !holes(steps, from, to)) break
      for (const bar of await this.read(symbol, tf, from, to)) {
        const until = end(bar, tf)
        const [i, j] = [first(steps, (s) => s.bar.time >= bar.time), first(steps, (s) => s.bar.time >= until)]
        const known = merged(steps.slice(i, j).map((s) => s.bar))
        // Without a price in a minute there is no candle. Only what the small ones do not know matters.
        if (!known || bar.high > known.high || bar.low < known.low) steps = [...steps.slice(0, i), { bar, end: until }, ...steps.slice(j)]
      }
    }
    return { steps, sure: (await this.told(symbol, from)) && (await this.told(symbol, to)) }
  }

  /** Every tick as a step of its own. */
  private async single(symbol: string, from: number, to: number): Promise<Step[]> {
    return (await this.ticks!.read(symbol, from, to)).map(({ time, bid, ask }) => (
      { bar: { time, open: bid, high: bid, low: bid, close: bid, volume: 1 }, end: time, spread: ask - bid }
    ))
  }

  /** Less than a minute: only ticks can tell. */
  private async short(symbol: string, from: number, to: number): Promise<{ steps: Step[]; sure: boolean }> {
    if (from >= to) return { steps: [], sure: true }
    const known = await this.ticks?.covers(symbol, from, to)
    return known ? { steps: await this.single(symbol, from, to), sure: true } : { steps: [], sure: false }
  }

  /** Whole candles between two moments, with smaller ones at both ends. */
  private async cover(symbol: string, size: number, from: number, to: number): Promise<Step[]> {
    if (size < 0 || from >= to) return []
    const tf = order[size]!
    const start = startOfMinutes(minutes[tf])
    const a = start(from) === from ? from : start(from) + minutes[tf] * 60
    const b = start(to)
    if (a >= b) return this.cover(symbol, size - 1, from, to)
    const bars = await this.read(symbol, tf, a, b)
    return [...await this.cover(symbol, size - 1, from, a), ...bars.map((bar) => ({ bar, end: end(bar, tf) })), ...await this.cover(symbol, size - 1, b, to)]
  }

  /** Whether the smallest candles there are at `at` begin or end right there. */
  private async told(symbol: string, at: number): Promise<boolean> {
    for (const tf of order.slice(0, 7)) {
      const before = (await this.last(symbol, tf, at, 1))[0]
      if (!before || at - end(before, tf) > 5 * 86_400) continue
      const start = startOfMinutes(minutes[tf])(at)
      if (start === at) return true
      // Nothing is lost if there was no price in that candle.
      return (await this.read(symbol, tf, start, start + minutes[tf] * 60)).length === 0
    }
    return false
  }

  /** The last price at `at`. */
  async price(symbol: string, at: number): Promise<number | null> {
    for (const tf of ['M1', 'M15', 'H1', 'D1'] as const) {
      const bar = (await this.last(symbol, tf, at, 1))[0]
      // Of an old time the small candles are missing.
      if (bar && (tf === 'D1' || at - end(bar, tf) < 5 * 86_400)) return bar.close
    }
    return null
  }
}
