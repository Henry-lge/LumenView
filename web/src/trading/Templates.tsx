import { useEffect, useRef, useState } from 'react'
import type { Analysis } from '../analysis/types'
import { call, type State, type SymbolInfo } from '../api'
import type { Timeframe } from '../core/feed'
import type { Side } from '../core/trade'
import { type DeskStore, useDesk } from '../desk'
import { Icon } from '../icons'
import { useCell } from '../live'
import { venue } from '../practice/venue'
import { t } from '../strings'
import { dialogOpened, planner } from './ask'
import { NumberField, parse, shown } from './common'
import { useLocked } from './gate'
import { waitsElsewhere } from './draft'
import { usePlan } from './PlanBar'
import { opens } from './rules'
import { type CareIdea, firstTemplates, maxTemplates, stopsOf, type Template } from './templates'

const w = t.templates

interface Props {
  desk: DeskStore
  info: SymbolInfo
  timeframe: Timeframe
  state: State
  /** The risk of the user, shown again after a template with fixed lots. */
  percent: number | null
}

/** Every symbol gets a list of its own, but the choice stays. */
let lastChosen: string | null = null

/** Above the order form. A template makes a draft like by hand and never sends one. */
export function Templates({ desk, info, timeframe, state, percent }: Props) {
  const all = useDesk(desk).templates ?? firstTemplates(w.first)
  const locked = useLocked(state)
  const mode = useCell(venue.mode)
  const { order } = usePlan()
  const [id, setChosen] = useState(lastChosen)
  const setId = (next: string) => {
    lastChosen = next
    setChosen(next)
  }
  const [edit, setEdit] = useState<Template | null>(null)
  const [busy, setBusy] = useState(false)
  const [why, setWhy] = useState<string | null>(null)
  const chosen = all.find((x) => x.id === id) ?? all[0]
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => void (alive.current = false)
  }, [])

  async function use(template: Template, side: Side) {
    setWhy(null)
    // The analysis knows what comes after the moment of the replay.
    if (template.stop?.by === 'swing' && mode === 'replay') return setWhy(w.why.replay)
    setBusy(true)
    const account = planner.source.portfolio()?.accountId
    // The latest swings as the analysis counts them on the timeframe of the chart.
    const swings = template.stop?.by !== 'swing' ? [] : await call<Analysis | null>('analysis', { symbol: info.name, timeframe, revision: '' }).then((a) => a?.structure.swings ?? [], () => [])
    if (!alive.current) return
    setBusy(false)
    // Another account meanwhile: this is not what was clicked.
    if (planner.source.portfolio()?.accountId !== account) return
    const { order } = planner.snapshot()
    if (order.phase !== 'open') return
    if (waitsElsewhere(planner, info.name)) return
    const quote = planner.source.quote(info.name)
    const now = planner.orderFor(info.name)
    const values = planner.orderValues(now)
    const waits = now.kind !== 'market' && values.price !== null
    const entry = waits ? opens({ side, ...values }, quote) : quote && (side === 'buy' ? quote.ask : quote.bid)
    const stops = stopsOf(template, { side, symbol: info.name, digits: info.digits, contract: planner.source.contract(info.name), entry, spread: quote ? quote.ask - quote.bid : 0, swings })
    if ('why' in stops) return setWhy(w.why[stops.why])
    const text = { sl: shown(stops.sl), tp: shown(stops.tp), ...(template.size.by === 'lots' && { volume: shown(template.size.value) }) }
    // First, or the risk of the user would write its lots.
    const byRisk = template.size.by === 'risk'
    planner.editOrder(info.name, info.digits, { size: { on: byRisk, percent: byRisk ? template.size.value : percent, from: template.name } })
    planner.startOrder(info.name, info.digits, side, waits ? now.kind : 'market')
    planner.editOrder(info.name, info.digits, { text, care: mode === 'broker' ? template.care : null })
  }
  const save = (next: Template) => {
    desk.setTemplates(all.some((x) => x.id === next.id) ? all.map((x) => (x.id === next.id ? next : x)) : [...all, next])
    setId(next.id)
    setEdit(null)
  }
  const add = () => setEdit({ id: crypto.randomUUID(), name: '', size: { by: 'risk', value: 1 }, stop: { by: 'swing', value: 2 }, target: { by: 'ratio', value: 2 }, care: null })
  const care = order.side && order.symbol === info.name ? order.care : null
  return (
    <section className="templates" aria-label={w.title}>
      <header>
        <h2>{w.title}</h2>
        {chosen && <button className="icon" aria-label={w.edit} title={w.edit} onClick={() => setEdit(chosen)}><Icon name="pencil" size={14} /></button>}
        <button className="icon" aria-label={w.add} title={w.add} disabled={all.length >= maxTemplates} onClick={add}><Icon name="plus" size={14} /></button>
      </header>
      {chosen ? (
        <>
          <select aria-label={w.choose} value={chosen.id} onChange={(e) => { setId(e.target.value); setWhy(null) }}>{all.map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}</select>
          <div className="use">
            {(['sell', 'buy'] as const).map((side) => (
              <button key={side} className={`second ${side}`} disabled={busy || locked !== null || order.phase !== 'open'} title={w.useHint} onClick={() => void use(chosen, side)}>{w.use[side]}</button>
            ))}
          </div>
        </>
      ) : <p className="hint">{w.none}</p>}
      {chosen?.care && mode !== 'broker' && <p className="hint">{w.onlyBroker}</p>}
      {why && <p className="warn" role="alert">{why}</p>}
      {care && <p className="after"><span>{w.after(careText(care))}</span><button className="icon" aria-label={w.withoutCare} title={w.withoutCare} onClick={() => planner.editOrder(info.name, info.digits, { care: null })}><Icon name="x" size={14} /></button></p>}
      {edit && <Editor key={edit.id} start={edit} known={all.some((x) => x.id === edit.id)} onSave={save} onDelete={() => { desk.setTemplates(all.filter((x) => x.id !== edit.id)); setEdit(null) }} onClose={() => setEdit(null)} />}
    </section>
  )
}

