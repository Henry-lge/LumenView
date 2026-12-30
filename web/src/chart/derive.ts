// Other views of the same candles: Heikin Ashi, and charts that follow the
// price instead of the clock. They are only drawn. Whoever computes with
// candles keeps getting those of the server.

import type { Bars, Colors, Segment, StudyContent, Values } from './api'
import { BarStore } from './bars'
import type { ChartStyle } from './look'

export interface Derived {
  bars: BarStore
  /** For each bar the last candle in it. null: one for each candle. */
  source: number[] | null
  /** Only for Kagi: whether a line begins thick, and the price where that changes. */
  strokes: { thick: boolean; turn: number }[]
  /** The first candle that is in a bar, if there are older ones. */
  begin?: number
}

/** How far a candle usually goes, as a round number. */
export function usualBox(bars: Bars, digits: number): number {
  const least = 10 ** -digits
  let sum = 0
  let count = 0
  for (let i = Math.max(1, bars.length - 200); i < bars.length; i++) {
    sum += Math.max(bars.high(i), bars.close(i - 1)) - Math.min(bars.low(i), bars.close(i - 1))
    count++
  }
  const mean = count ? sum / count : 0
  if (!(mean > least)) return least
  const power = 10 ** Math.floor(Math.log10(mean))
  const nice = [1, 2, 5, 10].map((m) => m * power).reduce((a, b) => (Math.abs(b - mean) < Math.abs(a - mean) ? b : a))
  return Number(Math.max(least, nice).toFixed(digits))
}

/** Collects bars. Several of one candle get times a millisecond apart, so each can be found again. */
class Rows {
  readonly rows: number[] = []
  readonly source: number[] = []
  private volume = 0

  constructor(private bars: Bars, private digits: number) {}

  /** The volume of a candle goes to the next bar. */
  count(i: number) {
    this.volume += this.bars.volume(i)
  }

  add(i: number, open: number, high: number, low: number, close: number) {
    const { length } = this.rows
    const time = Math.max(this.bars.time(i), length ? this.rows[length - 6]! + 1 : 0)
    const r = (v: number) => Number(v.toFixed(this.digits + 1))
    this.rows.push(time, r(open), r(high), r(low), r(close), this.volume)
    this.source.push(i)
    this.volume = 0
  }

  /** Lets the newest bar go on. */
  grow(i: number, high: number, low: number, close: number) {
    const at = this.rows.length - 6
    this.rows[at + 2] = high
    this.rows[at + 3] = low
    this.rows[at + 4] = close
    this.rows[at + 5]! += this.volume
    this.source[this.source.length - 1] = i
    this.volume = 0
  }

  done(strokes: Derived['strokes'] = []): Derived {
    // What came after the last change still belongs to it.
    if (this.volume) this.rows[this.rows.length - 1]! += this.volume
    if (this.source.length) this.source[this.source.length - 1] = this.bars.length - 1
    const bars = new BarStore()
    bars.fill(this.rows)
    return { bars, source: this.source, strokes }
  }
}

function heikinAshi(real: Bars): Derived {
  const rows = new Float64Array(real.length * 6)
  let [open, close] = [0, 0]
  for (let i = 0; i < real.length; i++) {
    open = i ? (open + close) / 2 : (real.open(i) + real.close(i)) / 2
    close = (real.open(i) + real.high(i) + real.low(i) + real.close(i)) / 4
    rows.set([real.time(i), open, Math.max(real.high(i), open, close), Math.min(real.low(i), open, close), close, real.volume(i)], i * 6)
  }
  const bars = new BarStore()
  bars.fill(rows)
  return { bars, source: null, strokes: [] }
}

/** Bricks lie on multiples of the box, so older candles do not move them. */
function renko(real: Bars, box: number, digits: number): Derived {
  const out = new Rows(real, digits)
  let low = Math.floor(real.close(0) / box + 1e-9)
  out.count(0)
  const rises = real.close(0) >= real.open(0)
  out.add(0, (rises ? low : low + 1) * box, (low + 1) * box, low * box, (rises ? low + 1 : low) * box)
  for (let i = 1; i < real.length; i++) {
    out.count(i)
    const at = real.close(i) / box
    for (; at >= low + 2 - 1e-9; low++) out.add(i, (low + 1) * box, (low + 2) * box, (low + 1) * box, (low + 2) * box)
    for (; at <= low - 1 + 1e-9; low--) out.add(i, low * box, low * box, (low - 1) * box, (low - 1) * box)
  }
  return out.done()
}

