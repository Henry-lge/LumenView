import type { Bar } from '../api'
import { aggregate, startOfMinutes } from './aggregate'
import type { Timeframe } from './feed'

// The server only has nine timeframes. All others are made here from smaller candles.

/** A timeframe of the server or one made of it, such as M10, H2, W2 or MN3. Check with `readFrame`. */
export type Frame = `${'M' | 'H' | 'D' | 'W' | 'MN'}${number}`

type Unit = 'minute' | 'day' | 'week' | 'month'
interface Size { unit: Unit; count: number }

const minute = 60_000
const day = 1440 * minute
const units: Record<string, [Unit, number]> = { M: ['minute', 1], H: ['minute', 60], D: ['day', 1], W: ['week', 1], MN: ['month', 1] }
const server: [Timeframe, Size][] = [
  ['MN1', { unit: 'month', count: 1 }], ['W1', { unit: 'week', count: 1 }], ['D1', { unit: 'day', count: 1 }],
  ...([['H4', 240], ['H1', 60], ['M30', 30], ['M15', 15], ['M5', 5], ['M1', 1]] as const).map(([name, count]): [Timeframe, Size] => [name, { unit: 'minute', count }]),
]

function sizeOf(frame: string): Size | null {
  const [, letter, digits] = /^(MN|[MHDW])([1-9]\d{0,3})$/.exec(frame) ?? []
  if (!letter) return null
  const [unit, by] = units[letter]!
  return { unit, count: by * Number(digits) }
}

function nameOf({ unit, count }: Size): Frame {
  if (unit === 'minute') return count % 60 ? `M${count}` : `H${count / 60}`
  return `${unit === 'day' ? 'D' : unit === 'week' ? 'W' : 'MN'}${count}`
}

/** What someone typed or stored, with one name for each length: M120 is H2. null: there is no such timeframe. */
export function readFrame(value: unknown): Frame | null {
  if (typeof value !== 'string') return null
  const text = value.trim().toUpperCase()
  const size = sizeOf(/^\d+$/.test(text) ? `M${text}` : text)
  if (!size) return null
  const { unit, count } = size
  if (unit === 'minute' && count === 1440) return 'D1'
  // Days are not put together: with weekends in between, nobody could tell which belong to one candle.
  const most = { minute: 720, day: 1, week: 4, month: 12 }[unit]
  // Candles of months have to fit into a year.
  return count <= most && (unit !== 'month' || 12 % count === 0) ? nameOf(size) : null
}

const known = (frame: Frame): Size => sizeOf(frame) ?? { unit: 'minute', count: 60 }

/** The largest timeframe of the server whose candles make up this one. */
export function serverFrame(frame: Frame): Timeframe {
  const { unit, count } = known(frame)
  return server.find(([, s]) => s.unit === unit && count % s.count === 0)?.[0] ?? 'M1'
}

export const isOwn = (frame: Frame): boolean => serverFrame(frame) !== frame

/** How long a candle lasts, in milliseconds. Months differ, so theirs is only about right. */
export function stepOf(frame: Frame): number {
  const { unit, count } = known(frame)
  return count * { minute, day, week: 7 * day, month: 30.4375 * day }[unit]
}

/** 0 for all that do not count in months. */
export const monthsOf = (frame: Frame): number => {
  const { unit, count } = known(frame)
  return unit === 'month' ? count : 0
}

export function addMonths(time: number, months: number): number {
  const d = new Date(time)
  return Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + months, 1)
}

/** When a candle ends that began at `time`, in milliseconds. */
export function endOf(frame: Frame, time: number): number {
  const months = monthsOf(frame)
  if (months) return addMonths(time, months)
  const end = time + stepOf(frame)
  // Candles of minutes begin anew every midnight.
  return stepOf(frame) < day ? Math.min(end, (Math.floor(time / day) + 1) * day) : end
}

/** Tells when the candle begins that a time belongs to, both in seconds. */
export function startOf(frame: Frame): (time: number) => number {
  const { unit, count } = known(frame)
  if (unit === 'minute') return startOfMinutes(count)
  if (unit === 'month') {
    return (time) => {
      const d = new Date(time * 1000)
      return Date.UTC(d.getUTCFullYear(), d.getUTCMonth() - (d.getUTCMonth() % count), 1) / 1000
    }
  }
  // Weeks begin on Sunday, as those of MT5. 1 January 1970 was a Thursday.
  const length = (unit === 'week' ? 7 : 1) * count * 86_400
  const shift = unit === 'week' ? 4 * 86_400 : 0
  return (time) => Math.floor((time + shift) / length) * length - shift
}

