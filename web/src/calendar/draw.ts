import type { Chart, Label, Segment, StudyContent } from '../chart/api'
import { theme } from '../chart/view'
import { startOfMinutes } from '../core/aggregate'
import { stepOf } from '../core/frames'
import type { Release } from './news'
import { newsFor } from './news'

const day = 86_400_000
/** Names would cover the candles if there were more. */
const mostNames = 40

/** Whether a Saturday or Sunday lies between, which most charts leave out. */
const overWeekend = (from: number, to: number) => {
  for (let d = Math.floor(from / day); d <= Math.floor(to / day); d++) if ((d + 3) % 7 >= 5) return true
  return false
}

/**
 * An upright line per release, on the clock of the broker. `offset` is how far
 * that is ahead of UTC, in seconds.
 */
export function linesOf(releases: readonly Release[], { market, bars }: Pick<Chart, 'market' | 'bars'>, lines: 'high' | 'medium' | 'off', offset: number | null): StudyContent {
  // Days have figures all the time.
  if (lines === 'off' || offset === null || bars.length === 0 || stepOf(market.timeframe) >= day) return { start: 0 }
  const [first, last] = [bars.time(0), bars.time(bars.length - 1)]
  const begin = startOfMinutes(stepOf(market.timeframe) / 60_000)
  const at = new Map<number, Release[]>()
  for (const r of newsFor(market.symbol, releases, lines)) {
    const time = r.at + offset * 1000
    if (time < first || (time > last && overWeekend(last, time))) continue
    const slot = begin(time / 1000) * 1000
    at.set(slot, [...(at.get(slot) ?? []), r])
  }
  const segments: Segment[] = []
  const labels: Label[] = []
  for (const [time, all] of at) {
    const high = all.find((r) => r.impact === 'high')
    const color = high ? theme.danger : theme.warn
    const i = Math.max(0, bars.find(time))
    const y = bars.close(i)
    segments.push({ bars: false, overlay: true, x1: time, x2: time, y1: y, y2: y * 1.001 || 1, extend: 'both', color: `${color}8c`, style: 'dashed', width: 1 })
    const main = high ?? all[0]!
    labels.push({
      bars: false, overlay: true, x: time, y: bars.low(i), yloc: 'price', text: `${main.currency} ${main.title}${all.length > 1 ? ` +${all.length - 1}` : ''}`,
      style: 'label_up', color: null, textColor: color, size: 'tiny', align: 'center', bold: false, tooltip: all.map((r) => `${r.currency} ${r.title}`).join('\n'),
    })
  }
  return { start: first, lines: segments, labels: labels.slice(-mostNames) }
}
