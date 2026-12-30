import { part } from './layout'
import type { Direction, Grade } from './types'
import { gradeNames, w } from './words'

// The drawings of the cards. They only place what the analysis says. Colour is
// left to the setup, everything else speaks through position and shape.

const ways: Record<Direction, string> = { up: 'M2 10 10 2M4 2h6v6', down: 'M2 2l8 8M10 4v6H4', flat: 'M1 6h10M7.500 2.500 11 6 7.500 9.500' }

export function Arrow({ way, label }: { way: Direction; label?: string }) {
  return <svg className="arrow" viewBox="0 0 12 12" role={label ? 'img' : undefined} aria-label={label} aria-hidden={!label}><path d={ways[way]} /></svg>
}

/** Like the bars of a phone's signal. */
export function Bars({ grade }: { grade: Grade | null }) {
  const full = grade ? { low: 1, normal: 2, high: 3 }[grade] : 0
  return (
    <svg className="bars" viewBox="0 0 19 12" role="img" aria-label={grade ? gradeNames[grade] : w.unknown}>
      {[0, 1, 2].map((i) => <rect key={i} className={i < full ? 'ink' : 'track'} x={i * 7} y={8 - i * 4} width={5} height={4 + i * 4} rx={1} />)}
    </svg>
  )
}

/** A bar filled up to `share`, with an optional mark on it. */
export function Meter({ share, mark, tone = '', label }: { share: number; mark?: number; tone?: string; label: string }) {
  return (
    <span className={`meter ${tone}`} role="img" aria-label={label}>
      <i style={{ width: `${part(share, 1) * 100}%` }} />
      {mark !== undefined && <b style={{ left: `${mark * 100}%` }} />}
    </span>
  )
}
