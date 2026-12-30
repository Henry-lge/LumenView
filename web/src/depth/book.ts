import { bidShare } from '../alarms/depth'
// The order book of the broker as the program sends it, and what can be read
// from it. Nothing of the screen is in here, so that it can be tested.

/** `size` has no unit: nobody has confirmed yet what the broker counts. */
export interface Step { price: number; size: number }

/** Only with 'live' the steps are certain. In all other states there are none. */
export type DepthState = 'waiting' | 'live' | 'unknown' | 'refused'

/** The best price first. Bid and ask may be the same, and one side may be empty. */
export interface Depth {
  symbol: string
  state: DepthState
  bids: Step[]
  asks: Step[]
  /** On the server's clock, in milliseconds. */
  time: number | null
  receivedAt: number | null
  corrected: number
}

/** Holds until the next one. Not `known`: nobody knows the book until the next one that is. */
export interface DepthMoment {
  /** In UTC, only to ask for what came later. */
  at: number
  /** On the server's clock like the candles, in milliseconds. */
  time: number
  known: boolean
  bids: Step[]
  asks: Step[]
}

export type BookSide = 'buy' | 'sell'

/** The program keeps no more than this. */
export const longest = 3_600_000

/** What was there with what came. null: it does not follow on it, so everything has to be asked for again. */
export function joined(old: readonly DepthMoment[], got: readonly DepthMoment[]): DepthMoment[] | null {
  const last = old.at(-1)
  if (!last) return [...got]
  // The answer begins with what held at the time asked for. Otherwise the program began anew in between.
  if (!got[0] || got[0].at > last.at) return null
  const all = [...old.filter((m) => m.at < got[0]!.at), ...got]
  const from = all.at(-1)!.at - longest
  const first = all.findIndex((m, i) => m.at >= from || (all[i + 1]?.at ?? Infinity) > from)
  return all.slice(Math.max(0, first))
}

/** The sizes of the steps in rows of `step`, by the number of the row. */
export function byRow(steps: readonly Step[], step: number): Map<number, number> {
  const rows = new Map<number, number>()
  for (const { price, size } of steps) {
    const row = Math.round(price / step)
    rows.set(row, (rows.get(row) ?? 0) + size)
  }
  return rows
}

/** A moment with its end. */
interface Span extends DepthMoment { end: number }
function spansOf(moments: readonly DepthMoment[], until: number): Span[] {
  const from = until - longest
  return moments.flatMap((m, i) => {
    const [time, end] = [Math.max(from, m.time), Math.min(until, moments[i + 1]?.time ?? until)]
    return end > time ? [{ ...m, time, end }] : []
  })
}

// Walls. Both numbers are a rule of thumb and measured nowhere, so the user can change them.

export interface WallRule {
  /** So many times the usual size at the same place of the book makes a wall. */
  times: number
  /** So long it has to stand. */
  minutes: number
}
export const usualWalls: WallRule = { times: 3, minutes: 1 }
export const wallRange: Record<keyof WallRule, [number, number]> = { times: [1.5, 50], minutes: [0, 60] }
export function readWalls(value: unknown): WallRule {
  const x = (typeof value === 'object' && value !== null ? value : {}) as Partial<Record<keyof WallRule, unknown>>
  const read = (k: keyof WallRule) => { const v = x[k]; return typeof v === 'number' && v >= wallRange[k][0] && v <= wallRange[k][1] ? v : usualWalls[k] }
  return { times: read('times'), minutes: read('minutes') }
}

export interface Wall {
  side: BookSide
  price: number
  /** Since when it stands without a gap. */
  from: number
  to: number
  size: number
  /** It is still there. */
  stands: boolean
  /** It was there already when the recording began. */
  atLeast: boolean
}

/** The usual size of the best step, of the second and so on: the median over time and both sides. */
export function usualSizes(moments: readonly DepthMoment[], until: number): number[] {
  const spans = spansOf(moments, until)
  if (spans.length === 0) return []
  const begin = spans[0]!.time
  const every = Math.max(1000, (until - begin) / 360)
  const places: number[][] = []
  let i = 0
  for (let t = begin; t < until; t += every) {
    while (spans[i + 1] && spans[i + 1]!.time <= t) i++
    const s = spans[i]!
    if (!s.known) continue
    for (const side of [s.bids, s.asks]) side.forEach((x, k) => (places[k] ??= []).push(x.size))
  }
  // Of two in the middle the smaller one, so that a wall that always stands on one side is not the usual.
  return places.map((all) => all.sort((a, b) => a - b)[(all.length - 1) >> 1]!)
}

