import { useState, useSyncExternalStore } from 'react'
import { t } from '../strings'
import { numeric, useAim } from './axes'
import { money, number, percent, ratio, when } from './numbers'
import type { InputSpec, Prepared, Value } from './protocol'
import { mostTrials, type Search, type Trial } from './search'
import type { Active, PineStore } from './store'
import { ownTimeframe } from './timeframes'

const w = t.pine.search
const names = t.pine.tested
const tone = (x: number) => (x > 0 ? 'up' : x < 0 ? 'down' : '')
const signed = (x: number) => `${x > 0 ? '+' : ''}${money(x)}`

interface Props { store: PineStore; active: Active; script: Prepared; search: Search | undefined }

/** Finds better inputs for a strategy by trying many. */
export function SearchPage({ store, active, script, search }: Props) {
  const specs = numeric(script)
  const { aim, count, fields } = useAim(script, active.inputs, search?.state.setup)
  const [notYet, setNotYet] = useState(false)
  if (specs.length === 0) return <p className="none">{w.none}</p>
  const start = (e: React.FormEvent) => {
    e.preventDefault()
    if (count) setNotYet(store.search(active.id, aim) === null)
  }
  return (
    <div className="search">
      <form onSubmit={start}>
        {fields}
        <Start search={search} count={count} />
        {notYet && <p className="error">{w.notYet}</p>}
        <p className="hint">{w.hint}</p>
      </form>
      {search && <Found search={search} specs={specs} onUse={(inputs) => store.configure(active.id, { ...active.inputs, ...changedOnly(script, inputs) }, active.properties)} now={active.inputs} />}
    </div>
  )
}

const changedOnly = (script: Prepared, inputs: Record<string, Value>) => Object.fromEntries(numeric(script).map((s) => [s.key, inputs[s.key] ?? s.defval]))

const nothing = () => () => {}
const useSearch = (search: Search | undefined) => useSyncExternalStore(search?.subscribe ?? nothing, () => search?.state)

function Start({ search, count }: { search: Search | undefined; count: number }) {
  const state = useSearch(search)
  const busy = state?.phase === 'running' || state?.phase === 'checking'
  return (
    <div className="fields">
      {busy ? <button key="stop" type="button" className="second" onClick={() => search!.stop()}>{w.stop}</button> : <button key="start" className="primary" disabled={!count}>{w.start}</button>}
      <span role="status">
        {state?.phase === 'running' ? w.progress(state.done, state.total) : state?.phase === 'checking' ? w.checking
          : <>{count > 0 && w.count(count)}{count > mostTrials && `, ${w.sample(mostTrials)}`}</>}
      </span>
      {busy && <progress value={state.done} max={state.total || 1} />}
    </div>
  )
}

function Found({ search, specs, onUse, now }: { search: Search; specs: InputSpec[]; onUse: (inputs: Record<string, Value>) => void; now: Record<string, Value> }) {
  const { trials, current, phase, setup, error, split } = useSearch(search)!
  const shown = specs.filter((s) => setup.axes.some((a) => a.key === s.key))
  const best = trials.filter((x) => x.score !== null).slice(0, 50)
  const inUse = (x: Trial) => shown.every((s) => (now[s.key] ?? s.defval) === x.inputs[s.key])
  const row = (x: Trial, name: string) => (
    <tr key={name} className={name === w.current ? 'now' : ''}>
      <td>{name}</td>
      {shown.map((s) => <td key={s.key}>{number(Number(x.inputs[s.key]))}</td>)}
      <td className={tone(x.summary?.netProfit ?? 0)}>{x.summary ? signed(x.summary.netProfit) : '–'}</td>
      <td>{x.summary ? number(x.summary.trades) : '–'}</td>
      <td>{ratio(x.summary?.profitFactor ?? null)}</td>
      <td>{x.summary ? percent(x.summary.maxDrawdownPct) : '–'}</td>
      <td className={tone(x.later?.profit ?? 0)}>{x.later ? signed(x.later.profit) : '–'}</td>
      <td>{name !== w.current && <button className="second" disabled={inUse(x)} onClick={() => onUse(x.inputs)}>{w.use}</button>}</td>
    </tr>
  )
  return (
    <div className="trades">
      {setup.byAi && <p className="none">{w.byAi}</p>}
      {error && <p className="error">{w.failed(error)}</p>}
      <p className="none">{w.of(search.market.symbol, ownTimeframe(search.market.timeframe) ?? '', when(split))}</p>
      {phase === 'stopped' && <p className="none">{w.stopped}</p>}
      {phase === 'done' && !error && best.length === 0 && <p className="none">{w.nothing}</p>}
      <table>
        <thead>
          <tr><th>{names.columns[0]}</th>{shown.map((s) => <th key={s.key}>{s.title || s.key}</th>)}<th>{names.netProfit}</th><th>{names.trades}</th><th>{names.profitFactor}</th><th>{names.maxDrawdown}</th>
            <th>{w.later}</th><th /></tr>
        </thead>
        <tbody>
          {current && row(current, w.current)}
          {best.map((x, i) => row(x, String(i + 1)))}
        </tbody>
      </table>
    </div>
  )
}
