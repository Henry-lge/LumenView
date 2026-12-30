import { useState } from 'react'
import { t } from '../strings'
import type { InputSpec, Prepared, Value } from './protocol'
import { type Axis, countOf, type Goal, goals, valuesOf } from './search'

const w = t.pine.search

/** What can be searched: numbers without a list of choices. */
export const numeric = (script: Prepared) => script.inputs.filter((s) => (s.type === 'int' || s.type === 'float') && !s.options)

/** Around the value that is set now, in about ten steps. */
function around(spec: InputSpec, value: number): Axis {
  const whole = spec.type === 'int'
  const round = (x: number) => (whole ? Math.round(x) : Number(x.toPrecision(2)))
  const within = (x: number) => Math.min(spec.max ?? Infinity, Math.max(spec.min ?? -Infinity, x))
  const [from, to] = [within(round(value - Math.abs(value) / 2)), within(round(value + Math.abs(value) / 2))]
  return { key: spec.key, from, to: Math.max(from, to), step: Math.max(whole ? 1 : spec.step ?? 0, round((to - from) / 10)) || 1 }
}

const outside = (s: InputSpec, a: Axis) => a.from < (s.min ?? -Infinity) || a.to > (s.max ?? Infinity) || (s.type === 'int' && ![a.from, a.step].every(Number.isInteger))

export interface Aim { axes: Axis[]; goal: Goal; minTrades: number }

/** Which values to try and what counts as better, and the fields to set it. `count` is 0 while something is wrong. */
export function useAim(script: Prepared, inputs: Record<string, Value>, before: Aim | undefined) {
  const specs = numeric(script)
  const [axes, setAxes] = useState<Record<string, Axis>>(() => Object.fromEntries(specs.map((s) => [s.key, before?.axes.find((a) => a.key === s.key) ?? around(s, Number(inputs[s.key] ?? s.defval))])))
  const [chosen, setChosen] = useState<string[]>(() => before?.axes.map((a) => a.key) ?? specs.slice(0, 2).map((s) => s.key))
  const [goal, setGoal] = useState<Goal>(before?.goal ?? 'netProfit')
  const [minTrades, setMinTrades] = useState(before?.minTrades ?? 10)
  const own = specs.filter((s) => chosen.includes(s.key)).map((s) => axes[s.key]!)
  const bad = own.filter((a) => valuesOf(a).length === 0 || outside(specs.find((s) => s.key === a.key)!, a))
  const fields = (
    <>
      <table>
        <thead><tr><th /><th>{w.from}</th><th>{w.to}</th><th>{w.step}</th></tr></thead>
        <tbody>
          {specs.map((s) => {
            const a = axes[s.key]!
            const on = chosen.includes(s.key)
            return (
              <tr key={s.key}>
                <td><label><input type="checkbox" checked={on} onChange={(e) => setChosen(e.target.checked ? [...chosen, s.key] : chosen.filter((k) => k !== s.key))} />{s.title || s.key}</label></td>
                {(['from', 'to', 'step'] as const).map((k) => (
                  <td key={k}>
                    <input type="number" step="any" disabled={!on} aria-label={`${s.title || s.key}, ${w[k]}`} aria-invalid={on && bad.includes(a)}
                      value={Number.isFinite(a[k]) ? a[k] : ''} onChange={(e) => setAxes({ ...axes, [s.key]: { ...a, [k]: e.target.valueAsNumber } })} />
                  </td>
                ))}
              </tr>
            )
          })}
        </tbody>
      </table>
      <div className="fields">
        <label>{w.goal}<select value={goal} onChange={(e) => setGoal(e.target.value as Goal)}>{goals.map((g) => <option key={g} value={g}>{w.goals[g]}</option>)}</select></label>
        <label>{w.minTrades}<input type="number" min={1} step={1} value={minTrades || ''} onChange={(e) => setMinTrades(Math.max(0, Math.floor(e.target.valueAsNumber || 0)))} /></label>
      </div>
    </>
  )
  return { aim: { axes: own, goal, minTrades }, count: bad.length ? 0 : countOf(own), fields }
}
