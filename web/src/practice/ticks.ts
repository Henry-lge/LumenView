import type { Bar, ImportedTimes, RecordedDay, Recording } from '../api'

// The ticks for the replay: those that LumenView recorded itself, and where it
// has none, those from files that the user imported. Times are in seconds on
// the server's clock, like in the tape. Servers tell whole seconds only, so the
// ticks of one second are spread over it: every tick has a moment of its own,
// and all of them come after the candle that ended there. Files tell
// milliseconds, so there the ticks of one millisecond are spread over that.

/** `time` lies within the second or the millisecond that was told. */
export interface Tick { time: number; bid: number; ask: number }

/** 'import': from a file, so with prices that are not the broker's. */
export type Origin = 'own' | 'import'

export interface Recorder {
  /** Everything that there is of a symbol, day by day. */
  days(symbol: string): Promise<RecordedDay[]>
  /** The newest ticks in a time. Milliseconds. */
  ticks(symbol: string, from: number, to: number): Promise<Recording>
  /** The same for imported files. */
  importedTimes?(symbol: string): Promise<ImportedTimes>
  importedTicks?(symbol: string, from: number, to: number): Promise<Recording>
}

/** A time without a gap, its end exclusive. */
export interface Span { from: number; to: number }
/** All of it from one origin. */
export interface Part extends Span { origin: Origin }

/** What there is of one day, seen from a moment in it. */
export interface DayTicks {
  /** Midnight before the moment. */
  day: number
  /** The times of this day without a gap. One after another without a pause if only the origin changes. */
  parts: Part[]
  /** Times on this day between two parts. */
  gaps: number
  count: number
  /** Those up to the moment. */
  passed: number
  /** Since when nothing is missing before the moment. null: there are none at it. */
  since: number | null
  /** Whether there is anything before `since`. */
  earlier: boolean
  /** Where the ticks at the moment are from. */
  origin: Origin | null
  /** Imported ticks exist, but the broker's clock is not known, so they cannot be used. */
  unplaced: boolean
  /** The broker's clock was measured when the imported ticks are from. */
  certain: boolean
}

const hour = 3600
/** Hours of all symbols that are kept. */
const most = 200

const at = (all: Tick[], time: number) => {
  let [low, high] = [0, all.length]
  while (low < high) {
    const middle = (low + high) >> 1
    if (all[middle]!.time > time) high = middle
    else low = middle + 1
  }
  return low
}

/** Where nothing was missed. */
export function spansOf(days: RecordedDay[]): Span[] {
  const spans: Span[] = []
  let from: number | null = null
  let last = 0
  for (const d of days) {
    from ??= d.first
    for (const g of d.gaps) {
      if (g.from >= from) spans.push({ from, to: g.from })
      from = g.to
    }
    last = d.last
  }
  if (from !== null) spans.push({ from, to: last })
  // The last tick lies within its second.
  return spans.map((s) => ({ from: s.from / 1000, to: s.to / 1000 + 1 }))
}

/** The own ones, and the imported ones wherever those are missing. */
export function joined(own: Span[], imported: Span[]): Part[] {
  const out: Part[] = own.map((s) => ({ ...s, origin: 'own' }))
  for (const { from, to } of imported) {
    let at = from
    for (const o of own) {
      if (o.to <= at) continue
      if (o.from >= to) break
      if (o.from > at) out.push({ from: at, to: o.from, origin: 'import' })
      at = o.to
    }
    if (at < to) out.push({ from: at, to, origin: 'import' })
  }
  return out.sort((a, b) => a.from - b.from)
}

/** Parts that follow each other without a pause are one time without a gap. */
function closed(parts: Part[]): Span[] {
  const out: Span[] = []
  for (const { from, to } of parts) {
    const last = out.at(-1)
    if (last?.to === from) last.to = to
    else out.push({ from, to })
  }
  return out
}

interface Known { days: RecordedDay[]; parts: Part[]; spans: Span[]; unplaced: boolean; certain: boolean }

export class Ticks {
  private known = new Map<string, Promise<Known>>()
  private hours = new Map<string, Promise<Tick[]>>()

  constructor(private recorder: Recorder) {}

  /** What was recorded or imported meanwhile counts from now on. */
  renew() {
    this.known.clear()
    this.hours.clear()
  }

  private all(symbol: string): Promise<Known> {
    let known = this.known.get(symbol)
    if (!known) this.known.set(symbol, (known = this.look(symbol)))
    return known
  }

  private async look(symbol: string): Promise<Known> {
    // The replay works without a recording, too.
    const [days, files] = await Promise.all([
      this.recorder.days(symbol).catch(() => []),
      this.recorder.importedTimes?.(symbol).catch(() => null),
    ])
    const parts = joined(spansOf(days), (files?.spans ?? []).map(([from, to]) => ({ from: from / 1000, to: to / 1000 })))
    return { days, parts, spans: closed(parts), unplaced: files?.placed === false, certain: files?.certain ?? true }
  }

  /** The time without a gap that this moment lies in. */
  private async span(symbol: string, time: number): Promise<Span | null> {
    return (await this.all(symbol)).spans.find((s) => s.from <= time && time < s.to) ?? null
  }