/** Pine writes minutes without a unit, and D, W and M for the others. */
export function pineFrame(frame: Frame): string {
  const { unit, count } = known(frame)
  return unit === 'minute' ? String(count) : `${count}${unit === 'day' ? 'D' : unit === 'week' ? 'W' : 'M'}`
}

/** Our name for a timeframe a script asks for. */
export function fromPine(text: string): Frame | null {
  const [, digits, letter] = /^(\d*)([DWM]?)$/.exec(text) ?? []
  if (!digits && !letter) return null
  return readFrame(`${letter === 'M' ? 'MN' : letter || 'M'}${digits || 1}`)
}

export interface Candles<F> {
  history(symbol: string, timeframe: F, before: number, count: number): Promise<Bar[]>
  follow(symbol: string, timeframe: F, onBars: (bars: Bar[]) => void): () => void
}

/** The server sends no more candles at once. */
const most = 5000

/** Adds all other timeframes to a source that only has those of the server. */
export function withOwnFrames(source: Candles<Timeframe>): Candles<Frame> {
  return {
    async history(symbol, frame, before, count) {
      const small = serverFrame(frame)
      if (small === frame) return source.history(symbol, small, before, count)
      const start = startOf(frame)
      const wanted = Math.min(most, Math.ceil((count * stepOf(frame)) / stepOf(small)))
      let rows: Bar[] = []
      for (;;) {
        const got = await source.history(symbol, small, rows[0]?.time ?? before, wanted)
        const older = rows[0] ? got.filter((b) => b.time < rows[0]!.time) : got
        rows = [...older, ...rows]
        const out = aggregate(rows, start)
        // Nothing older, so nothing is missing at the begin.
        if (older.length === 0) return out
        // The first one may have begun before what came. It is there again with the next page.
        if (rows[0]!.time === out[0]!.time) return out
        if (out.length > 1) return out.slice(1)
      }
    },

    follow(symbol, frame, onBars) {
      const small = serverFrame(frame)
      if (small === frame) return source.follow(symbol, small, onBars)
      const start = startOf(frame)
      const step = stepOf(small) / 1000
      const each = Math.ceil(stepOf(frame) / stepOf(small))
      /** The small candles of the running one and of the one before it. */
      let rows: Bar[] = []
      let waiting: Bar[] = []
      let asking = false
      let ended = false

      const take = (bars: readonly Bar[]) => {
        const all = new Map(rows.map((b) => [b.time, b]))
        const oldest = rows[0]?.time ?? 0
        for (const b of bars) if (b.time >= oldest) all.set(b.time, b)
        rows = [...all.values()].sort((a, b) => a.time - b.time)
        const out = aggregate(rows, start)
        const changed = start(Math.max(oldest, Math.min(...bars.map((b) => b.time))))
        const kept = out.at(-2)?.time ?? out[0]?.time ?? 0
        rows = rows.filter((b) => b.time >= kept)
        const news = out.filter((b) => b.time >= changed)
        if (news.length) onBars(news)
      }

      /** At the start and after an interruption the small candles in between have to be fetched. */
      const ask = async (count: number) => {
        asking = true
        try {
          const got = await source.history(symbol, small, 0, Math.min(most, count))
          if (ended) return
          const first = got[0] ? start(got[0].time) : 0
          // The first one can be cut off.
          const cut = rows.length === 0 && got[0]?.time !== first
          const whole = cut ? got.filter((b) => start(b.time) !== first) : got
          if (whole.length) take(whole)
        } catch {
          // Signed out. The history of the chart tells that.
        } finally {
          asking = false
        }
        const late = waiting
        waiting = []
        if (!ended && late.length && rows.length) take(late)
      }

      const stop = source.follow(symbol, small, (bars) => {
        if (ended || bars.length === 0) return
        const last = rows.at(-1)?.time
        if (asking) return void waiting.push(...bars)
        if (last === undefined || bars[0]!.time > last + step) {
          waiting.push(...bars)
          const missing = last === undefined ? 0 : Math.ceil((bars.at(-1)!.time - last) / step)
          return void ask(missing + 2 * each + 1)
        }
        take(bars)
      })
      return () => {
        ended = true
        stop()
      }
    },
  }
}
