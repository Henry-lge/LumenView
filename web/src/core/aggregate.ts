import type { Bar } from '../api'

// Small candles make larger ones. Times are in seconds, as the core sends them.

/** One candle out of several that follow each other. null without any. */
export function merged(bars: readonly Bar[], time?: number): Bar | null {
  const first = bars[0]
  if (!first) return null
  const out = { ...first, time: time ?? first.time }
  for (const b of bars.slice(1)) {
    out.high = Math.max(out.high, b.high)
    out.low = Math.min(out.low, b.low)
    out.close = b.close
    out.volume += b.volume
  }
  return out
}

/** Larger candles. `startOf` tells for a time when its larger candle begins. */
export function aggregate(bars: readonly Bar[], startOf: (time: number) => number): Bar[] {
  const out: Bar[] = []
  let from = 0
  for (let i = 1; i <= bars.length; i++) {
    const start = startOf(bars[from]!.time)
    if (i < bars.length && startOf(bars[i]!.time) === start) continue
    out.push(merged(bars.slice(from, i), start)!)
    from = i
  }
  return out
}

/** When the candle of so many minutes begins, counted from midnight. Up to a day. */
export function startOfMinutes(minutes: number): (time: number) => number {
  const day = 86_400
  return (time) => {
    const midnight = Math.floor(time / day) * day
    return midnight + Math.floor((time - midnight) / (minutes * 60)) * minutes * 60
  }
}
