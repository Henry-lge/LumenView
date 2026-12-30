import { Fragment, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useModal } from '../away'
import { live } from '../live'
import { venue } from '../practice/venue'
import { Icon } from '../icons'
import { t } from '../strings'
import { reports } from './library'
import { choose, propertySpecs } from './properties'
import type { InputSpec, Prepared, Value } from './protocol'
import { allowAlerts } from './ring'
import { usePine, type Active, type PineStore } from './store'

/** The window with a script's inputs and a strategy's properties. */
export function Settings({ store, pageOf }: { store: PineStore; pageOf: (chart: string) => HTMLElement }) {
  const { active, prepared, settings } = usePine(store)
  const found = active.find((a) => a.id === settings)
  const script = found && prepared[found.id]
  return script ? createPortal(<Dialog key={found.id} store={store} active={found} script={script} />, pageOf(found.chart)) : null
}

const defaults = (specs: InputSpec[]) => Object.fromEntries(specs.map((s) => [s.key, s.defval]))
/** Only what differs, so that a script can change its defaults later. */
const changed = (specs: InputSpec[], values: Record<string, Value>) =>
  Object.fromEntries(specs.filter((s) => values[s.key] !== undefined && values[s.key] !== s.defval).map((s) => [s.key, values[s.key]!]))

function Dialog({ store, active, script }: { store: PineStore; active: Active; script: Prepared }) {
  const box = useModal('section :is(input, select, textarea)')
  const [inputs, setInputs] = useState({ ...defaults(script.inputs), ...active.inputs })
  // Only what the user chose: it can change the defaults of the rest.
  const [properties, setProperties] = useState(active.properties)
  const terms = store.termsOf(active.id)
  const specs = script.properties ? propertySpecs(script.properties, properties, terms) : []
  const [alerts, setAlerts] = useState(active.alerts)
  const close = () => store.openSettings(null)

  const save = (e: React.FormEvent) => {
    e.preventDefault()
    store.configure(active.id, changed(script.inputs, inputs), changed(specs, properties))
    if (alerts !== active.alerts) store.setAlerts(active.id, alerts)
    close()
  }
  const reset = () => {
    setInputs(defaults(script.inputs))
    setProperties({})
  }
  const costs = () => {
    const quote = live.quote(store.symbolOf(active.id) ?? '').value
    setProperties({
      ...properties, commission_type: 'cash_per_lot', commission_value: venue.choices.value.commission,
      ...(quote && quote.ask >= quote.bid && quote.bid > 0 && { spread: Math.round((quote.ask - quote.bid) * 10 ** quote.digits) }),
    })
  }
  const rows = (list: InputSpec[], values: Record<string, Value>, set: (values: Record<string, Value>) => void) =>
    list.map((s, i) => (
      <Fragment key={s.key}>
        {s.group && s.group !== list[i - 1]?.group && <h2>{s.group}</h2>}
        <Row spec={s} value={values[s.key] ?? s.defval} set={(value) => set({ ...values, [s.key]: value })} />
      </Fragment>
    ))
  return (
    <dialog ref={box} className="settings" aria-labelledby="pine-settings" onCancel={close}>
      <form onSubmit={save}>
        <header>
          <h1 id="pine-settings">{store.nameOf(active)}</h1>
          <button type="button" className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={close}><Icon name="x" size={17} /></button>
        </header>
        {script.inputs.length > 0 && <section>{rows(script.inputs, inputs, setInputs)}</section>}
        {specs.length > 0 && (
          <section>
            <h2>{t.pine.propertiesTitle}</h2>
            {rows(specs, properties, (next) => setProperties(choose(properties, Object.fromEntries(Object.entries(next).filter(([k, v]) => v !== properties[k])))))}
            <button type="button" className="second full" title={t.pine.likeBrokerHint} onClick={costs}>{t.pine.likeBroker}</button>
            <p className="hint">{t.pine.unitsHint}</p>
          </section>
        )}
        {script.inputs.length + specs.length === 0 && <p>{t.pine.noInputs}</p>}
        {reports(store.find(active.script)?.source) && (
          <label className="switch" title={t.pine.alertsHint}>
            <span>{t.pine.alerts}</span>
            <input type="checkbox" role="switch" checked={alerts} onChange={(e) => { if (e.target.checked) allowAlerts(); setAlerts(e.target.checked) }} />
          </label>
        )}
        <footer>
          <button type="button" className="quiet reset" onClick={reset}>{t.pine.reset}</button>
          <button type="button" onClick={close}>{t.pine.cancel}</button>
          <button className="primary">{t.pine.ok}</button>
        </footer>
      </form>
    </dialog>
  )
}

