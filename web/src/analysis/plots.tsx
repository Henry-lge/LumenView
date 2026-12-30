import type { ReactNode } from 'react'

// Small drawings of the cards. All are 328 wide, as a card in two columns is.

export const W = 328

export const path = (points: readonly (readonly [number, number])[]) => points.map(([x, y], i) => `${i ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`).join('')

export const Plot = ({ height, label, children }: { height: number; label: string; children: ReactNode }) => (
  <svg className="plot" viewBox={`0 0 ${W} ${height}`} role="img" aria-label={label}>{children}</svg>
)

/** Evenly over the width, from the smallest to the largest value. */
export function spread(values: readonly number[], height: number, pad = 6, width = W): [number, number][] {
  const [low, high] = [Math.min(...values), Math.max(...values)]
  return values.map((v, i) => [(i / Math.max(1, values.length - 1)) * width, pad + ((high - v) / (high - low || 1)) * (height - 2 * pad)])
}

export const Key = ({ items }: { items: [kind: string, text: string, line?: boolean][] }) => (
  <p className="key">{items.map(([kind, text, line]) => <span key={text}><i className={`${kind} ${line ? 'line' : ''}`} />{text}</span>)}</p>
)

/** From the middle to the right for more than nothing, otherwise to the left. */
export function Sides({ rows }: { rows: { name: string; value: number; text: string }[] }) {
  const most = Math.max(...rows.map((r) => Math.abs(r.value)), 1e-12)
  return (
    <dl className="sides">
      {rows.map(({ name, value, text }) => (
        <div key={name}><dt>{name}</dt><dd aria-hidden="true"><i className={value < 0 ? 'less' : ''} style={{ width: `${(Math.abs(value) / most) * 50}%` }} /></dd><dd>{text}</dd></div>
      ))}
    </dl>
  )
}

/** For what the broker does not tell. */
export const Absent = ({ name, text, hint }: { name: string; text: string; hint: string }) => (
  <div className="gauge absent" title={hint}><svg viewBox="0 0 80 42" aria-hidden="true"><path d="M10 38A30 30 0 0 1 70 38" /></svg><b>{text}</b><small>{name}</small></div>
)

/** A half circle, filled from the left. */
export function Gauge({ name, share, text, strong }: { name: string; share: number; text: string; strong: boolean }) {
  const angle = Math.PI * (1 - Math.min(1, Math.max(0.02, share)))
  return (
    <div className="gauge">
      <svg viewBox="0 0 80 42" aria-hidden="true"><path d="M10 38A30 30 0 0 1 70 38" className="rest" /><path d={`M10 38A30 30 0 0 1 ${(40 + 30 * Math.cos(angle)).toFixed(1)} ${(38 - 30 * Math.sin(angle)).toFixed(1)}`} className={strong ? 'warn' : ''} /></svg>
      <b>{text}</b><small>{name}</small>
    </div>
  )
}
