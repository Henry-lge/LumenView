import { useEffect, useRef, useState } from 'react'
import { ApiError, type ImportFile, type ImportZone, type SymbolInfo } from '../api'
import { useModal } from '../away'
import { Icon } from '../icons'
import { replay } from '../practice/replay'
import { isThere, lookAt, store, symbolFor, symbolIn, tablesOf, type TickFile } from './files'
import { count, many, monthOf, w } from './words'

type Step = 'waiting' | 'reading' | 'storing' | 'stored'
interface Row { file: TickFile; step: Step; found: ImportFile | null; failed: string | null }

const why = (e: unknown) => {
  const code = e instanceof ApiError ? (e.code as string) : ''
  return code === 'noRoom' ? w.refusals.noRoom : code === 'storage' ? w.refusals.storage : w.refusals.other
}

/** Reads files that the user has downloaded, shows what is in them, and stores them if the user agrees. */
export function Import({ symbols, onClose }: { symbols: Map<string, SymbolInfo>; onClose: () => void }) {
  const box = useModal()
  const picker = useRef<HTMLInputElement>(null)
  const [rows, setRows] = useState<Row[]>([])
  const [symbol, setSymbol] = useState('')
  const [zone, setZone] = useState<ImportZone>('est')
  const [refused, setRefused] = useState<string[]>([])
  const [storing, setStoring] = useState(false)
  const closed = useRef(false)
  // Whatever began for another symbol or clock no longer counts.
  const round = useRef(0)
  useEffect(() => () => { closed.current = true }, [])

  const change = (id: string, to: Partial<Row>) => setRows((all) => all.map((r) => (r.file.id === id ? { ...r, ...to } : r)))
  const waiting = rows.find((r) => r.step === 'waiting' && !r.found && !r.failed)
  const reading = rows.some((r) => r.step === 'reading')
  useEffect(() => {
    if (!waiting || reading || storing || !symbol) return
    const mine = round.current
    const stopped = () => closed.current || round.current !== mine
    const { file } = waiting
    change(file.id, { step: 'reading' })
    lookAt(file, symbol, zone, stopped).then(
      (found) => { if (!stopped()) change(file.id, { step: 'waiting', found }) },
      (e: unknown) => { if (!stopped()) change(file.id, { step: 'waiting', failed: why(e) }) },
    )
  }, [waiting, reading, storing, symbol, zone])

  const again = () => {
    round.current++
    setRows((all) => all.map((r) => (r.step === 'stored' ? r : { ...r, step: 'waiting', found: null, failed: null })))
  }
  async function add(files: File[]) {
    const { tables, refused: bad } = await tablesOf(files)
    setRefused(bad)
    setRows((all) => [...all, ...tables.filter((t) => !all.some((r) => r.file.id === t.id)).map((file): Row => ({ file, step: 'waiting', found: null, failed: null }))])
    if (!symbol) setSymbol(tables.map((t) => symbolFor(symbolIn(t.name), symbols.keys())).find((s) => s) ?? '')
  }
  const wanted = rows.filter((r) => r.step === 'waiting' && r.found && r.found.ticks > 0 && !isThere(r.found))
  const done = rows.some((r) => r.step === 'stored') && wanted.length === 0
  async function run() {
    setStoring(true)
    for (const { file } of wanted) {
      if (closed.current) return
      change(file.id, { step: 'storing' })
      try {
        await store(file, symbol, zone, () => closed.current)
        replay.moreTicks()
        change(file.id, { step: 'stored' })
      } catch (e) {
        change(file.id, { step: 'waiting', failed: why(e) })
        break
      }
    }
    setStoring(false)
  }

  const nameOf = (r: Row) => {
    const name = symbolIn(r.file.name)
    return name && r.found?.first ? `${name}, ${monthOf((r.found.first + r.found.last!) / 2)}` : r.file.name
  }
  const stateOf = (r: Row): [tone: string, text: string] => {
    const f = r.found
    if (r.failed) return ['bad', r.failed]
    if (r.step !== 'waiting') return r.step === 'stored' ? ['good', w.storedNow] : ['off', r.step === 'storing' ? w.storing : w.reading]
    if (!f) return ['off', w.waiting]
    if (f.ticks === 0) return ['bad', w.broken]
    if (isThere(f)) return ['off', w.there]
    const broken = f.broken > 0 ? `, ${w.brokenLines(count(f.broken))}` : ''
    return f.gaps.length > 0 ? ['warn', w.gapsIn(f.gaps.length, f.moreGaps) + broken] : [broken ? 'warn' : 'good', w.complete + broken]
  }
  return (
    <dialog ref={box} className="import" aria-label={w.import} onCancel={(e) => { e.stopPropagation(); onClose() }}>
      <header>
        <h1>{w.import}</h1>
        <button type="button" className="icon" aria-label={w.cancel} title={w.cancel} onClick={onClose}><Icon name="x" size={18} /></button>
      </header>
      <p>{w.intro}</p>
      {rows.length > 0 && (
        <ul className="files">
          {rows.map((r) => {
            const [tone, text] = stateOf(r)
            return (
              <li key={r.file.id} className={tone} title={r.file.name}>
                <b>{nameOf(r)}</b><span>{r.found && !isThere(r.found) && r.found.ticks > 0 && w.ticks(many(r.found.ticks))}</span><small>{text}</small>
                {!storing && r.step !== 'stored' && <button type="button" className="icon" aria-label={w.removeFile(r.file.name)} title={w.removeFile(r.file.name)} onClick={() => { if (r.step === 'reading') again(); setRows((all) => all.filter((x) => x.file.id !== r.file.id)) }}><Icon name="x" size={14} /></button>}
              </li>
            )
          })}
        </ul>
      )}
      <input ref={picker} type="file" multiple hidden accept=".csv,.zip,.txt" onChange={(e) => { void add([...(e.target.files ?? [])]); e.target.value = '' }} />
      <button type="button" className="plus" disabled={storing} onClick={() => picker.current?.click()}><Icon name="plus" size={15} />{rows.length ? w.moreFiles : w.chooseFiles}</button>
      {refused.length > 0 && <p className="error" role="alert">{w.refused(refused.join(', '))}</p>}
      <div className="pair">
        <label>{w.symbolAt}
          <select value={symbol} disabled={storing} onChange={(e) => { setSymbol(e.target.value); again() }}>
            <option value="" disabled>{w.chooseSymbol}</option>
            {[...symbols.keys()].sort().map((s) => <option key={s}>{s}</option>)}
          </select>
        </label>
        <label>{w.clock}
          <select value={zone} disabled={storing} onChange={(e) => { setZone(e.target.value as ImportZone); again() }}>
            {(['est', 'utc'] as const).map((z) => <option key={z} value={z}>{w.zones[z]}</option>)}
          </select>
        </label>
      </div>
      <p className="note"><Icon name="info" size={15} /><span>{w.importNote}</span></p>
      <footer>
        <button type="button" onClick={onClose}>{done ? w.done : w.cancel}</button>
        <button type="button" className="primary" disabled={wanted.length === 0 || storing || reading || !!waiting} onClick={() => void run()}>{storing ? w.storing : rows.length > 0 && wanted.length === 0 && !reading && !waiting ? w.nothing : w.importNow(wanted.length)}</button>
      </footer>
    </dialog>
  )
}