/** All walls that stood long enough, those of before as well. */
export function wallsOf(moments: readonly DepthMoment[], until: number, rule = usualWalls): Wall[] {
  const usual = usualSizes(moments, until)
  const spans = spansOf(moments, until)
  const begin = spans.find((s) => s.known)?.time ?? 0
  const walls: Wall[] = []
  let standing = new Map<string, Wall>()
  const close = (w: Wall, to: number, stands: boolean) => {
    if (to - w.from >= rule.minutes * 60_000) walls.push({ ...w, to, stands })
  }
  for (const s of spans) {
    const next = new Map<string, Wall>()
    // Nobody knows whether it stood during a gap, so afterwards the time begins anew.
    if (s.known) {
      for (const side of ['buy', 'sell'] as const) {
        ;(side === 'buy' ? s.bids : s.asks).forEach(({ price, size }, k) => {
          if (!(usual[k]! > 0) || size < rule.times * usual[k]!) return
          const key = `${side} ${price}`
          const old = standing.get(key)
          next.set(key, old ? { ...old, size } : { side, price, from: s.time, to: s.time, size, stands: false, atLeast: s.time === begin })
        })
      }
    }
    for (const [key, w] of standing) if (!next.has(key)) close(w, s.time, false)
    standing = next
  }
  standing.forEach((w) => close(w, until, true))
  return walls
}

export interface HeatCell {
  from: number
  to: number
  row: number
  size: number
  wall: boolean
  /** How long something was there, in milliseconds. */
  there: number
}
export interface Heatmap {
  /** The height of a row as a price. */
  step: number
  /** Before this nothing is known. */
  since: number
  until: number
  /** The recording began that long ago that its beginning is gone. */
  full: boolean
  cells: HeatCell[]
  /** Nearly all cells are smaller, so the colours go up to here. */
  strong: number
}

const slot = 120_000

/** The smallest distance between two steps, for symbols whose prices move in larger ones than their digits tell. */
function apart(moments: readonly DepthMoment[]): number {
  let least = Infinity
  for (const m of moments) {
    for (const side of [m.bids, m.asks]) for (let i = 1; i < side.length; i++) least = Math.min(least, Math.abs(side[i]!.price - side[i - 1]!.price))
  }
  return Number.isFinite(least) ? Number(least.toPrecision(6)) : 0
}

/** The average size in each two minutes and row, about two candles of M1. A cell ends where a gap begins. null while nothing is known. */
export function heatmapOf(moments: readonly DepthMoment[], until: number, usualStep: number, walls = wallsOf(moments, until)): Heatmap | null {
  const spans = spansOf(moments, until)
  const since = spans.find((s) => s.known)?.time
  if (since === undefined) return null
  const step = Math.max(usualStep, apart(moments))
  const cells: HeatCell[] = []
  const wallRows = walls.map((w) => ({ row: Math.round(w.price / step), from: w.from, to: w.to }))
  let part: { from: number; to: number; rows: Map<number, { sum: number; there: number }> } | null = null
  const close = () => {
    if (!part) return
    const { from, to, rows } = part
    for (const [row, { sum, there }] of rows) {
      const wall = wallRows.some((w) => w.row === row && Math.min(w.to, to) - Math.max(w.from, from) >= (to - from) / 2)
      cells.push({ from, to, row, size: sum / (to - from), wall, there })
    }
    part = null
  }
  for (const s of spans) {
    if (!s.known) {
      close()
      continue
    }
    const rows = byRow([...s.bids, ...s.asks], step)
    for (let from = s.time; from < s.end;) {
      const to = Math.min(s.end, (Math.floor(from / slot) + 1) * slot)
      if (part && Math.floor(part.from / slot) !== Math.floor(from / slot)) close()
      part ??= { from, to, rows: new Map() }
      part.to = to
      for (const [row, size] of rows) {
        const old = part.rows.get(row)
        part.rows.set(row, { sum: (old?.sum ?? 0) + size * (to - from), there: (old?.there ?? 0) + to - from })
      }
      from = to
    }
  }
  close()
  return { step, since, until, full: until - since >= longest - 1000, cells, strong: strongOf(cells, 0.95) }
}

function strongOf(cells: readonly HeatCell[], share: number): number {
  const sizes = cells.filter((c) => !c.wall).map((c) => c.size).sort((a, b) => a - b)
  return sizes[Math.floor((sizes.length - 1) * share)] ?? 0
}

export interface HeatFilter {
  /** Only the largest cells, in percent of all. */
  only: number
  /** Only what was there that long without a break. */
  minutes: number
  /** Also what was probably withdrawn. */
  gone: boolean
  /** The colours go up to what nearly all cells reach, otherwise up to the largest. */
  contrast: boolean
}
export const noFilter: HeatFilter = { only: 100, minutes: 0, gone: true, contrast: true }
/** Whether it hides anything. */
export const isFiltered = (f: HeatFilter) => f.only < 100 || f.minutes > 0 || !f.gone

/** Shorter than this it only flickered. */
const flicker = 10_000

/**
 * What vanished before the price was there, by row. Only a near thing: the
 * book does not tell why a size is gone. What left the part of the book that
 * the broker sends, or vanished during a gap, does not count.
 */
