import { type FormEvent, useCallback, useEffect, useState } from 'react'
import { api, type RecordChecks, type Recorded, type RecordedDay, type Records, type SymbolInfo } from '../api'
import { Icon } from '../icons'
import { now as clockNow, useCell } from '../live'
import { save as saveFile } from '../share'
import { parse, shown } from '../trading/common'
import { barsOf, DAY, DAYS, gapsOf } from './days'
import { csvOf } from './export'
import { Import } from './Import'
import { clockOf, count, dayMonth, dayName, momentHere, size, w, yearOf } from './words'

const idOf = (r: Recorded) => `${r.source} ${r.symbol}`
const isImport = (r: Recorded) => r.source.startsWith('import/')

/** Everything about what LumenView has recorded. Changes count once they are applied. */
export function Archive({ open, symbols, onClose }: { open: boolean; symbols: Map<string, SymbolInfo>; onClose: () => void }) {
  const [all, setAll] = useState<Records | null>(null)
  const [checks, setChecks] = useState<RecordChecks | null>(null)
  const [days, setDays] = useState<Map<string, RecordedDay[]>>(new Map())
  const [failed, setFailed] = useState(false)
  const [chosen, setChosen] = useState<string | null>(null)
  const [turned, setTurned] = useState<Map<string, boolean>>(new Map())
  const [most, setMost] = useState<string | null>(null)
  const [refill, setRefill] = useState<boolean | null>(null)
  const [importing, setImporting] = useState(false)
  const [said, setSaid] = useState<{ text: string; bad: boolean } | null>(null)
  const at = useCell(clockNow)

  const offset = (all?.clock?.offsetMinutes ?? 0) * 60_000
  const today = Math.floor((at + offset) / DAY) * DAY
  const load = useCallback(async () => {
    try {
      const [records, state] = await Promise.all([api.records(), api.recordChecks()])
      setAll(records)
      setChecks(state)
      setFailed(false)
      const now = Date.now() + (records.clock?.offsetMinutes ?? 0) * 60_000
      const from = (Math.floor(now / DAY) - DAYS + 1) * DAY
      for (const r of records.symbols.filter((x) => x.own && x.ticks && x.ticks[1] >= from)) {
        const found = await api.recordedDays(r.symbol, from, now + DAY)
        setDays((before) => new Map(before).set(idOf(r), found))
      }
    } catch {
      setFailed(true)
    }
  }, [])
  useEffect(() => {
    if (!open) return
    void load()
    const timer = setInterval(() => void load(), 10_000)
    return () => clearInterval(timer)
  }, [load, open])

  if (!all || !checks) return <p className="hint intro" role="status">{failed ? w.failed : w.loading}</p>

  const gigabytes = most ?? shown(all.limits.megabytes / 1000)
  const room = parse(gigabytes)
  const wrong = room === null || !(room >= 0.01 && room <= 4_000_000)
  const active = all.symbols.find((r) => idOf(r) === chosen) ?? all.symbols[0]
  const gaps = [...days.values()].reduce((n, d) => n + gapsOf(d).length, 0)
  const recording = all.symbols.filter((r) => r.recording).length
  const automatic = refill ?? checks.on

  async function apply(e: FormEvent) {
    e.preventDefault()
    if (wrong || !all) return
    try {
      for (const [symbol, on] of turned) await api.recordSymbol(symbol, on)
      if (refill !== null) await api.turnRecordChecks(refill)
      // After damaged limits these are what counts again.
      if (most !== null || all.problem === 'read') {
        const { limits } = all
        await api.recordLimits({ ...limits, on: true, megabytes: Math.round(room * 1000) })
      }
      onClose()
    } catch {
      setSaid({ text: w.unsaved, bad: true })
      void load()
    }
  }
  async function exportTicks(symbol: string) {
    setSaid({ text: w.exporting, bad: false })
    try {
      const file = await csvOf(symbol, today - (DAYS - 1) * DAY, today + DAY)
      saveFile(file, `${symbol.replace(/[^\w.-]/g, '_')}_ticks.csv`)
      setSaid(null)
    } catch {
      setSaid({ text: w.exportFailed, bad: true })
    }
  }

  const tile = (name: string, value: string, under: string, hint?: string) => <div title={hint}><dt>{name}</dt><dd>{value}</dd><dd>{under}</dd></div>
  const checked = checks.running ? w.running : checks.last === null ? w.never : momentHere(checks.last, at)
  return (
    <form className="archive" onSubmit={(e) => void apply(e)}>
      <div className="scroll">
        <dl className="tiles">
          {tile(w.stored, size(all.bytes), w.ofMost(shown(all.limits.megabytes / 1000)))}
          {tile(w.recording, w.symbols(recording), all.limits.on ? w.onlyWhile : w.paused)}
          {tile(w.gaps, count(gaps), gaps === 0 ? w.noGaps : checks.last !== null && !checks.failed ? w.refilled : w.notRefilled, w.gapsHint)}
          {tile(w.lastCheck, checked, checks.failed && !checks.running ? w.checkFailed : checks.on ? w.byItself : w.byHand)}
        </dl>
        {all.problem && <p className="error" role="alert">{w.problems[all.problem]}</p>}
        {all.symbols.length === 0 ? <p className="hint">{w.empty}</p> : (
          <table className="held">
            <thead><tr>{w.columns.map((c) => <th key={c} scope="col">{c}</th>)}</tr></thead>
            <tbody>
              {all.symbols.map((r) => {
                const on = turned.get(r.symbol) ?? r.choice ?? r.recording
                const found = days.get(idOf(r))
                const missed = found && gapsOf(found).length
                const off = r.own && !on && !r.ticks
                return (
                  <tr key={idOf(r)} aria-selected={r === active} onClick={() => setChosen(idOf(r))}>
                    <th scope="row"><button type="button" onClick={() => setChosen(idOf(r))}>{r.symbol}</button>{!r.own && <small title={isImport(r) ? w.importedHint : r.source}>{isImport(r) ? w.imported : w.otherAccount}</small>}</th>
                    <td className={r.ticks ? undefined : 'muted'}>{r.ticks ? (today - r.ticks[0] < 300 * DAY ? dayMonth : yearOf)(r.ticks[0]) : off ? w.off : w.soon}</td>
                    <td className={r.candles === null ? 'muted' : undefined}>{r.candles === null ? w.none : yearOf(r.candles)}</td>
                    <td className="muted" title={w.noDepth}>{w.off}</td>
                    <td className={missed ? 'warn' : 'muted'}>{missed || w.none}</td>
                    <td>{size(r.bytes)}</td>
                    <td>{r.own && <input type="checkbox" role="switch" aria-label={w.record(r.symbol)} checked={on} onClick={(e) => e.stopPropagation()} onChange={(e) => setTurned(new Map(turned).set(r.symbol, e.target.checked))} />}</td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        )}
        {active?.own && <Days of={active} days={days.get(idOf(active)) ?? []} now={at + offset} />}
        <div className="limits">
          <label className="option">
            <span>{w.most}<small>{w.mostHint}</small></span>
            <span className="unit"><input inputMode="decimal" value={gigabytes} aria-invalid={wrong} onChange={(e) => setMost(e.target.value)} /><i>GB</i></span>
          </label>
          <label className="option">
            <span>{w.refill}<small>{w.refillHint}</small></span>
            <input type="checkbox" role="switch" checked={automatic} onChange={(e) => setRefill(e.target.checked)} />
          </label>
        </div>
      </div>
      <footer>
        <div className="doing">
          <button type="button" onClick={() => void api.openRecords().catch(() => setSaid({ text: w.notOpened, bad: true }))}><Icon name="folder-open" size={15} />{w.open}</button>
          <button type="button" disabled={!active?.own || !active.ticks} title={active && w.exportHint(active.symbol)} onClick={() => active && void exportTicks(active.symbol)}><Icon name="download" size={15} />{w.export}</button>
          <button type="button" onClick={() => setImporting(true)}><Icon name="upload" size={15} />{w.import}</button>
          {said && <span className={said.bad ? 'error' : 'hint'} role={said.bad ? 'alert' : 'status'}>{said.text}</span>}
        </div>
        <button type="button" onClick={onClose}>{w.cancel}</button>
        <button className="primary" disabled={wrong}>{w.apply}</button>
      </footer>
      {importing && <Import symbols={symbols} onClose={() => { setImporting(false); void load() }} />}
    </form>
  )
}

/** One bar for each day, from midnight at the top to midnight at the bottom. */
function Days({ of, days, now }: { of: Recorded; days: RecordedDay[]; now: number }) {
  const bars = barsOf(days, of.candles, now)
  const gaps = gapsOf(days).sort((a, b) => b.from - a.from)
  const range = (from: number, to: number) => w.until(`${dayName(from)}, ${clockOf(from)}`, Math.floor(from / DAY) === Math.floor(to / DAY) ? clockOf(to) : `${dayName(to)}, ${clockOf(to)}`)
  return (
    <section className="days" aria-label={w.last30(of.symbol)}>
      <header>
        <h3>{w.last30(of.symbol)}</h3>
        <ul>{(['all', 'candles', 'gap'] as const).map((x) => <li key={x} className={x}>{w.legend[x]}</li>)}</ul>
      </header>
      <ol>
        {bars.map((b) => (
          <li key={b.day} className={b.kind} title={w.dayOf(dayName(b.day), count(b.count))}>
            <i>{b.gaps.map(([from, to]) => <b key={from} style={{ top: `${from * 100}%`, height: `max(2px, ${(to - from) * 100}%)` }} />)}</i>
            {new Date(b.day).getUTCDay() === 1 && <span>{dayMonth(b.day)}</span>}
          </li>
        ))}
      </ol>
      <ul className="missed">
        {gaps.slice(0, 2).map((g) => <li key={g.from}><span>{range(g.from, g.to)}</span><small>{w.reasons[g.reason]}</small></li>)}
        {gaps.length > 2 && <li className="rest" title={gaps.slice(2, 12).map((g) => `${range(g.from, g.to)}, ${w.reasons[g.reason]}`).join('\n')}>{w.more(gaps.length - 2)}</li>}
        {gaps.length === 0 && <li className="rest">{of.ticks ? w.gapless : w.noTicks}</li>}
      </ul>
    </section>
  )
}
