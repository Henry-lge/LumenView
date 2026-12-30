import { type FormEvent, type ReactNode, useState } from 'react'
import { type Own, inputsOf } from '../analysis/own'
import type { AnalysisStore } from '../analysis/store'
import { Badge } from '../analysis/Card'
import { useModal } from '../away'
import { Icon } from '../icons'
import type { Value } from '../pine/protocol'
import { t } from '../strings'
import { parse, shown } from '../trading/numbers'
import { usualWalls, wallRange, type WallRule } from './book'
import { w } from './words'

const f = w.filter

/** A number as text while it is typed, and what it stands for if it is allowed. */
function useNumber(begin: number, [least, most]: readonly [number, number], whole = false) {
  const [text, setText] = useState(() => shown(begin))
  const n = parse(text)
  return { text, setText, value: n !== null && n >= least && n <= most && (!whole || Number.isInteger(n)) ? n : null }
}
type Typed = ReturnType<typeof useNumber>

const Amount = ({ name, hint, unit, typed }: { name: string; hint: string; unit: string; typed: Typed }) => (
  <label className="heat-row"><span>{name}<small>{hint}</small></span>
    <span className="unit"><input inputMode="decimal" autoComplete="off" value={typed.text} aria-invalid={typed.value === null} onChange={(e) => typed.setText(e.target.value)} onFocus={(e) => e.target.select()} /><span>{unit}</span></span>
  </label>
)
const Switch = ({ name, hint, on, set }: { name: ReactNode; hint?: string; on: boolean; set: (on: boolean) => void }) => (
  <label className="heat-row switch"><span>{name}{hint && <small>{hint}</small>}</span><input type="checkbox" role="switch" checked={on} onChange={(e) => set(e.target.checked)} /></label>
)

function useWalls(begin: WallRule) {
  const [times, minutes] = [useNumber(begin.times, wallRange.times), useNumber(begin.minutes, wallRange.minutes)]
  return {
    rule: times.value !== null && minutes.value !== null ? { times: times.value, minutes: minutes.value } : null,
    reset: () => { times.setText(shown(usualWalls.times)); minutes.setText(shown(usualWalls.minutes)) },
    rows: <><Amount name={f.wallTimes} hint={f.wallTimesHint} unit="×" typed={times} /><Amount name={f.wallMinutes} hint={f.wallMinutesHint} unit={f.unit} typed={minutes} /></>,
  }
}

interface WindowProps { title: string; onClose: () => void; onSubmit: () => void; children: ReactNode }
function Window({ title, onClose, onSubmit, children }: WindowProps) {
  const box = useModal('section input')
  return (
    <dialog ref={box} className="settings heat-settings" aria-labelledby="heat-settings" onCancel={onClose}>
      <form onSubmit={(e: FormEvent) => { e.preventDefault(); onSubmit() }}>
        <header>
          <h1 id="heat-settings">{title}</h1>
          <button type="button" className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={17} /></button>
        </header>
        {children}
      </form>
    </dialog>
  )
}

/** What the heatmap of one chart leaves out, and what counts as a wall. */
export function HeatDialog({ store, chart, own, onTemplate }: { store: AnalysisStore; chart: string; own: Own; onTemplate: () => void }) {
  const [inputs, setInputs] = useState(inputsOf(own))
  const only = useNumber(Number(inputs.only), [1, 100], true)
  const minutes = useNumber(Number(inputs.minutes), [0, 60], true)
  const walls = useWalls(store.snapshot().walls)
  const good = only.value !== null && minutes.value !== null && walls.rule !== null
  const close = () => store.edit(null)
  const save = () => {
    if (!good) return false
    store.configure(chart, own.id, { ...inputs, only: only.value!, minutes: minutes.value! })
    void store.change({ walls: walls.rule! })
    close()
    return true
  }
  const set = (key: string) => (value: Value) => setInputs({ ...inputs, [key]: value })
  return (
    <Window title={f.title} onClose={close} onSubmit={save}>
      <section>
        <p className="hint">{f.hint}</p>
        <Amount name={f.only} hint={f.onlyHint} unit="%" typed={only} />
        <Amount name={f.minutes} hint={f.minutesHint} unit={f.unit} typed={minutes} />
        <Switch name={<>{f.gone} <Badge hint={f.whyNear}>{f.near}</Badge></>} hint={f.goneHint} on={inputs.gone === true} set={set('gone')} />
        <Switch name={f.contrast} hint={f.contrastHint} on={inputs.contrast === true} set={set('contrast')} />
        <hr />
        <Switch name={w.walls.show} on={inputs.walls === true} set={set('walls')} />
        {inputs.walls === true && walls.rows}
        {inputs.walls === true && <p className="hint">{f.both}</p>}
      </section>
      <footer>
        <button type="button" className="quiet reset" disabled={!good} onClick={() => save() && onTemplate()}>{f.save}</button>
        <button className="primary" disabled={!good}>{f.apply}</button>
      </footer>
    </Window>
  )
}

/** What counts as a wall, from the card. */
export function WallDialog({ store, onClose }: { store: AnalysisStore; onClose: () => void }) {
  const walls = useWalls(store.snapshot().walls)
  return (
    <Window title="Walls" onClose={onClose} onSubmit={() => {
      if (!walls.rule) return
      void store.change({ walls: walls.rule })
      onClose()
    }}>
      <section>{walls.rows}<p className="hint">{f.both}</p></section>
      <footer>
        <button type="button" className="quiet reset" onClick={walls.reset}>{t.pine.reset}</button>
        <button type="button" onClick={onClose}>{t.pine.cancel}</button>
        <button className="primary" disabled={!walls.rule}>{t.pine.ok}</button>
      </footer>
    </Window>
  )
}
