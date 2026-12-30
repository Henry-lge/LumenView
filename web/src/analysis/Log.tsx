import { useContext, useEffect, useState } from 'react'
import { type State, call } from '../api'
import { Exporting } from '../export'
import { price } from '../format'
import { Icon } from '../icons'
import { now, useCell } from '../live'
import { save } from '../share'
import { Drop } from './Drop'
import { eventKinds, type Events, exportedEvents, filtered } from './events'
import type { Analysis, Note } from './types'
import { moment, noteText, shortMoment, w } from './words'

const day = 86_400_000
/** In days. 0: only what the analysis tells anyway. */
const periods = [0, 1, 7, 30] as const
type Period = (typeof periods)[number]
const dayOf = (time: number) => Math.floor(time / day)

/** What happened lately. The menu goes further back, filters, and writes a file. */
export function Log({ a, state, onHide }: { a: Analysis; state: State; onHide: () => void }) {
  const all = useContext(Exporting)?.events
  const clock = useCell(now) + (state.clockOffset ?? 0) * 1000
  const [period, setPeriod] = useState<Period>(0)
  const [kinds, setKinds] = useState<Note['kind'][]>([])
  const [past, setPast] = useState<Events | null>(null)
  const [failed, setFailed] = useState(false)
  const newest = a.log[0]?.time
  useEffect(() => {
    if (period === 0) return
    let over = false
    call<Events>('analysis/events', { symbol: a.symbol, days: period }).then((e) => { if (!over) { setPast(e); setFailed(false) } }, () => !over && setFailed(true))
    return () => { over = true }
    // Something new in the short list is new in the long one, too.
  }, [a.symbol, period, newest])
  const known = period === 0 ? a.log : (past?.events ?? [])
  const shown = filtered(known, { kinds, timeframe: null, since: period === 1 ? dayOf(clock) * day : null })
  const name = period !== 0 ? w.since[period] : a.log.every((n) => dayOf(n.time) === dayOf(clock)) ? w.today : w.lastDays
  const file = (format: 'csv' | 'json') => save(
    new Blob([exportedEvents(a.symbol, shown, format)], { type: format === 'csv' ? 'text/csv' : 'application/json' }),
    `lumenview_${a.symbol.replace(/[^\w.-]/g, '_')}_${new Date(clock).toISOString().slice(0, 10)}.${format}`,
  )
  return (
    <section className="events" aria-label={w.log}>
      <header>
        <h2>{all ? <button type="button" title={w.openWide} onClick={all}>{w.log}<Icon name="maximize-2" size={12} /></button> : w.log}</h2>
        <Drop label={w.filterLog} title={w.filterLog} width={240} side="right" button={() => <>{kinds.length > 0 && <Icon name="funnel" size={12} />}{name}</>}>
          {(close) => (
            <>
              <h2>{w.logSince}</h2>
              {periods.map((p) => <button key={p} aria-current={p === period || undefined} onClick={() => { setPeriod(p); setPast(null) }}><span>{w.since[p]}</span>{p === period && <Icon name="check" size={14} />}</button>)}
              <hr /><h2>{w.logKinds}</h2>
              {eventKinds.map((k) => {
                const on = kinds.includes(k)
                return <button key={k} aria-pressed={on} onClick={() => setKinds(on ? kinds.filter((x) => x !== k) : [...kinds, k])}><span>{w.logKind[k]}</span>{on && <Icon name="check" size={14} />}</button>
              })}
              <hr /><h2>{w.logSave}</h2>
              {(['csv', 'json'] as const).map((f) => <button key={f} disabled={shown.length === 0} onClick={() => { file(f); close() }}><span>{f === 'csv' ? w.asCsv : w.asJson}</span></button>)}
              <hr /><button onClick={onHide}><span>{w.hideLog}</span></button>
            </>
          )}
        </Drop>
      </header>
      {failed && period !== 0 ? <p className="hint">{w.logFailed}</p> : shown.length === 0 && (period === 0 || past) && <p className="hint">{kinds.length > 0 || period !== 0 ? w.logEmpty : w.noLog}</p>}
      <ol>
        {shown.map((n, i) => (
          <li key={`${n.time} ${n.kind} ${n.timeframe} ${n.level} ${n.high} ${i}`}>
            <time title={moment(n.time)}>{shortMoment(n.time, clock)}</time><i className={n.kind} /><span title={noteText(n)}>{noteText(n)}</span>{n.price !== null && <b>{price(n.price, a.digits)}</b>}
          </li>
        ))}
      </ol>
    </section>
  )
}
