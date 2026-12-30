import { useState } from 'react'
import { w } from './texts'

const day = 86_400_000
const spans = { day, week: 7 * day, month: 30 * day }
type Choice = 'never' | keyof typeof spans | 'own'

/** As the browser writes it into its field, in local time. */
const field = (at: number) => new Date(at - new Date(at).getTimezoneOffset() * 60_000).toISOString().slice(0, 16)

/** When an alarm goes off by itself. */
export function End({ value, onChange }: { value: number | null; onChange: (until: number | null) => void }) {
  const [choice, setChoice] = useState<Choice>(value === null ? 'never' : 'own')
  const choose = (next: Choice) => {
    setChoice(next)
    onChange(next === 'never' ? null : next === 'own' ? (value ?? Date.now() + day) : Date.now() + spans[next])
  }
  return (
    <>
      <label><span>{w.until}</span>
        <select value={choice} onChange={(e) => choose(e.target.value as Choice)}>
          <option value="never">{w.never}</option>
          {(['day', 'week', 'month', 'own'] as const).map((s) => <option key={s} value={s}>{w.spans[s]}</option>)}
        </select>
      </label>
      {choice === 'own' && (
        <label><span>{w.untilWhen}</span>
          <input
            type="datetime-local" defaultValue={field(value ?? Date.now() + day)} min={field(Date.now())}
            onChange={(e) => { const at = new Date(e.target.value).getTime(); if (at > Date.now()) onChange(at) }}
          />
        </label>
      )}
    </>
  )
}
