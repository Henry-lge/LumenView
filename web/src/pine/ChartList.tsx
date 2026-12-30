import { type CSSProperties, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { createPortal } from 'react-dom'
import { allow, type Alarms } from '../alarms'
import type { AnalysisStore } from '../analysis'
import { AnchorPanel, AnchorRow, BandsRow } from '../analysis/Anchor'
import { SessionsDialog } from '../analysis/Sessions'
import { violet } from '../analysis/draw'
import { detailOf, framesOf, inputsOf, filterOf, isBook, isGuessed, isPublished, type Own, type OwnId, type OwnSpec, specs, zoneFrames } from '../analysis/own'
import { alarmFor } from '../analysis/alarm'
import { Badge } from '../analysis/Card'
import { s as studyWords } from '../analysis/studyWords'
import { ownWords } from '../analysis/words'
import { useAway, useModal } from '../away'
import type { StudyContent } from '../chart/api'
import { visible as shade } from '../chart/view'
import { serverFrame, type Frame } from '../core/frames'
import { depth } from '../depth/source'
import { HeatDialog } from '../depth/Dialogs'
import { filterText, w as depthWords } from '../depth/words'
import { withPercent } from '../format'
import { live, useCell } from '../live'
import { Icon, type IconName } from '../icons'
import type { Placed } from '../plugins/placed'
import type { PluginStore } from '../plugins/store'
import { type DeskStore, useDesk } from '../desk'
import { venue } from '../practice/venue'
import { t } from '../strings'
import type { Value } from './protocol'
import { Row } from './Settings'
import { type Active, type PineStore, usePine } from './store'

export interface ListProps {
  plugins: PluginStore
  pine: PineStore
  analysis: AnalysisStore
  chart: string
  timeframe: Frame
  /** What a script draws, for its colour. */
  contentOf: (id: string) => StudyContent | null
  /** Opens the library, or the templates in it. */
  onLibrary: (kind: 'supplied' | 'templates') => void
}

const swatches: Record<OwnId, string> = {
  structure: 'var(--text)', levels: 'var(--muted)', sessions: 'var(--muted)', orderBlocks: 'var(--up)', gaps: 'var(--up)', ote: 'var(--warn)', ema: 'var(--blue)', vwap: violet, anchored: 'var(--warn)',
  profile: 'var(--muted)', atrBands: 'var(--muted)', volume: 'var(--faint)', delta: 'var(--blue)', dots: 'var(--up)', absorption: 'var(--warn)', sweeps: 'var(--text)', divergences: 'var(--down)', barriers: 'var(--up)', heatmap: 'var(--heat-4)', tracker: 'var(--up)', imbalance: 'var(--blue)', us10y: 'var(--blue)', cot: 'var(--up)',
}

/** The numbers someone chose are the best description of a script. */
const numbersOf = (a: Active, inputs: readonly { key: string; type: string; defval: unknown }[] | undefined) =>
  (inputs ?? []).filter((s) => s.type === 'int' || s.type === 'float').slice(0, 3).map((s) => String(a.inputs[s.key] ?? s.defval)).join(' / ')

/** Everything that is on this chart, one row each, behind a button that tells how many there are. */
export function ChartList({ plugins, pine, analysis, chart, timeframe, contentOf, onLibrary }: ListProps) {
  const { active, status, prepared } = usePine(pine)
  const { placing, editing } = useSyncExternalStore(analysis.subscribe, analysis.snapshot)
  const { states, plugins: known } = useSyncExternalStore(plugins.subscribe, plugins.snapshot)
  const { placed: everywhere } = useDesk(plugins.desk)
  const placed = everywhere.filter((p) => p.chart === chart && known.some((x) => x.id === p.plugin && x.state === 'on'))
  const past = useCell(venue.mode) === 'replay'
  const book = useCell(depth.state(analysis.symbolOf(chart) ?? ''))
  const [open, setOpen] = useState(false)
  const box = useAway(open, () => setOpen(false))
  const menu = useRef<HTMLDivElement>(null)
  const [at, setAt] = useState<CSSProperties>({})
  const [own, scripts] = [analysis.of(chart), active.filter((a) => a.chart === chart)]
  const count = own.length + scripts.length + placed.length
  const shown = own.some((x) => !x.hidden) || scripts.some((a) => a.visible) || placed.some((p) => !p.hidden)
  const broken = scripts.some((a) => status[a.id]?.kind === 'error') || placed.some((p) => states[p.id]?.kind === 'error')

  // Above everything: a small chart has no room for it.
  useLayoutEffect(() => {
    const list = menu.current
    if (!open || !list) return
    list.showPopover?.()
    const button = box.current!.getBoundingClientRect()
    const page = list.ownerDocument.documentElement
    setAt({ left: Math.max(8, Math.min(button.left, page.clientWidth - list.offsetWidth - 8)), top: button.bottom + 6, maxHeight: Math.max(160, page.clientHeight - button.bottom - 14) })
  }, [open, box])

  const everything = (on: boolean) => {
    analysis.setVisible(chart, null, on)
    for (const a of scripts) if (a.visible !== on) pine.setVisible(a.id, on)
    for (const p of placed) if (!p.hidden !== on) plugins.configure(p.id, { hidden: !on })
  }
  const go = (run: () => void) => {
    setOpen(false)
    run()
  }
  const icon = (label: string, image: IconName, run: () => void, quiet = true) => (
    <button type="button" className={`icon ${quiet ? 'quiet' : ''}`} aria-label={label} title={label} onClick={run}><Icon name={image} size={15} /></button>
  )
  const row = (key: string, name: string, detail: string, color: string, on: boolean, error: boolean | string, settings: (() => void) | null, see: () => void, remove: () => void) => (
    <li key={key} className={!on ? 'off' : typeof error === 'string' ? 'missing' : ''}>
      <i style={{ background: color }} />
      <strong>{name}</strong>
      {typeof error === 'string' ? <span className="why"><Badge>{error}</Badge></span> : <span className={error ? 'error' : ''} title={detail}>{detail}</span>}
      {settings && icon(t.pine.settingsOf(name), 'settings', () => go(settings))}
      {icon(t.pine.remove(name), 'x', remove)}
      {icon(on ? t.pine.hide(name) : t.pine.show(name), on ? 'eye' : 'eye-off', see, false)}
    </li>
  )
  const heat = past ? undefined : own.find((x) => x.id === 'heatmap' && !x.hidden)
  const filter = heat && filterText(filterOf(inputsOf(heat)))
  const isMissing = (x: Own) => isBook(x.id) && !past && !x.hidden && book !== 'live'
  const ownRow = (x: Own) => row(
    x.id, ownWords.names[x.id], past && x.id !== 'volume' && !isPublished(x.id) ? ownWords.notInReplay : detailOf(x, serverFrame(timeframe)), swatches[x.id], !x.hidden, isMissing(x) && book !== 'live' && depthWords.states[book].short,
    specs[x.id].length ? () => analysis.edit({ chart, id: x.id }) : null, () => analysis.setVisible(chart, x.id, x.hidden === true), () => analysis.remove(chart, x.id),
  )
  const scriptRow = (a: Active) => {
    const now = status[a.id]
    const color = contentOf(a.id)?.plots?.flatMap((p) => ('color' in p && p.color ? [p.color] : []))[0]
    return row(
      a.id, pine.nameOf(a), now?.kind === 'error' ? now.message : now?.kind === 'computing' ? t.pine.computing : numbersOf(a, prepared[a.id]?.inputs),
      color ? shade(color) : 'var(--blue)', a.visible, now?.kind === 'error', prepared[a.id] ? () => pine.openSettings(a.id) : null, () => pine.setVisible(a.id, !a.visible), () => pine.remove(a.id),
    )
  }
  const pluginRow = (p: Placed) => {
    const now = states[p.id]
    return row(
      p.id, plugins.find(p.plugin)?.manifest?.title ?? p.plugin, now?.kind === 'error' ? now.message : now?.kind === 'computing' ? t.pine.computing : t.pine.plugin,
      'var(--blue)', !p.hidden, now?.kind === 'error', null, () => plugins.configure(p.id, { hidden: !p.hidden }), () => plugins.take(p.id),
    )
  }
  return (
    <div className="chart-list" ref={box}>
      <button type="button" aria-expanded={open} title={t.pine.onChart} aria-label={t.pine.countOnChart(count)} onClick={() => setOpen(!open)}>
        <Icon name="activity" size={15} /><b>{count}</b><span>{t.pine.countedOnChart(count)}</span>{broken && <em className="tag">!</em>}<Icon name={open ? 'chevron-up' : 'chevron-down'} size={13} />
      </button>
      {own.some((x) => x.id !== 'delta' && isGuessed(x)) && <Badge hint={studyWords.reasons.tickRule}>{studyWords.near}</Badge>}
      {filter && heat && (
        <span className="heat-filter">
          <button type="button" title={depthWords.filter.open} onClick={() => analysis.edit({ chart, id: 'heatmap' })}><Icon name="filter" size={14} />{filter}</button>
          <button type="button" className="icon" aria-label={depthWords.filter.off} title={depthWords.filter.off} onClick={() => analysis.configure(chart, 'heatmap', { walls: heat.inputs?.walls ?? true, contrast: heat.inputs?.contrast ?? true })}><Icon name="x" size={14} /></button>
        </span>
      )}
      {placing === chart && <p className="placing" role="status">{ownWords.picking}<button type="button" onClick={() => analysis.place(null)}>{t.cancel}</button></p>}
      {editing?.chart === chart && editing.id === 'anchored' && !editing.full && box.current && createPortal(<AnchorPanel store={analysis} chart={chart} />, box.current.closest('.cell')!)}
      {open && (
        <div ref={menu} popover="manual" className="menu" role="group" aria-label={t.pine.onChart} style={at}>
          {count === 0 && <p className="hint">{t.pine.noneOnChart}</p>}
          <ul>{own.filter((x) => x.id !== 'volume').map(ownRow)}{scripts.map(scriptRow)}{placed.map(pluginRow)}{own.filter((x) => x.id === 'volume').map(ownRow)}</ul>
          {own.some(isMissing) && <p className="card-note quiet"><Icon name="info" size={14} />{depthWords.missing}</p>}
          <footer>
            <button type="button" className="more" onClick={() => go(() => onLibrary('supplied'))}><Icon name="plus" size={15} />{t.pine.addOne}</button>
            <span className="space" />
            <button type="button" onClick={() => go(() => onLibrary('templates'))}>{t.pine.loadTemplate}</button>
            <button type="button" disabled={count === 0} onClick={() => everything(!shown)}>{shown ? t.pine.hideAll : t.pine.showAll}</button>
          </footer>
        </div>
      )}
    </div>
  )
}

/** The window with what can be set for one of the program's own. */
export function OwnSettings({ store, alarms, desk, pageOf, onTemplate }: { store: AnalysisStore; alarms: Alarms; desk: DeskStore; pageOf: (chart: string) => HTMLElement; onTemplate: (chart: string) => void }) {
  const { editing } = useSyncExternalStore(store.subscribe, store.snapshot)
  const found = editing && store.of(editing.chart).find((x) => x.id === editing.id)
  // Its small panel is in the chart.
  if (found?.id === 'anchored' && !editing!.full) return null
  if (!found) return null
  const key = `${editing!.chart} ${editing!.id}`
  const props = { store, chart: editing!.chart, own: found }
  return createPortal(found.id === 'sessions' ? <SessionsDialog key={key} {...props} /> : found.id === 'heatmap' ? <HeatDialog key={key} {...props} onTemplate={() => onTemplate(props.chart)} /> : <OwnDialog key={key} {...props} alarms={alarms} desk={desk} />, pageOf(editing!.chart))
}

function OwnRow({ spec, value, set }: { spec: OwnSpec; value: Value; set: (value: Value) => void }) {
  const { look, title, unit } = spec
  if (look === 'none') return null
  if (look === 'frames') {
    const chosen = framesOf(value)
    const turn = (f: (typeof zoneFrames)[number]) => set(zoneFrames.filter((x) => chosen.includes(x) !== (x === f)).join())
    return (
      <div className="full frames" role="group" aria-label={title}>
        <span>{title}</span>
        <div>{zoneFrames.map((f) => <button key={f} type="button" aria-pressed={chosen.includes(f)} onClick={() => turn(f)}>{f}</button>)}</div>
        <small>{spec.tooltip}</small>
      </div>
    )
  }
  if (look === 'sides') {
    return (
      <div className="full frames" role="group" aria-label={ownWords.look}>
        <span>{ownWords.look}</span>
        <div className="segments">{[false, true].map((on) => <button key={String(on)} type="button" aria-pressed={value === on} onClick={() => set(on)}>{on ? ownWords.sides : ownWords.plain}</button>)}</div>
      </div>
    )
  }
  if (look === 'slider') {
    return (
      <label className="full slide">
        <span>{title}<b>{withPercent(String(value))}</b></span>
        <input type="range" min={spec.min} max={spec.max} step={5} value={Number(value)} style={{ '--at': `${((Number(value) - spec.min!) / (spec.max! - spec.min!)) * 100}%` } as CSSProperties} onChange={(e) => set(e.target.valueAsNumber)} />
      </label>
    )
  }
  return unit ? <div className="with-unit"><Row spec={spec} value={value} set={set} /><small>{unit}</small></div> : <Row spec={spec} value={value} set={set} />
}

function OwnDialog({ store, chart, own, alarms, desk }: { store: AnalysisStore; chart: string; own: Own; alarms: Alarms; desk: DeskStore }) {
  const box = useModal('section input')
  const [inputs, setInputs] = useState(inputsOf(own))
  const close = () => store.edit(null)
  const spec = desk.snapshot().scene.charts.find((c) => c.id === chart)
  const alarm = alarmFor(own.id, inputs, spec, live.quote(spec?.symbol ?? '').value?.digits ?? 5)
  const { alarms: all } = useDesk(desk)
  const theirs = alarm ? all.filter((a) => a.kind === alarm.kind && a.symbol === alarm.symbol && (alarm.kind !== 'zones' || (a.kind === 'zones' && a.timeframe === alarm.timeframe))) : []
  const [bell, setBell] = useState(() => theirs.some((a) => a.on))
  const [full, setFull] = useState(false)
  const save = () => {
    // One with other ticks is replaced, so that a change here does not leave two.
    const was = theirs.some((a) => a.on)
    const other = theirs.some((a) => a.on && a.kind === 'trades' && alarm?.kind === 'trades' && a.ticks !== alarm.ticks) && inputs.from !== inputsOf(own).from
    if (alarm && bell && (!was || other)) {
      if (other) theirs.forEach((a) => alarms.turn(a.id, false))
      if (!alarms.add(alarm)) return setFull(true)
      allow()
    } else if (was && !bell) theirs.forEach((a) => alarms.turn(a.id, false))
    store.configure(chart, own.id, inputs)
    close()
  }
  const pickAnchor = () => {
    store.configure(chart, own.id, inputs)
    close()
    store.place(chart)
  }
  return (
    <dialog ref={box} className="settings" aria-labelledby="own-settings" onCancel={close}>
      <form onSubmit={(e) => { e.preventDefault(); save() }}>
        <header>
          <h1 id="own-settings">{ownWords.names[own.id]}{isGuessed({ id: own.id }) && <Badge hint={studyWords.reasons.tickRule}>{studyWords.near}</Badge>}</h1>
          <button type="button" className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={close}><Icon name="x" size={17} /></button>
        </header>
        <section>{specs[own.id].map((s) => s.look === 'anchor' ? <AnchorRow key={s.key} store={store} chart={chart} inputs={inputs} set={(part) => setInputs({ ...inputs, ...part })} pick={pickAnchor} /> : s.look === 'bands' ? <BandsRow key={s.key} inputs={inputs} set={(part) => setInputs({ ...inputs, ...part })} /> : <OwnRow key={s.key} spec={s} value={inputs[s.key]!} set={(value) => setInputs({ ...inputs, [s.key]: value })} />)}{own.id === 'tracker' && <p className="hint">{depthWords.tracker.hint}</p>}</section>
        {alarm && (
          <label className="switch">
            <span>{alarm.kind === 'trades' ? ownWords.alarmDots : ownWords.alarmZones(alarm.symbol, 'timeframe' in alarm ? alarm.timeframe : '')}<small>{alarm.kind === 'trades' ? ownWords.fromSo(alarm.ticks) : ownWords.zonesAlso}</small></span>
            <input type="checkbox" role="switch" checked={bell} onChange={(e) => { setBell(e.target.checked); setFull(false) }} />
          </label>
        )}
        {full && <p className="error" role="alert">{ownWords.noAlarmRoom}</p>}
        {own.id === 'dots' && <p className="card-note"><Icon name="info" size={14} />{ownWords.dotsNote}</p>}
        <footer>
          <button type="button" className="quiet reset" onClick={() => setInputs(inputsOf({ id: own.id }))}>{t.pine.reset}</button>
          <button type="button" onClick={close}>{t.pine.cancel}</button>
          <button className="primary">{t.pine.ok}</button>
        </footer>
      </form>
    </dialog>
  )
}
