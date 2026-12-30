import { useState, useSyncExternalStore } from 'react'
import { useAway } from '../away'
import { withPercent } from '../format'
import { Icon } from '../icons'
import { locale } from '../lang'
import { t } from '../strings'
import { type Aim, useAim } from './axes'
import type { Prepared } from './protocol'
import type { Active, PineStore } from './store'
import { enough, fewWindows, type Verdict, verdict, type Walk, type WalkState, type Window } from './walk'

const w = t.pine.walk
const one = new Intl.NumberFormat(locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 })
const tiny = new Intl.NumberFormat(locale, { maximumSignificantDigits: 1 })
const whole = new Intl.NumberFormat(locale, { maximumFractionDigits: 0 })
/** A share with its sign, one unit of a currency pair earns very small ones. */
function signed(x: number): string {
  const p = x * 100
  return `${p > 0 ? '+' : ''}${withPercent((p !== 0 && Math.abs(p) < 0.05 ? tiny : one).format(p).replace('-', '−'))}`
}
const share = (x: number) => withPercent(whole.format(x * 100))
const tone = (x: number) => (x > 0 ? 'up' : x < 0 ? 'down' : '')
const day = (ms: number, year?: 'numeric') => new Date(ms).toLocaleDateString(locale, { timeZone: 'UTC', day: '2-digit', month: '2-digit', year })

const nothing = () => () => {}
const useWalk = (walk: Walk | undefined): WalkState | undefined => useSyncExternalStore(walk?.subscribe ?? nothing, () => walk?.state)

/** Sets it up and starts it, in the header of the tester. */
export function WalkTools({ store, active, script, walk, before }: { store: PineStore; active: Active; script: Prepared; walk: Walk | undefined; before: Aim | undefined }) {
  const state = useWalk(walk)
  const { aim, count, fields } = useAim(script, active.inputs, walk?.state.setup ?? before)
  const [weeks, setWeeks] = useState({ search: walk?.state.setup.search ?? 12, test: walk?.state.setup.test ?? 4 })
  const [open, setOpen] = useState(false)
  const [notYet, setNotYet] = useState(false)
  const box = useAway(open, () => setOpen(false))
  const ready = count > 0 && weeks.search >= 1 && weeks.test >= 1
  const start = () => {
    setNotYet(store.walk(active.id, { ...aim, ...weeks }) === null)
    setOpen(false)
  }
  return (
    <div className="walk-tools">
      {notYet && <span className="error" role="alert">{t.pine.search.notYet}</span>}
      <div className="drop above right" ref={box}>
        <button className="second" aria-expanded={open} title={w.settings} onClick={() => setOpen(!open)}><Icon name="settings" size={14} />{w.setup(weeks.search, weeks.test)}</button>
        {open && (
          <form className="menu search-fields" onSubmit={(e) => { e.preventDefault(); if (ready) start() }}>
            <div className="fields">
              {(['search', 'test'] as const).map((k) => (
                <label key={k}>{w.weeks[k]}<input type="number" min={1} max={520} step={1} value={weeks[k] || ''} aria-invalid={weeks[k] < 1} onChange={(e) => setWeeks({ ...weeks, [k]: Math.max(0, Math.floor(e.target.valueAsNumber || 0)) })} /></label>
              ))}
            </div>
            {count === 0 && script.inputs.length === 0 ? <p className="hint">{t.pine.search.none}</p> : fields}
          </form>
        )}
      </div>
      {state?.phase === 'running' ? <button className="second" onClick={() => walk!.stop()}>{w.stop}</button>
        : <button className="primary" disabled={!ready} onClick={start}>{walk ? w.again : w.start}</button>}
    </div>
  )
}

function headline(walk: Walk | undefined, state: WalkState | undefined, v: Verdict | null): [string, string] {
  if (!walk || !state || !v) return [w.never, w.neverMore]
  const { setup, windows, phase, done, total, error } = state
  if (windows.length === 0) return [w.tooShort(one.format(walk.weeks), setup.search + setup.test), w.tooShortMore]
  if (phase === 'running') return [w.running(share(total ? done / total : 0)), w.kept]
  if (error) return [t.pine.search.failed(error), '']
  if (phase === 'stopped') return [w.stopped, '']
  if (v.count === 0) return [w.nothing, w.nothingMore]
  if (v.count < fewWindows) return [w.few(v.count), w.perWeek]
  if (v.kept === null) return [w.noProfit, w.perWeek]
  if (v.kept <= 0) return [w.noneLeft, w.perWeek]
  return [(v.kept < enough ? w.little : w.much)(share(v.kept)), w.kept]
}

/** What the search found, window by window, and what became of it in the weeks after. */
export function WalkPage({ walk }: { walk: Walk | undefined }) {
  const state = useWalk(walk)
  const v = state ? verdict(state.windows, state.setup) : null
  const [head, more] = headline(walk, state, v)
  const windows = state?.windows ?? []
  return (
    <div className="walk">
      <div className="walk-head">
        <div role="status"><strong>{head}</strong><p>{more}</p></div>
        {v && v.count > 0 && (
          <dl>
            <div><dt>{w.together}</dt><dd className={tone(v.together)}>{signed(v.together)}</dd></div>
            <div><dt>{w.positive}</dt><dd>{w.of(v.positive, v.count)}</dd></div>
            <div><dt>{w.drawdown}</dt><dd>{signed(0 - v.drawdown)}</dd></div>
          </dl>
        )}
      </div>
      {state?.setup.byAi && <p className="hint">{t.pine.search.byAi}</p>}
      {windows.length > 0 && <Windows windows={windows} finished={state!.phase !== 'running'} />}
      {windows.length > 0 && (
        <footer>
          <span><i />{w.legend.search}</span><span><i className="up" />{w.legend.up}</span><span><i className="down" />{w.legend.down}</span>
          <span>{w.note(walk!.spread)}</span>
        </footer>
      )}
    </div>
  )
}

function Windows({ windows, finished }: { windows: Window[]; finished: boolean }) {
  const [first, last] = [windows[0]!, windows.at(-1)!]
  const at = (time: number) => ((time - first.from) / (last.to - first.from)) * 100
  const second = first.split + (first.split - first.from)
  const dates = [first.from, first.split, second, last.to].filter((x, i, all) => i === 0 || i === 3 || (at(x) - at(all[i - 1]!) > 7 && at(x) < 93))
  return (
    <div className="walk-windows">
      <ol>
        {windows.map((x, i) => (
          <li key={x.from} title={w.range(day(x.from, 'numeric'), day(x.split, 'numeric'), day(x.to, 'numeric'))}>
            <span>{w.window(i + 1)}</span>
            <div>
              <i style={{ left: `${at(x.from)}%`, width: `calc(${at(x.split) - at(x.from)}% - 3px)` }}><b>{x.searched !== null ? w.searched(signed(x.searched)) : finished ? w.noBest : w.waiting}</b></i>
              <i className={x.tested === null ? 'open' : tone(x.tested)} style={{ left: `${at(x.split)}%`, width: `calc(${at(x.to) - at(x.split)}% - 3px)` }} />
              {x.tested !== null && <em className={tone(x.tested)} style={{ left: `calc(${at(x.to)}% + 6px)` }}>{signed(x.tested)}</em>}
            </div>
          </li>
        ))}
      </ol>
      <div className="walk-dates" aria-hidden>{dates.map((x, i) => <span key={x} style={{ left: `${at(x)}%` }} className={i === dates.length - 1 ? 'end' : ''}>{day(x)}</span>)}</div>
    </div>
  )
}
