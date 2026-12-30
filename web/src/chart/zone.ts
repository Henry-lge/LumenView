// Candles carry the server's clock. The time axis can show another one.

/** 'server', 'local' or a name such as Europe/Berlin. */
export type Zone = string
export type Clock = (time: number) => number

export const zones = ['server', 'local', 'UTC', 'America/New_York', 'America/Chicago', 'Europe/London', 'Europe/Berlin', 'Asia/Dubai', 'Asia/Tokyo', 'Asia/Hong_Kong', 'Australia/Sydney']

const hour = 3_600_000
const formats = new Map<string, Intl.DateTimeFormat>()

/** How far a zone is ahead of UTC at a time, in milliseconds. */
export function ahead(zone: string, utc: number): number {
  let format = formats.get(zone)
  if (!format) {
    format = new Intl.DateTimeFormat('en-US', {
      timeZone: zone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric',
    })
    formats.set(zone, format)
  }
  const at = Object.fromEntries(format.formatToParts(utc).map((p) => [p.type, Number(p.value)]))
  return Date.UTC(at.year!, at.month! - 1, at.day!, at.hour!, at.minute!, at.second!) - Math.floor(utc / 1000) * 1000
}

export function readZone(value: unknown): Zone {
  if (typeof value !== 'string' || value === 'local') return value === 'local' ? value : 'server'
  try {
    if (value !== 'server') ahead(value, 0)
    return value
  } catch {
    return 'server'
  }
}

/** Most brokers end their day when New York closes, at 17 o'clock. Their clock follows the summer time there. */
const newYork = 'America/New_York'
const beforeNewYork = 7 * hour

/**
 * Turns times of the server into those of a zone. `offset` is how far the
 * server is ahead of UTC now, in seconds. The protocol does not tell how it
 * was before a change to summer time, so that is a guess from the offset.
 */
export function clockFor(zone: Zone, offset: number | null, now = Date.now()): Clock {
  if (zone === 'server' || offset === null) return (time) => time
  const wanted = zone === 'local' ? Intl.DateTimeFormat().resolvedOptions().timeZone : zone
  // The measured offset is some seconds off.
  const fixed = Math.round((offset * 1000) / (hour / 4)) * (hour / 4)
  const follows = ahead(newYork, now) + beforeNewYork === fixed
  const utcOf = (time: number) => {
    if (!follows) return time - fixed
    const there = time - beforeNewYork
    return there - ahead(newYork, there - ahead(newYork, there))
  }
  // Nothing changes within a quarter of an hour, and asking for each candle would be slow.
  const known = new Map<number, number>()
  return (time) => {
    const at = Math.floor(time / (hour / 4))
    let by = known.get(at)
    if (by === undefined) {
      const start = at * (hour / 4)
      const utc = utcOf(start)
      if (known.size > 50_000) known.clear()
      known.set(at, (by = utc + ahead(wanted, utc) - start))
    }
    return time + by
  }
}

/** The way back: the server's time for what a clock shows. */
export function serverTime(clock: Clock, shown: number): number {
  const first = shown - (clock(shown) - shown)
  return first - (clock(first) - shown)
}
