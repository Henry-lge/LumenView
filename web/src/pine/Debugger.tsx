import { useEffect, useRef, useState } from 'react'
import { Icon } from '../icons'
import { t } from '../strings'
import { when } from './numbers'
import type { Inspected } from './protocol'
import { type PineStore, usePine } from './store'

const w = t.pine.debug

/** What the variables of a script hold at a candle, and what it wrote to its log. */
export function Debugger({ store, chart, id, onLine }: { store: PineStore; chart: string; id: string | null; onLine: (line: number) => void }) {
  const { logs: all, status } = usePine(store)
  const logs = id === null ? undefined : all[id]
  const now = id === null ? undefined : status[id]
  const [page, setPage] = useState<'values' | 'log'>('values')
  // null: the newest candle.
  const [at, setAt] = useState<number | null>(null)
  const [found, setFound] = useState<Inspected | null>(null)
  const wanted = useRef<(() => Promise<Inspected | null>) | null>(null)
  const busy = useRef(false)

  useEffect(() => store.onHover(chart, setAt), [store, chart])
  useEffect(() => {
    if (id === null) return setFound(null)
    // The pointer is faster than a script: only the newest wish counts.
    wanted.current = () => store.inspect(id, at)
    if (busy.current) return
    busy.current = true
    void (async () => {
      while (wanted.current) {
        const ask = wanted.current
        wanted.current = null
        setFound(await ask())
      }
      busy.current = false
    })()
  }, [store, id, at, logs, now])
  const step = (by: number) => found && setAt(store.timeBeside(chart, found.time, by))

  if (id === null) return <aside className="debugger"><p className="hint">{w.notRunning}</p></aside>
  return (
    <aside className="debugger" aria-label={w.title}>
      <div className="bar">
        <nav className="segments">
          <button aria-pressed={page === 'values'} onClick={() => setPage('values')}>{w.values}</button>
          <button aria-pressed={page === 'log'} onClick={() => setPage('log')}>{w.log(logs?.length ?? 0)}</button>
        </nav>
        {page === 'values' && <>
          <button className="icon" aria-label={w.earlier} title={w.earlier} disabled={!found} onClick={() => step(-1)}><Icon name="chevron-left" size={15} /></button>
          <button className="icon" aria-label={w.later} title={w.later} disabled={!found} onClick={() => step(1)}><Icon name="chevron-right" size={15} /></button>
          <button className="quiet" disabled={at === null} onClick={() => setAt(null)}>{w.newest}</button>
        </>}
      </div>
      {page === 'values' ? (
        <div className="scroll">
          <p className="hint">{found ? w.at(when(found.time)) : w.nothing}</p>
          {found?.fault && <p className="error">{w.stopped(found.fault.line, found.fault.message)}</p>}
          {found && found.variables.length === 0 && <p className="hint">{w.noVariables}</p>}
          <table>
            <tbody>
              {found?.variables.map((v) => (
                <tr key={`${v.line} ${v.name}`}>
                  <th><button title={w.toLine(v.line)} onClick={() => onLine(v.line)}>{v.name}</button></th>
                  <td>{v.value}{v.before !== null && v.before !== v.value && <small>{w.before(v.before)}</small>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <div className="scroll">
          {logs?.length ? <ol className="log">{logs.toReversed().map((text, i) => <li key={logs.length - i} className={/^\[[^\]]*\] (error|warning):/.exec(text)?.[1]}>{text}</li>)}</ol> : <p className="hint">{w.noLog}</p>}
        </div>
      )}
    </aside>
  )
}