const sources = ['open', 'high', 'low', 'close', 'hl2', 'hlc3', 'ohlc4', 'hlcc4', 'volume']
const timeframes = ['', '1', '5', '15', '30', '60', '240', '1D', '1W', '1M']
const choices: Record<string, string> = t.pine.choices

export function Row({ spec, value, set }: { spec: InputSpec; value: Value; set: (value: Value) => void }) {
  const { type, title, tooltip, min, max, step } = spec
  const options = spec.options ?? (type === 'source' ? sources : type === 'timeframe' ? timeframes : null)
  const text = String(value)
  let control
  if (type === 'bool') {
    control = <input type="checkbox" role="switch" checked={value === true} onChange={(e) => set(e.target.checked)} />
  } else if (options) {
    const all = options.includes(text) ? options : [text, ...options]
    control = (
      <select value={text} onChange={(e) => set(typeof spec.defval === 'number' ? Number(e.target.value) : e.target.value)}>
        {all.map((o) => <option key={o} value={o}>{spec.names?.[o] ?? choices[o] ?? o}</option>)}
      </select>
    )
  } else if (type === 'int' || type === 'float' || type === 'price') {
    // Steps only guide the arrows: any number in the range is fine.
    control = <Numeric value={Number(value)} {...{ min, max, step }} whole={type === 'int'} set={set} />
  } else if (type === 'color') {
    control = <input type="color" value={text.slice(0, 7)} onChange={(e) => set(e.target.value + text.slice(7))} />
  } else if (type === 'time') {
    const at = new Date(Number(value))
    control = (
      <input type="datetime-local" value={Number.isNaN(at.getTime()) ? '' : at.toISOString().slice(0, 16)}
        onChange={(e) => e.target.value && set(Date.parse(`${e.target.value}Z`))} />
    )
  } else if (type === 'text_area') {
    control = <textarea rows={3} value={text} onChange={(e) => set(e.target.value)} />
  } else {
    control = <input value={text} onChange={(e) => set(e.target.value)} />
  }
  return (
    <label title={tooltip} className={type === 'bool' ? 'switch' : type === 'text_area' ? 'full' : ''}>
      <span>{title || spec.key}</span>
      {control}
    </label>
  )
}

function Numeric({ value, min, max, step, whole, set }: {
  value: number; min?: number; max?: number; step?: number; whole: boolean; set: (value: number) => void
}) {
  const [text, setText] = useState(String(value))
  const [shown, setShown] = useState(value)
  if (value !== shown) {
    setShown(value)
    if (Number(text) !== value) setText(String(value))
  }
  const [field, stepping] = [useRef<HTMLInputElement>(null), step || (whole ? 1 : undefined)]
  const move = (by: number) => {
    const next = Number((value + by * (stepping ?? 0.1)).toFixed(8))
    set(Math.min(max ?? Infinity, Math.max(min ?? -Infinity, next)))
  }
  return (
    <input
      ref={field} type="number" required min={min} max={max} step={whole ? 1 : 'any'} value={text}
      onChange={(e) => {
        setText(e.target.value)
        if (e.target.value !== '' && Number.isFinite(e.target.valueAsNumber)) set(e.target.valueAsNumber)
      }}
      onKeyDown={(e) => {
        if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return
        e.preventDefault()
        move(e.key === 'ArrowUp' ? 1 : -1)
      }}
    />
  )
}
