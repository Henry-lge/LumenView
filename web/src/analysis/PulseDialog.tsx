import { useState } from 'react'
import { useModal } from '../away'
import { Icon } from '../icons'
import { pick } from '../lang'
import { t } from '../strings'
import { parse, shown } from '../trading/numbers'
import { type AnalysisStore, type PulseLevels, pulseRange, usualPulse } from './store'

const words = pick({
  title: 'Marktpuls', hint: 'Ab diesen Werten wird die Anzeige orange.',
  fields: { pressure: ['Kaufdruck', '%'], deviation: ['Abweichung', 'ATR'], speed: ['Tempo', '×'], sweeps: ['Sweeps', 'je 15 min'] },
  either: 'Beim Kaufdruck zählen beide Seiten: 75 % heißt, drei von vier Ticks gehen nach oben oder nach unten.',
}, {
  title: 'Market pulse', hint: 'The gauge turns orange from these values on.',
  fields: { pressure: ['Buying pressure', '%'], deviation: ['Deviation', 'ATR'], speed: ['Speed', '×'], sweeps: ['Sweeps', 'in 15 min'] },
  either: 'The pressure counts both ways: 75% means three of four ticks go up or down.',
})
const names = ['pressure', 'deviation', 'speed', 'sweeps'] as const

/** From when on the gauges are orange. */
export function PulseDialog({ store, onClose }: { store: AnalysisStore; onClose: () => void }) {
  const box = useModal('section input')
  const texts = (x: PulseLevels) => Object.fromEntries(names.map((k) => [k, shown(x[k])])) as Record<keyof PulseLevels, string>
  const [text, setText] = useState(() => texts(store.snapshot().pulse))
  const read = (k: keyof PulseLevels) => {
    const n = parse(text[k])
    return n !== null && n >= pulseRange[k][0] && n <= pulseRange[k][1] && (k !== 'sweeps' || Number.isInteger(n)) ? n : null
  }
  const good = names.every((k) => read(k) !== null)
  return (
    <dialog ref={box} className="settings" aria-labelledby="pulse-settings" onCancel={onClose}>
      <form onSubmit={(e) => {
        e.preventDefault()
        if (!good) return
        void store.change({ pulse: Object.fromEntries(names.map((k) => [k, read(k)])) as unknown as PulseLevels })
        onClose()
      }}>
        <header>
          <h1 id="pulse-settings">{words.title}</h1>
          <button type="button" className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={17} /></button>
        </header>
        <section>
          <p className="hint">{words.hint}</p>
          {names.map((k) => (
            <label key={k}>{words.fields[k][0]}
              <span className="unit wide"><input inputMode="decimal" autoComplete="off" value={text[k]} aria-invalid={read(k) === null} onChange={(e) => setText({ ...text, [k]: e.target.value })} /><span>{words.fields[k][1]}</span></span>
            </label>
          ))}
        </section>
        <p className="card-note"><Icon name="info" size={14} />{words.either}</p>
        <footer>
          <button type="button" className="quiet reset" onClick={() => setText(texts(usualPulse))}>{t.pine.reset}</button>
          <button type="button" onClick={onClose}>{t.pine.cancel}</button>
          <button className="primary" disabled={!good}>{t.pine.ok}</button>
        </footer>
      </form>
    </dialog>
  )
}