  /** The day that a moment lies in. */
  async day(symbol: string, time: number): Promise<DayTicks> {
    const day = Math.floor(time / 86_400) * 86_400
    const { days, parts: all, spans, unplaced, certain } = await this.all(symbol)
    const parts = all.map((s) => ({ ...s, from: Math.max(s.from, day), to: Math.min(s.to, day + 86_400) })).filter((s) => s.from < s.to)
    const span = spans.find((s) => s.from <= time && time < s.to)
    // Of the files nobody has counted the ticks of a day of the broker.
    const count = parts.some((p) => p.origin === 'import') ? await this.count(symbol, day, day + 86_400) : days.find((d) => d.day === day * 1000)?.count ?? 0
    return {
      day, parts, count, passed: count > 0 ? await this.count(symbol, day, time) : 0, gaps: Math.max(0, closed(parts).length - 1),
      since: span?.from ?? null, earlier: span !== undefined && spans[0] !== span,
      origin: all.find((s) => s.from <= time && time < s.to)?.origin ?? null, unplaced, certain,
    }
  }

  /** Whether every tick between two moments is there. */
  async covers(symbol: string, from: number, to: number): Promise<boolean> {
    const span = await this.span(symbol, from)
    return span !== null && to <= span.to
  }

  private load(symbol: string, origin: Origin, begin: number): Promise<Tick[]> {
    const key = `${origin} ${symbol} ${begin}`
    let all = this.hours.get(key)
    if (!all) {
      const unit = origin === 'own' ? 1 : 0.001
      all = this.whole(symbol, origin, begin * 1000, (begin + hour) * 1000).then((ticks) => {
        const out: Tick[] = []
        for (let i = 0; i < ticks.length;) {
          let end = i + 1
          while (end < ticks.length && ticks[end]!.time === ticks[i]!.time) end++
          for (let k = i; k < end; k++) out.push({ time: ticks[k]!.time / 1000 + ((k - i + 1) / (end - i + 1)) * unit, bid: ticks[k]!.bid, ask: ticks[k]!.ask })
          i = end
        }
        return out
      })
      all.catch(() => this.hours.delete(key))
      if (this.hours.size >= most) this.hours.delete(this.hours.keys().next().value!)
    } else this.hours.delete(key)
    // The newest is the last to go.
    this.hours.set(key, all)
    return all
  }

  /** The ticks after `from` up to `to` piece by piece: `all.slice(begin, end)`. */
  private async pieces(symbol: string, from: number, to: number) {
    const wanted: { part: Part; h: number }[] = []
    for (const part of (await this.all(symbol)).parts) {
      if (part.to <= from || part.from > to) continue
      const last = Math.min(to, part.to)
      for (let h = Math.floor(Math.max(from, part.from) / hour) * hour; h <= last; h += hour) wanted.push({ part, h })
    }
    return Promise.all(wanted.map(async ({ part, h }) => {
      const all = await this.load(symbol, part.origin, h)
      return { all, begin: at(all, Math.max(from, part.from)), end: at(all, Math.min(to, part.to)) }
    }))
  }

  private count = async (symbol: string, from: number, to: number) => (await this.pieces(symbol, from, to)).reduce((sum, p) => sum + p.end - p.begin, 0)

  /** Also if there are more than fit into one answer. */
  private async whole(symbol: string, origin: Origin, from: number, to: number): Promise<Recording['ticks']> {
    const got = await (origin === 'own' ? this.recorder.ticks(symbol, from, to) : this.recorder.importedTicks!(symbol, from, to))
    const middle = Math.floor((from + to) / 2000) * 1000
    if (!got.more || middle <= from) return got.ticks
    return [...await this.whole(symbol, origin, from, middle), ...await this.whole(symbol, origin, middle, to)]
  }

  /** The ticks after `from` up to `to`. */
  async read(symbol: string, from: number, to: number): Promise<Tick[]> {
    const out: Tick[] = []
    for (const p of await this.pieces(symbol, from, to)) for (let i = p.begin; i < p.end; i++) out.push(p.all[i]!)
    return out
  }

  /** The next one, if none was missed until then. */
  async next(symbol: string, time: number): Promise<Tick | null> {
    const span = await this.span(symbol, time)
    if (!span) return null
    for (let h = Math.floor(time / hour) * hour; h < span.to; h += hour) {
      const found = (await this.pieces(symbol, Math.max(h, time), Math.min(h + hour, span.to))).find((p) => p.begin < p.end)
      if (found) return found.all[found.begin]!
    }
    return null
  }

  /** The last one at a moment, likewise. */
  async last(symbol: string, time: number): Promise<Tick | null> {
    const span = await this.span(symbol, time)
    if (!span) return null
    for (let h = Math.floor(time / hour) * hour; h + hour > span.from; h -= hour) {
      const found = (await this.pieces(symbol, Math.max(h, span.from), Math.min(h + hour, time))).findLast((p) => p.begin < p.end)
      if (found) return found.all[found.end - 1]!
    }
    return null
  }

  /** The candle of what happened after `from` up to `to`, `false` if some of it was not recorded. */
  async bar(symbol: string, from: number, to: number): Promise<Bar | null | false> {
    if (!(await this.covers(symbol, from, to))) return false
    const all = await this.read(symbol, from, to)
    if (all.length === 0) return null
    const bids = all.map((t) => t.bid)
    return {
      time: Math.floor(from), open: bids[0]!, high: bids.reduce((a, b) => Math.max(a, b)), low: bids.reduce((a, b) => Math.min(a, b)),
      close: bids.at(-1)!, volume: all.length,
    }
  }
}
