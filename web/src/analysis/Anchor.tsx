import { useSyncExternalStore } from 'react'
import { calendar } from '../calendar'
import { Icon } from '../icons'
import type { Value } from '../pine/protocol'
import { t } from '../strings'
import { anchors, Free, inputsOf, News } from './own'
import type { AnalysisStore } from './store'
import { moment, ownWords } from './words'

type Inputs = Record<string, Value>
interface Fields { inputs: Inputs; set: (part: Inputs) => void }
const choice = (key: string, name: string, on: boolean, press: () => void) => <button key={key} type="button" aria-pressed={on} onClick={press}>{name}</button>
const first = { swing: 'Swing Low', session: 'London', news: News, free: Free }

/** Where the anchored average begins. `small` leaves out which swing or session. */
export function AnchorRow({ store, chart, inputs, set, pick, small }: Fields & { store: AnalysisStore; chart: string; pick: () => void; small?: boolean }) {
  const at = String(inputs.anchor)
  const known = anchors[at]?.at
  const kind = at === News ? 'news' : at === Free ? 'free' : known === 'session' ? 'session' : 'swing'
  const more = small ? [] : kind === 'swing' ? ['Swing Low', 'Swing High'] : kind === 'session' ? ['Asia', 'London', 'New York'] : []
  const symbol = store.symbolOf(chart)
  const last = kind === 'news' && symbol ? calendar.last(symbol) : null
  const hints = ownWords.anchorHints
  const time = Number(inputs.time)
  const begin = store.anchorOf(chart)
  // The answer still belongs to the anchor that is on the chart.
  const same = store.of(chart).some((x) => x.id === 'anchored' && inputsOf(x).anchor === at)
  const named = same && begin !== null ? `${at} ${moment(begin)}` : at
  return (
    <div className="full frames anchor" role="group" aria-label={ownWords.anchor}>
      <span>{ownWords.anchor}</span>
      <div className="segments">{(Object.keys(first) as (keyof typeof first)[]).map((k) => choice(k, ownWords.anchorKinds[k], k === kind, () => k !== kind && set({ anchor: first[k] })))}</div>
      {more.length > 0 && <div className="segments">{more.map((name) => choice(name, name, name === at, () => set({ anchor: name })))}</div>}
      <small>{kind === 'news' ? (last ? hints.news(`${last.release.currency} ${last.release.title}`, moment(last.time)) : hints.noNews) : kind === 'free' ? (time ? hints.free(moment(time)) : hints.notFree) : hints[kind](named)}</small>
      {kind === 'free' && (!small || !time) && <button type="button" className="second" onClick={pick}><Icon name="crosshair" size={15} />{ownWords.pickAnchor}</button>}
    </div>
  )
}

export function BandsRow({ inputs, set }: Fields) {
  return (
    <div className="full bands" role="group" aria-label={ownWords.bands}>
      <span>{ownWords.bands}</span>
      <div className="segments">{([[ownWords.noBands, false, false], ['1 σ', true, false], ['1 + 2 σ', true, true]] as const).map(([name, one, two]) => choice(name, name, inputs.one === one && inputs.two === two, () => set({ one, two })))}</div>
    </div>
  )
}

/** The same in the chart, where the ring can be dragged meanwhile. Everything counts at once. */
export function AnchorPanel({ store, chart }: { store: AnalysisStore; chart: string }) {
  useSyncExternalStore(store.subscribe, store.snapshot)
  const own = store.of(chart).find((x) => x.id === 'anchored')
  if (!own) return null
  const inputs = inputsOf(own)
  const set = (part: Inputs) => store.configure(chart, 'anchored', { ...inputs, ...part })
  const name = ownWords.names.anchored
  const button = (label: string, icon: 'settings' | 'trash-2' | 'x', run: () => void) => <button type="button" className="icon" aria-label={label} title={label} onClick={run}><Icon name={icon} size={15} /></button>
  return (
    <div className="anchor-panel" role="dialog" aria-label={name} onKeyDown={(e) => e.key === 'Escape' && store.edit(null)}>
      <header>
        <strong>{name}</strong>
        {button(t.pine.settingsOf(name), 'settings', () => store.edit({ chart, id: 'anchored', full: true }))}
        {button(t.pine.remove(name), 'trash-2', () => store.remove(chart, 'anchored'))}
        {button(t.closeDialog, 'x', () => store.edit(null))}
      </header>
      <AnchorRow small store={store} chart={chart} inputs={inputs} set={set} pick={() => store.place(chart)} />
      <BandsRow inputs={inputs} set={set} />
    </div>
  )
}
