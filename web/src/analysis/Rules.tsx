import { useState, useSyncExternalStore } from 'react'
import { parse, shown as typed } from '../trading/numbers'
import type { AnalysisStore } from './store'
import { w } from './words'

/** What the analysis needs to know of the user to tell lots and to judge the spread. */
export function RiskFields({ store }: { store: AnalysisStore }) {
  const { risk, unsaved } = useSyncExternalStore(store.subscribe, store.snapshot)
  const [text, setText] = useState({ percent: typed(risk.percent), spreadLimit: typed(risk.spreadLimit) })
  const row = (name: keyof typeof text, label: string, hint: string, placeholder: string) => {
    const read = (s: string) => {
      const n = parse(s)
      return n === null || (n > 0 && n <= 100) ? n : undefined
    }
    // Somebody else may have changed it meanwhile.
    const value = read(text[name]) === risk[name] || read(text[name]) === undefined ? text[name] : typed(risk[name])
    return (
      <label className="option">
        <span>{label}<small>{hint}</small></span>
        <span className="unit">
          <input
            inputMode="decimal" autoComplete="off" value={value} placeholder={placeholder} aria-invalid={read(value) === undefined}
            onChange={(e) => {
              setText({ ...text, [name]: e.target.value })
              const n = read(e.target.value)
              if (n !== undefined) void store.change({ risk: { ...store.snapshot().risk, [name]: n } })
            }}
          />
          <span>%</span>
        </span>
      </label>
    )
  }
  return (
    <>
      {row('percent', w.riskPercent, w.riskHint, w.notSet)}
      {row('spreadLimit', w.spreadLimit, w.spreadHint, '30')}
      {unsaved && <p className="error" role="alert">{w.unsaved}</p>}
    </>
  )
}