export function withdrawnOf(moments: readonly DepthMoment[], until: number, step: number): Map<number, { from: number; to: number }[]> {
  const found = new Map<number, { from: number; to: number }[]>()
  const standing = { buy: new Map<number, { from: number; gone: number | null }>(), sell: new Map<number, { from: number; gone: number | null }>() }
  for (const s of spansOf(moments, until)) {
    for (const side of ['buy', 'sell'] as const) {
      const all = standing[side]
      if (!s.known) {
        all.clear()
        continue
      }
      const steps = side === 'buy' ? s.bids : s.asks
      const rows = byRow(steps, step)
      const [best, last] = steps.length ? [Math.round(steps[0]!.price / step), Math.round(steps.at(-1)!.price / step)] : [NaN, NaN]
      const [low, high] = [Math.min(best, last), Math.max(best, last)]
      for (const [row, x] of all) {
        if (rows.has(row)) x.gone = null
        // The price came, or nobody knows what is there now.
        else if (!(row >= low && row <= high)) all.delete(row)
        else {
          x.gone ??= s.time
          if (s.end - x.gone < flicker) continue
          found.set(row, [...(found.get(row) ?? []), { from: x.from, to: x.gone }])
          all.delete(row)
        }
      }
      for (const row of rows.keys()) if (!all.has(row)) all.set(row, { from: s.time, gone: null })
    }
  }
  return found
}

/** What is left of a heatmap. Walls have a rule of their own and stay, unless they were withdrawn. */
export function filtered(map: Heatmap, f: HeatFilter, withdrawn: ReturnType<typeof withdrawnOf> | null): Heatmap {
  const sizes = map.cells.map((c) => c.size).sort((a, b) => b - a)
  const least = f.only < 100 && sizes.length > 0 ? sizes[Math.max(1, Math.ceil((sizes.length * f.only) / 100)) - 1]! : 0
  let cells = map.cells.filter((c) => c.wall || c.size >= least)
  if (!f.gone && withdrawn) {
    cells = cells.filter((c) => !withdrawn.get(c.row)?.some((x) => Math.min(x.to, c.to) - Math.max(x.from, c.from) >= c.there / 2))
  }
  if (f.minutes > 0) {
    const rows = new Map<number, HeatCell[]>()
    for (const c of cells) rows.set(c.row, [...(rows.get(c.row) ?? []), c])
    const keep = new Set<HeatCell>()
    for (const all of rows.values()) {
      let run: HeatCell[] = []
      const close = () => {
        const long = run.reduce((sum, c) => sum + c.there, 0) >= f.minutes * 60_000
        for (const c of run) if (long || c.wall) keep.add(c)
      }
      for (const c of all) {
        if (run.length > 0 && run.at(-1)!.to !== c.from) {
          close()
          run = []
        }
        run.push(c)
      }
      close()
    }
    cells = cells.filter((c) => keep.has(c))
  }
  return { ...map, cells, strong: strongOf(cells, f.contrast ? 0.95 : 1) }
}

/** The share of the buyers among the best steps, in percent. */
export const buyers = ({ bids, asks }: Pick<DepthMoment, 'bids' | 'asks'>, steps?: number): number | null => {
  const volumes = (side: Step[]) => side.map((x) => ({ price: x.price, volume: x.size }))
  return bidShare({ bids: volumes(bids), asks: volumes(asks) }, steps)
}

/** The sum of all steps of one side whose size is between the two. 0: no limit. */
export function sumOf(side: readonly Step[], from: number, to: number): number {
  const [low, high] = to > 0 ? [Math.min(from, to), Math.max(from, to)] : [from, Infinity]
  return side.reduce((sum, x) => (x.size >= low && x.size <= high ? sum + x.size : sum), 0)
}

/** The average over the time of each candle. null where nothing was known. */
export function perBar(moments: readonly DepthMoment[], until: number, bars: { length: number; time(i: number): number; find(time: number): number }, of: (m: DepthMoment) => number | null): (number | null)[] {
  const values: (number | null)[] = Array.from({ length: bars.length }, () => null)
  const spans = spansOf(moments, until)
  if (spans.length === 0) return values
  let i = Math.max(0, bars.find(spans[0]!.time))
  let [sum, time] = [0, 0]
  const close = () => {
    if (time > 0 && i < values.length) values[i] = sum / time
    sum = time = 0
  }
  for (const s of spans) {
    const value = s.known ? of(s) : null
    for (let from = s.time; from < s.end && i < bars.length;) {
      const next = i + 1 < bars.length ? bars.time(i + 1) : Infinity
      if (from >= next) {
        close()
        i++
        continue
      }
      const to = Math.min(s.end, next)
      if (value !== null && to > bars.time(i)) {
        sum += value * (to - from)
        time += to - from
      }
      from = to
    }
  }
  close()
  return values
}

/** From 0 to `tones` - 1. */
export const toneOf = (size: number, strong: number, tones: number) => (strong > 0 ? Math.min(tones - 1, Math.floor((size / strong) * tones)) : 0)
