import { useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import type { Alarms } from '../alarms'
import { call, type State, type SymbolInfo } from '../api'
import { useModal } from '../away'
import type { Timeframe } from '../core/feed'
import { labelOf } from '../feed'
import { price } from '../format'
import { Icon } from '../icons'
import { pick } from '../lang'
import { now } from '../live'
import type { PineStore } from '../pine/store'
import { save } from '../share'
import { t } from '../strings'
import { activeOf, symbolsOf, type WatchlistStore } from '../watchlists/store'
import { Drop } from './Drop'
import { askAll, asExpected, chosen, type EventLog, fileOfLines, type Group, groups, type Line, linesOf, usualGroups } from './eventLog'
import { longestPeriod } from './events'
import { signed } from './studyWords'
import { eventWords as words, unitName, w } from './words'

const day = 86_400_000
/** As many as the program watches at once. */
const mostSymbols = 50
/** More lines would only make the page slow. */
const mostLines = 500
const frames = ['M15', 'H1', 'H4', 'D1'] as const
const midnight = (time: number) => Math.floor(time / day) * day
const input = (time: number) => new Date(time).toISOString().slice(0, 10)
const stamp = (time: number) => {
  const text = new Date(time).toISOString()
  return `${pick(`${text.slice(8, 10)}.${text.slice(5, 7)}.`, `${text.slice(8, 10)}/${text.slice(5, 7)}`)}, ${text.slice(11, 16)}`
}

type NewAlarm = Parameters<Alarms['add']>[0]
/** What an alarm can wait for. */
const alarmOf = (group: Group, symbol: string, timeframe: Timeframe): NewAlarm | null => {
  switch (group) {
    case 'setup': case 'divergence': return { kind: group, symbol, timeframe }
    case 'bos': case 'choch': case 'sweep': return { kind: 'structure', symbol, timeframe, what: group }
    default: return null
  }
}

interface Props {
  symbol: string
  timeframe: Timeframe
  state: State
  symbols: Map<string, SymbolInfo>
  watchlists: WatchlistStore
  alarms: Alarms
  pine: PineStore
  onShow: (symbol: string, timeframe: Timeframe | null, time: number) => void
  onClose: () => void
}

/** Everything that happened, in one chart or in all of the watchlist. */
export function EventWindow({ symbol, timeframe, state, symbols, watchlists, alarms, pine, onShow, onClose }: Props) {
  const box = useModal('.segments button[aria-pressed="true"]')
  const [clock] = useState(() => now.value + (state.clockOffset ?? 0) * 1000)
  const [period, setPeriod] = useState<1 | 7 | 30 | 'own'>(7)
  const [own, setOwn] = useState({ from: midnight(clock) - 6 * day, to: midnight(clock) })
  const [only, setOnly] = useState('')
  const [frame, setFrame] = useState<Timeframe | ''>('')
  const [strength, setStrength] = useState(2)
  const [wanted, setWanted] = useState(usualGroups)
  const book = useSyncExternalStore(watchlists.subscribe, watchlists.snapshot)
  const { notices } = useSyncExternalStore(pine.subscribe, pine.snapshot)

  const listed = [...new Set([symbol, ...symbolsOf(activeOf(book))])].filter((s) => symbols.has(s))
  const asked = (only ? [only] : listed.slice(0, mostSymbols)).join('\n')
  const days = period === 'own' ? longestPeriod : period
  const [logs, setLogs] = useState<Map<string, EventLog | null>>(new Map())
  useEffect(() => {
    let alive = true
    setLogs(new Map())
    void askAll(asked.split('\n'), (s) => call<EventLog>('analysis/eventLog', { symbol: s, days }), (s, log) => setLogs((had) => new Map(had).set(s, log)), () => alive)
    return () => void (alive = false)
  }, [asked, days])

  const count = asked.split('\n').length
  const failed = [...logs.values()].filter((l) => l === null).length
  const [from, to] = period === 'own' ? [own.from, own.to + day - 1] : [period === 1 ? midnight(clock) : 0, Infinity]
  const lines = useMemo(() => {
    const told = notices.filter((n) => n.about === undefined && n.symbol !== '' && (only === '' || n.symbol === only)).map((n): Line => ({
      time: n.time, symbol: n.symbol, timeframe: n.timeframe ?? null, group: 'alarm', text: n.text, digits: symbols.get(n.symbol)?.digits ?? 5, unit: 'pips', is: null,
    }))
    return [...[...logs.values()].flatMap((l) => (l ? linesOf(l) : [])), ...told].filter((l) => l.time >= from && l.time <= to)
  }, [logs, notices, only, symbols, from, to])
  const shown = useMemo(() => chosen(lines, { groups: wanted, timeframe: frame || null, from, to, strength }), [lines, wanted, frame, from, to, strength])

  const file = (format: 'csv' | 'json') => save(
    new Blob([fileOfLines(shown, format)], { type: format === 'csv' ? 'text/csv' : 'application/json' }),
    `lumenview_${(only || 'events').replace(/[^\w.-]/g, '_')}_${input(clock)}.${format}`,
  )
  const [forSymbol, forFrame] = [only || symbol, frame || (frames.find((f) => f === timeframe) ?? 'M15')]
  const possible = groups.flatMap((g) => {
    const alarm = wanted.includes(g) ? alarmOf(g, forSymbol, forFrame) : null
    return alarm ? [{ g, alarm }] : []
  })
  const [added, setAdded] = useState<{ text: string } | null>(null)
  const show = (l: Line) => {
    onShow(l.symbol, frames.find((f) => f === l.timeframe) ?? null, l.time)
    onClose()
  }

  return (
    <dialog ref={box} className="event-window" aria-label={w.log} onCancel={onClose}>
      <header>
        <h1>{w.log}</h1>
        <Drop label={words.save} className="save" width={200} side="right" button={() => <><Icon name="download" size={16} />{words.save}</>}>
          {(close) => (['csv', 'json'] as const).map((f) => <button key={f} disabled={shown.length === 0} onClick={() => { file(f); close() }}><span>{f === 'csv' ? w.asCsv : w.asJson}</span></button>)}
        </Drop>
        <button className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={18} /></button>
      </header>
      <div className="wanted">
        <div className="segments" role="group" aria-label={w.logSince}>
          {([1, 7, 30, 'own'] as const).map((p) => <button key={p} type="button" aria-pressed={p === period} onClick={() => setPeriod(p)}>{p === 'own' ? w.logSince : w.since[p]}</button>)}
        </div>
        <select aria-label={words.symbol} value={only} onChange={(e) => setOnly(e.target.value)}>
          <option value="">{words.allSymbols}</option>
          {listed.map((s) => <option key={s}>{s}</option>)}
        </select>
        <select aria-label={words.timeframe} value={frame} onChange={(e) => setFrame(e.target.value as Timeframe | '')}>
          <option value="">{words.allFrames}</option>
          {frames.map((f) => <option key={f} value={f}>{labelOf(f)}</option>)}
        </select>
        <label title={words.strengthHint}>{words.least}<input type="number" min={1} max={5} value={strength} onChange={(e) => setStrength(Math.min(5, Math.max(1, Math.round(Number(e.target.value)) || 1)))} /></label>
      </div>
      <div className="kinds" role="group" aria-label={w.logKinds}>
        {groups.map((g) => <button key={g} type="button" aria-pressed={wanted.includes(g)} title={g === 'alarm' ? words.alarmHint : undefined} onClick={() => setWanted(groups.filter((x) => (x === g) !== wanted.includes(x)))}>{words.groups[g]}</button>)}
        <button type="button" disabled title={words.aiHint}>{words.ai}</button>
        {period === 'own' && (
          <span className="own">
            <input type="date" aria-label={words.from} value={input(own.from)} min={input(clock - longestPeriod * day)} max={input(own.to)} onChange={(e) => e.target.value && setOwn({ ...own, from: Date.parse(e.target.value) })} />
            <input type="date" aria-label={words.to} value={input(own.to)} min={input(own.from)} max={input(clock)} onChange={(e) => e.target.value && setOwn({ ...own, to: Date.parse(e.target.value) })} />
          </span>
        )}
      </div>
      <div className="lines">
        <table>
          <thead><tr>{words.columns.map((c) => <th key={c} scope="col">{c}</th>)}<th /></tr></thead>
          <tbody>
            {shown.slice(0, mostLines).map((l, i) => (
              <tr key={`${l.symbol} ${l.time} ${l.timeframe} ${l.text} ${i}`} onClick={() => show(l)}>
                <td>{stamp(l.time)}</td><td>{l.symbol}</td><td>{l.timeframe}</td><td title={l.text}>{l.text}</td>
                <td>{l.is?.price != null && price(l.is.price, l.digits)}</td><td>{l.is?.strength != null && (l.is.scale === 10 ? words.ofTen(l.is.strength) : words.strength(l.is.strength))}</td>
                <Later line={l} />
                <td><button type="button" className="icon" aria-label={words.show(l.text)} title={w.asLines} onClick={(e) => { e.stopPropagation(); show(l) }}><Icon name="crosshair" size={16} /></button></td>
              </tr>
            ))}
          </tbody>
        </table>
        {shown.length === 0 && logs.size === count && <p className="hint">{failed === count ? w.logFailed : w.logEmpty}</p>}
      </div>
      <footer>
        <span role="status">
          {logs.size < count ? words.loading(logs.size, count) : words.count(Math.min(shown.length, mostLines), lines.length)}
          {failed > 0 && logs.size === count && ` ${words.missing(failed)}`}
        </span>
        {added && <span role="status">{added.text}</span>}
        <Drop label={words.alarm} className="as-alarm" width={260} side="right" button={() => words.alarm}>
          {(close) => (
            <>
              <h2>{forSymbol} {forFrame}</h2>
              {possible.length === 0 && <p className="hint">{words.noAlarm}</p>}
              {possible.map(({ g, alarm }) => <button key={g} onClick={() => { setAdded({ text: alarms.add(alarm) ? words.added(words.groups[g], forSymbol, forFrame) : words.full }); close() }}><span>{words.groups[g]}</span></button>)}
            </>
          )}
        </Drop>
      </footer>
    </dialog>
  )
}

function Later({ line: { is: h, unit } }: { line: Line }) {
  if (!h) return <td />
  const good = asExpected(h)
  const tone = h.outcome ? (good ? 'up' : 'down') : good && h.later ? (h.later > 0 ? 'up' : 'down') : undefined
  const text = h.outcome ? words.outcome[h.outcome] : h.kind === 'setupActive' || h.later === null ? '' : `${signed(h.later, 1, 1)} ${unitName(unit, h.later)}`
  return <td className={tone} title={h.outcome && h.direction === 'down' ? words.askHint : undefined}>{text}</td>
}