export const careText = (idea: CareIdea) => [
  ...(idea.breakEven === null ? [] : [w.breakEvenAt(shown(idea.breakEven))]), ...(idea.trail === null ? [] : [w.trailAt(shown(idea.trail))]),
].join(', ')

type By<T> = T extends { by: infer B } ? B : never

function Editor({ start, known, onSave, onDelete, onClose }: { start: Template; known: boolean; onSave: (t: Template) => void; onDelete: () => void; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    dialog.current?.showModal()
    return dialogOpened()
  }, [])
  const [name, setName] = useState(start.name)
  const [size, setSize] = useState({ by: start.size.by, text: shown(start.size.value) })
  const [stop, setStop] = useState({ by: (start.stop?.by ?? 'none') as By<Template['stop']> | 'none', text: shown(start.stop?.value ?? 20) })
  const [target, setTarget] = useState({ by: (start.target?.by ?? 'none') as By<Template['target']> | 'none', text: shown(start.target?.value ?? 2) })
  const [even, setEven] = useState({ on: start.care?.breakEven != null, text: shown(start.care?.breakEven ?? 1) })
  const [trail, setTrail] = useState({ on: start.care?.trail != null, text: shown(start.care?.trail ?? 20) })
  const value = (text: string, zero = false) => {
    const n = parse(text)
    return n !== null && (n > 0 || (zero && n === 0)) ? n : null
  }
  const values = {
    size: value(size.text), stop: value(stop.text, stop.by === 'swing'), target: value(target.text), even: value(even.text), trail: value(trail.text),
  }
  const bad = {
    size: values.size === null || (size.by === 'risk' && values.size > 100), stop: stop.by !== 'none' && values.stop === null, target: target.by !== 'none' && values.target === null,
    even: even.on && values.even === null, trail: trail.on && values.trail === null,
  }
  // Without a stop loss there is no risk that anything could be counted from.
  const needsStop = stop.by === 'none' && (size.by === 'risk' || target.by === 'ratio' || even.on)
  const ok = !needsStop && !Object.values(bad).some(Boolean)
  function save() {
    if (!ok) return
    const care = even.on || trail.on ? { breakEven: even.on ? values.even : null, trail: trail.on ? values.trail : null } : null
    onSave({
      id: start.id, name: name.trim() || w.auto(size.by, shown(values.size), stop.by), size: { by: size.by, value: values.size! },
      stop: stop.by === 'none' ? null : { by: stop.by, value: values.stop! }, target: target.by === 'none' ? null : { by: target.by, value: values.target! }, care,
    })
  }
  const choice = <K extends string>(label: string, options: Record<K, string>, now: K, pick: (k: K) => void) => (
    <div className="segments" role="group" aria-label={label}>{(Object.keys(options) as K[]).map((k) => <button key={k} type="button" aria-pressed={now === k} onClick={() => pick(k)}>{options[k]}</button>)}</div>
  )
  return (
    <dialog ref={dialog} className="trade" aria-labelledby="template-title" onCancel={(e) => { e.preventDefault(); onClose() }}>
      <form onSubmit={(e) => { e.preventDefault(); save() }}>
        <h1 id="template-title">{known ? w.edit : w.add}</h1>
        <div className="number"><label htmlFor="template-name">{w.name}</label><input id="template-name" value={name} maxLength={60} autoComplete="off" placeholder={w.auto(size.by, size.text, stop.by)} onChange={(e) => setName(e.target.value)} /></div>
        <section className="care">
          <h2>{t.plan.size}</h2>{choice(t.plan.size, w.sizes, size.by, (by) => setSize({ by, text: shown(by === 'risk' ? 1 : 0.01) }))}
          <NumberField label={w.sizeUnit[size.by]} value={size.text} invalid={bad.size} onChange={(text) => setSize({ ...size, text })} />
        </section>
        <section className="care">
          <h2>{t.trade.sl}</h2>{choice(t.trade.sl, w.stops, stop.by, (by) => setStop({ by, text: by === 'swing' ? '2' : '20' }))}
          {stop.by !== 'none' && <NumberField label={w.stopUnit[stop.by]} value={stop.text} invalid={bad.stop} onChange={(text) => setStop({ ...stop, text })} />}
          {stop.by === 'swing' && <p className="hint">{w.swingHint}</p>}
        </section>
        <section className="care">
          <h2>{t.trade.tp}</h2>{choice(t.trade.tp, w.targets, target.by, (by) => setTarget({ by, text: by === 'pips' ? '40' : '2' }))}
          {target.by !== 'none' && <NumberField label={w.targetUnit[target.by]} value={target.text} invalid={bad.target} onChange={(text) => setTarget({ ...target, text })} />}
        </section>
        <section className="care">
          <label className="check"><input type="checkbox" role="switch" checked={even.on} onChange={(e) => setEven({ ...even, on: e.target.checked })} />{t.care.breakEven}</label>
          {even.on && <NumberField label={w.evenUnit} value={even.text} invalid={bad.even} onChange={(text) => setEven({ ...even, text })} />}
          <label className="check"><input type="checkbox" role="switch" checked={trail.on} onChange={(e) => setTrail({ ...trail, on: e.target.checked })} />{t.care.trail}</label>
          {trail.on && <NumberField label={t.care.distance(t.care.pips)} value={trail.text} invalid={bad.trail} onChange={(text) => setTrail({ ...trail, text })} />}
          {(even.on || trail.on) && <p className="hint">{t.care.hint}</p>}
        </section>
        {needsStop && <p className="warn">{w.needsStop}</p>}
        <footer>
          {known && <button type="button" className="delete" onClick={onDelete}>{t.trade.delete}</button>}
          <button type="button" onClick={onClose}>{t.cancel}</button>
          <button className="primary" disabled={!ok}>{w.save}</button>
        </footer>
      </form>
    </dialog>
  )
}
