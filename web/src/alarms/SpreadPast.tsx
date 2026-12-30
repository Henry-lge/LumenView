import { useEffect, useState } from 'react'
import { type SpreadPast as Past, spreads } from './ask'
import { pips } from '../analysis/words'
import { w } from './texts'

const [width, height, many] = [308, 70, 60]
const part = 4 * 60_000

/** How often it was so wide, where several parts in a row are one time. */
export const timesOver = (parts: readonly { ratio: number | null }[], times: number) =>
  parts.filter((p, i) => (p.ratio ?? 0) >= times && (parts[i - 1]?.ratio ?? 0) < times).length

/** The spread of the last hours, and what an alarm would have made of it. */
export function SpreadPast({ symbol, times }: { symbol: string; times: number | null }) {
  const [past, setPast] = useState<Past | null>(null)
  useEffect(() => {
    let on = true
    const load = () => void spreads(symbol).then((p) => on && setPast(p), () => {})
    load()
    const timer = setInterval(load, 15_000)
    return () => {
      on = false
      clearInterval(timer)
    }
  }, [symbol])
  if (!past?.usual || !times || past.parts.length === 0) return <p className="hint">{w.spreadUnknown}</p>
  const { usual, parts, unit } = past
  const limit = usual * times
  const most = Math.max(limit * 1.45, ...parts.map((p) => p.spread))
  const first = Math.floor(Date.now() / part) - many + 1
  const x = (time: number) => ((time / part - first) * width) / many
  const y = (spread: number) => height - (spread / most) * height
  const hours = Math.round((Date.now() - parts[0]!.time) / 3_600_000)
  return (
    <figure>
      <svg viewBox={`0 0 ${width} ${height}`} aria-hidden="true">
        {parts.map((p) => <rect key={p.time} className={(p.ratio ?? 0) >= times ? 'over' : ''} x={x(p.time) + 0.5} width={3.8} y={y(p.spread)} height={height - y(p.spread)} />)}
        <path d={`M0 ${y(limit)}H${width}`} />
        <text x={width / 2} y={y(limit) - 5}>{pips(Math.round(limit * 10) / 10, unit)}</text>
      </svg>
      <figcaption>{w.spreadPast(hours < 1 ? w.lastMinutes(Math.max(1, Math.round((Date.now() - parts[0]!.time) / 60_000))) : w.lastHours(hours), timesOver(parts, times))}</figcaption>
    </figure>
  )
}