/** Each bar goes equally far. Inside a candle the way is a guess: first against its direction. */
function range(real: Bars, box: number, digits: number): Derived {
  const out = new Rows(real, digits)
  let [open, high, low, close] = [real.open(0), real.open(0), real.open(0), real.open(0)]
  const tiny = box * 1e-9
  let running = -1
  for (let i = 0; i < real.length; i++) {
    out.count(i)
    const rises = real.close(i) >= real.open(i)
    for (const to of [real.open(i), rises ? real.low(i) : real.high(i), rises ? real.high(i) : real.low(i), real.close(i)]) {
      while (to > low + box + tiny || to < high - box - tiny) {
        const end = to > low + box + tiny ? low + box : high - box
        out.add(i, open, Math.max(high, end), Math.min(low, end), end)
        open = high = low = close = end
      }
      high = Math.max(high, to)
      low = Math.min(low, to)
      close = to
    }
    running = i
  }
  out.add(running, open, high, low, close)
  return out.done()
}

/** A line against the direction needs to break through the last three. */
function lineBreak(real: Bars, digits: number): Derived {
  const out = new Rows(real, digits)
  const lines: [number, number][] = [[real.open(0), real.close(0)]]
  const add = (i: number, open: number, close: number) => out.add(i, open, Math.max(open, close), Math.min(open, close), close)
  out.count(0)
  add(0, ...lines[0]!)
  for (let i = 1; i < real.length; i++) {
    out.count(i)
    const close = real.close(i)
    const [from, to] = lines[lines.length - 1]!
    const highest = Math.max(...lines.flat())
    const lowest = Math.min(...lines.flat())
    const rises = to >= from
    let next: [number, number] | null = null
    if (close > (rises ? to : highest)) next = [rises ? to : from, close]
    else if (close < (rises ? lowest : to)) next = [rises ? from : to, close]
    if (!next) continue
    lines.push(next)
    if (lines.length > 3) lines.shift()
    add(i, ...next)
  }
  return out.done()
}

/** One upright line for each direction. It turns once the price comes back by a box. */
function kagi(real: Bars, box: number, digits: number): Derived {
  const out = new Rows(real, digits)
  const strokes: Derived['strokes'] = []
  let from = real.open(0)
  let to = real.close(0)
  let rises = to >= from
  /** Where the lines before turned. */
  let [shoulder, waist] = [NaN, NaN]
  let thick = rises
  const stroke = () => {
    const turn = rises && !thick && to > shoulder ? shoulder : !rises && thick && to < waist ? waist : NaN
    strokes[out.source.length - 1] = { thick, turn }
    return Number.isFinite(turn) ? !thick : thick
  }
  out.count(0)
  out.add(0, from, Math.max(from, to), Math.min(from, to), to)
  let after = stroke()
  for (let i = 1; i < real.length; i++) {
    out.count(i)
    const close = real.close(i)
    if (rises ? close > to : close < to) {
      to = close
      out.grow(i, Math.max(from, to), Math.min(from, to), to)
    } else if (Math.abs(close - to) >= box * (1 - 1e-9)) {
      if (rises) shoulder = to
      else waist = to
      rises = !rises
      thick = after
      from = to
      to = close
      out.add(i, from, Math.max(from, to), Math.min(from, to), to)
    } else continue
    after = stroke()
  }
  return out.done(strokes)
}

/** Columns of X and O. Three boxes back begin the next column. */
function pointFigure(real: Bars, box: number, digits: number): Derived {
  const out = new Rows(real, digits)
  const up = (p: number) => Math.floor(p / box + 1e-9)
  const down = (p: number) => Math.ceil(p / box - 1e-9)
  let rises = real.close(0) >= real.open(0)
  let from = rises ? up(real.close(0)) : down(real.close(0))
  let to = from
  const edges = (): [number, number, number, number] => {
    const [high, low] = [(Math.max(from, to) + 0.5) * box, (Math.min(from, to) - 0.5) * box]
    return [rises ? low : high, high, low, rises ? high : low]
  }
  out.count(0)
  out.add(0, ...edges())
  for (let i = 1; i < real.length; i++) {
    out.count(i)
    const close = real.close(i)
    const further = rises ? up(close) : down(close)
    const back = rises ? down(close) : up(close)
    if (rises ? further > to : further < to) {
      to = further
      const [, high, low, end] = edges()
      out.grow(i, high, low, end)
    } else if (rises ? back <= to - 3 : back >= to + 3) {
      from = rises ? to - 1 : to + 1
      to = back
      rises = !rises
      out.add(i, ...edges())
    }
  }
  return out.done()
}

/** The volume a candle usually has, as a round number, or a `share` of it. The newest one still grows. */
export function usualVolume(bars: Bars, share = 1): number {
  let sum = 0
  const from = Math.max(0, bars.length - 201)
  for (let i = from; i < bars.length - 1; i++) sum += bars.volume(i)
  const mean = sum / Math.max(1, bars.length - 1 - from) / share
  if (!(mean > 1)) return 1
  const power = 10 ** Math.floor(Math.log10(mean))
  return Math.round([1, 1.5, 2, 3, 5, 7.5, 10].map((m) => m * power).reduce((a, b) => (Math.abs(b - mean) < Math.abs(a - mean) ? b : a)))
}

const day = 86_400_000

