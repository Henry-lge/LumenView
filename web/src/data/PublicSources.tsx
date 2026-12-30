import { type FormEvent, type ReactNode, useEffect, useId, useState } from 'react'
import { api, type Recorded, type SymbolInfo } from '../api'
import { now, useCell } from '../live'
import { choose, Followed, type Gauges, gauges, sources, turn } from '../markets/figures'
import { w as markets } from '../markets/words'
import { Import } from './Import'
import { ofFiles, ofGauges, ofSource, type Standing } from './standing'
import { w } from './words'

const files = new Followed<Recorded[]>(async () => (await api.records()).symbols, 60_000)

/** Figures that anybody can have, and files that the user has downloaded. What is changed here counts at once. */
export function PublicSources({ symbols }: { symbols: Map<string, SymbolInfo> }) {
  useEffect(() => {
    const ends = [sources.follow(), gauges.follow(), files.follow()]
    return () => ends.forEach((end) => end())
  }, [])
  const all = useCell(sources.cell)
  const chosen = useCell(gauges.cell)
  const held = useCell(files.cell)
  const at = useCell(now)
  const [turning, setTurning] = useState<'cot' | 'treasury' | null>(null)
  const [open, setOpen] = useState<'gauges' | 'import' | null>(null)
  const [unsaved, setUnsaved] = useState(false)

  const source = (id: 'cot' | 'treasury') => {
    const s = all && (all.find((x) => x.id === id) ?? null)
    const text = w.publics.names[id]
    const change = async (on: boolean) => {
      setTurning(id)
      setUnsaved(false)
      try {
        await turn(id, on)
      } catch {
        setUnsaved(true)
      }
      setTurning(null)
    }
    return (
      <Row name={text.name} about={text.about} is={ofSource(s, text.every, at)}>
        <input type="checkbox" role="switch" aria-label={text.name} checked={s?.on ?? false} disabled={!s || turning !== null} onChange={(e) => void change(e.target.checked)} />
      </Row>
    )
  }
  const { gauges: indexes, files: ticks } = w.publics.names
  return (
    <section className="publics">
      <h3>{w.publics.title}</h3>
      {source('cot')}
      {source('treasury')}
      <Row name={indexes.name} about={indexes.about} is={ofGauges(chosen)}>
        <button type="button" className="second" disabled={!chosen} aria-expanded={open === 'gauges'} onClick={() => setOpen(open === 'gauges' ? null : 'gauges')}>{chosen?.vix || chosen?.dxy ? w.publics.change : w.publics.choose}</button>
      </Row>
      {open === 'gauges' && chosen && <ChooseBoth chosen={chosen} symbols={symbols} onDone={() => setOpen(null)} />}
      <Row name={ticks.name} about={ticks.about} is={ofFiles(held, at)}>
        <button type="button" className="second" onClick={() => setOpen('import')}>{w.publics.import}</button>
      </Row>
      {unsaved && <p className="error" role="alert">{markets.rates.unsaved}</p>}
      {open === 'import' && <Import symbols={symbols} onClose={() => { setOpen(null); files.now() }} />}
    </section>
  )
}

function Row({ name, about, is, children }: { name: string; about: string; is: Standing; children: ReactNode }) {
  return (
    <div className="supply">
      <i className={is.dot} />
      <p><strong>{name}</strong><small>{about}</small></p>
      <span className="now">{is.text}</span>
      <div>{children}</div>
    </div>
  )
}

/** Names differ from broker to broker, so nothing is guessed. */
function ChooseBoth({ chosen, symbols, onDone }: { chosen: Gauges; symbols: Map<string, SymbolInfo>; onDone: () => void }) {
  const list = useId()
  const [text, setText] = useState({ vix: chosen.vix ?? '', dxy: chosen.dxy ?? '' })
  const [problem, setProblem] = useState('')
  const names = [...symbols.keys()]
  /** undefined: there is none of this name. */
  const find = (typed: string) => {
    const wanted = typed.trim()
    return wanted ? (names.find((s) => s === wanted) ?? names.find((s) => s.toLowerCase() === wanted.toLowerCase())) : null
  }
  const save = async (e: FormEvent) => {
    e.preventDefault()
    const [vix, dxy] = [find(text.vix), find(text.dxy)]
    if (vix === undefined || dxy === undefined) return setProblem(markets.rates.unknownSymbol)
    try {
      await choose({ ...chosen, vix, dxy })
      onDone()
    } catch {
      setProblem(markets.rates.unsaved)
    }
  }
  return (
    <form className="choice" onSubmit={(e) => void save(e)}>
      {(['vix', 'dxy'] as const).map((id) => (
        <label key={id}><span>{markets.rates.chooseFor(id.toUpperCase())}</span><input autoFocus={id === 'vix'} list={list} value={text[id]} placeholder={markets.rates.which} autoComplete="off" spellCheck={false} onChange={(e) => { setText({ ...text, [id]: e.target.value }); setProblem('') }} /></label>
      ))}
      <datalist id={list}>{names.map((s) => <option key={s} value={s} />)}</datalist>
      <button type="button" className="second" onClick={onDone}>{markets.rates.cancel}</button>
      <button className="primary">{markets.rates.save}</button>
      <p className={`hint ${problem ? 'warn' : ''}`} role={problem ? 'alert' : undefined}>{problem || markets.rates.without}</p>
    </form>
  )
}
