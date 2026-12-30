import { useState } from 'react'
import type { SymbolInfo } from './api'
import { useAway } from './away'
import { mostCompared } from './chart/compare'
import { comparedOf, type DeskStore, useDesk } from './desk'
import { Icon } from './icons'
import { t } from './strings'
import { find } from './SymbolSearch'

/** Other symbols as lines in the active chart. */
export function CompareMenu({ desk, symbols }: { desk: DeskStore; symbols: Map<string, SymbolInfo> }) {
  const { scene, active } = useDesk(desk)
  const spec = scene.charts.find((c) => c.id === active)!
  const compared = comparedOf(spec)
  const [open, setOpen] = useState(false)
  const [query, setQuery] = useState('')
  const box = useAway(open, () => setOpen(false))
  const full = compared.length >= mostCompared
  const found = query.trim() ? find(symbols, query.trim()).filter((s) => s.name !== spec.symbol && !compared.includes(s.name)).slice(0, 8) : []
  const add = (name: string) => {
    desk.compare([...compared, name])
    setQuery('')
  }
  return (
    <div className="drop compare-menu" ref={box}>
      <button type="button" className="square" aria-expanded={open} title={t.compare.title} aria-label={t.compare.title} onClick={() => setOpen(!open)}><Icon name="plus" size={18} /></button>
      {open && (
        <div className="menu">
          <h2>{t.compare.title}</h2>
          {compared.map((name) => (
            <div key={name}>
              <span>{name}</span>
              <button type="button" className="square" title={t.remove(name)} aria-label={t.remove(name)} onClick={() => desk.compare(compared.filter((s) => s !== name))}><Icon name="x" size={14} /></button>
            </div>
          ))}
          {full ? <p>{t.compare.full(mostCompared)}</p> : (
            <input
              autoFocus value={query} placeholder={t.searchExample} aria-label={t.searchSymbols} spellCheck={false} autoComplete="off"
              onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && found[0] && add(found[0].name)}
            />
          )}
          {!full && found.map((s) => <button type="button" key={s.name} onClick={() => add(s.name)}><strong>{s.name}</strong><span>{s.description}</span></button>)}
          {!full && query.trim() && found.length === 0 && <p>{t.noSymbol}</p>}
          <p>{t.compare.hint}</p>
        </div>
      )}
    </div>
  )
}