/**
 * A bar ends with the minute that brings its volume to `size`: no candle tells
 * what was traded at which price within a minute. Each day begins with a new
 * bar, so older minutes do not move the bars of the days after them.
 */
export function volumeBars(minutes: Bars, size: number, real: Bars): Derived | null {
  const { length } = minutes
  if (length === 0 || real.length === 0) return null
  const dayOf = (i: number) => Math.floor(minutes.time(i) / day)
  // The first day may lack its begin.
  let first = 0
  while (first < length && dayOf(first) === dayOf(0)) first++
  if (first === length) first = 0
  const rows: number[] = []
  const source: number[] = []
  let at = Math.max(0, real.find(minutes.time(first)))
  const begin = at
  let open = false
  for (let i = first; i < length; i++) {
    if (i > first && dayOf(i) !== dayOf(i - 1)) open = false
    if (!open) rows.push(minutes.time(i), minutes.open(i), minutes.high(i), minutes.low(i), minutes.close(i), 0)
    const row = rows.length - 6
    rows[row + 2] = Math.max(rows[row + 2]!, minutes.high(i))
    rows[row + 3] = Math.min(rows[row + 3]!, minutes.low(i))
    rows[row + 4] = minutes.close(i)
    rows[row + 5]! += minutes.volume(i)
    while (at + 1 < real.length && real.time(at + 1) <= minutes.time(i)) at++
    source[row / 6] = at
    open = rows[row + 5]! < size
  }
  source[source.length - 1] = real.length - 1
  const bars = new BarStore()
  bars.fill(rows)
  return { bars, source, strokes: [], begin }
}

/** null for the styles that show the candles as they are. */
export function derive(real: Bars, style: ChartStyle, box: number, digits: number): Derived | null {
  if (real.length === 0) return null
  switch (style) {
    case 'heikinAshi': return heikinAshi(real)
    case 'renko': return renko(real, box, digits)
    case 'range': return range(real, box, digits)
    case 'lineBreak': return lineBreak(real, digits)
    case 'kagi': return kagi(real, box, digits)
    case 'pointFigure': return pointFigure(real, box, digits)
    default: return null
  }
}

/**
 * Moves what a study shows from the candles to the bars drawn instead. Each
 * bar gets the value of its last candle.
 */
export function resample(content: StudyContent, start: number, real: Bars, shown: Bars, source: number[], begin = 0): StudyContent {
  const last = real.length - 1
  const place = (bar: number) => {
    const i = bar + start
    if (i < begin) return i - begin
    if (i > last) return shown.length - 1 + i - last
    // The first bar that holds this candle.
    let [low, high] = [0, source.length - 1]
    while (low < high) {
      const middle = (low + high) >> 1
      if (source[middle]! >= i) high = middle
      else low = middle + 1
    }
    return low
  }
  const values = (v: Values): Values => source.map((i) => v[i - start] ?? NaN)
  const colors = (c: Colors): Colors => ({ palette: c.palette, at: source.map((i) => c.at[i - start] ?? -1) })
  const some = (c: Colors | null) => c && colors(c)
  const segment = (l: Segment): Segment => (l.bars ? { ...l, x1: place(l.x1), x2: place(l.x2) } : l)
  return {
    ...content,
    start: shown.time(0),
    plots: content.plots?.map((p) => {
      if (p.kind === 'shape') return { ...p, marks: p.marks.map((m) => ({ ...m, bar: place(m.bar) })) }
      if ('open' in p) {
        return {
          ...p, open: values(p.open), high: values(p.high), low: values(p.low), close: values(p.close),
          colors: some(p.colors), wicks: some(p.wicks), borders: some(p.borders),
        }
      }
      return { ...p, values: values(p.values), colors: some(p.colors) }
    }),
    fills: content.fills?.map((f) => ({
      ...f, colors: some(f.colors),
      gradient: f.gradient && {
        top: values(f.gradient.top), bottom: values(f.gradient.bottom),
        topColors: colors(f.gradient.topColors), bottomColors: colors(f.gradient.bottomColors),
      },
    })),
    backgrounds: content.backgrounds?.map((t) => ({ ...t, colors: colors(t.colors) })),
    barColors: content.barColors?.map((t) => ({ ...t, colors: colors(t.colors) })),
    lines: content.lines?.map(segment),
    linefills: content.linefills?.map((f) => ({ ...f, a: segment(f.a), b: segment(f.b) })),
    strips: content.strips?.map((s) => ({ ...s, from: place(s.from), to: place(s.to) })),
    areas: content.areas?.map((a) => ({ ...a, left: place(a.left), right: place(a.right) })),
    boxes: content.boxes?.map((b) => (b.bars ? { ...b, left: place(b.left), right: place(b.right) } : b)),
    labels: content.labels?.map((l) => (l.bars ? { ...l, x: place(l.x) } : l)),
    polylines: content.polylines?.map((p) => (p.bars ? { ...p, points: p.points.map(([x, y]): [number, number] => [place(x), y]) } : p)),
  }
}
