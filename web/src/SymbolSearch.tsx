import { useEffect, useRef, useState } from 'react'
import type { SymbolInfo } from './api'
import { useModal } from './away'
import { Icon } from './icons'
import { t } from './strings'

const mostResults = 100

export function find(symbols: Map<string, SymbolInfo>, query: string): SymbolInfo[] {
  const q = query.toLowerCase()
  const rank = (s: SymbolInfo) => {
    const name = s.name.toLowerCase()
    if (name === q) return 0
    if (name.startsWith(q)) return 1
    if (name.includes(q)) return 2
    return s.description.toLowerCase().includes(q) ? 3 : 9
  }
  return [...symbols.values()]
    .map((s) => ({ s, r: rank(s) }))
    .filter((x) => x.r < 9)
    .sort((a, b) => a.r - b.r)
    .map((x) => x.s)
}

interface Props {
  symbols: Map<string, SymbolInfo>
  list: string[]
  /** What was typed before it opened. */
  first?: string
  onSelect: (symbol: string) => void
  onChange: (list: string[]) => void
  onClose: () => void
}

/** Finds a symbol of the broker, for the chart or for the watchlist. */
export function SymbolSearch({ symbols, list, first = '', onSelect, onChange, onClose }: Props) {
  const dialog = useModal('input')
  const rows = useRef<HTMLUListElement>(null)
  const [query, setQuery] = useState(first)
  const [at, setAt] = useState(0)
  useEffect(() => void rows.current?.children[at]?.scrollIntoView({ block: 'nearest' }), [at])

  const text = query.trim()
  const all = text ? find(symbols, text) : list.flatMap((s) => symbols.get(s) ?? [])
  const results = all.slice(0, mostResults)
  const chosen = Math.min(at, results.length - 1)
  const open = (symbol: string) => {
    onSelect(symbol)
    onClose()
  }
  return (
    <dialog
      ref={dialog} className="symbol-search" aria-label={t.searchSymbols} onCancel={onClose}
      onClick={(e) => e.target === dialog.current && onClose()}
    >
      <label>
        <Icon name="search" size={18} />
        <input
          value={query} placeholder={t.searchExample} aria-label={t.searchSymbols} spellCheck={false} autoComplete="off"
          role="combobox" aria-expanded aria-controls="found" aria-activedescendant={results[chosen] && `found-${chosen}`}
          onChange={(e) => {
            setQuery(e.target.value)
            setAt(0)
          }}
          onKeyDown={(e) => {
            const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0
            if (step && results.length) setAt((chosen + step + results.length) % results.length)
            else if (e.key === 'Enter' && results[chosen]) open(results[chosen].name)
            else return
            e.preventDefault()
          }}
        />
        <span>Esc</span>
      </label>
      <h2>{text ? t.matches(symbols.size) : t.watchlist}</h2>
      {results.length === 0 && <p className="hint">{text ? t.noSymbol : t.emptyWatchlist}</p>}
      <ul ref={rows} id="found" role="listbox" aria-label={t.searchSymbols}>
        {results.map((s, i) => {
          const has = list.includes(s.name)
          return (
            <li key={s.name} id={`found-${i}`} role="option" aria-selected={i === chosen} onPointerMove={() => i !== at && setAt(i)}>
              <button tabIndex={-1} onClick={() => open(s.name)}><strong>{s.name}</strong><span>{s.description}</span></button>
              <button
                className="keep" aria-label={has ? t.remove(s.name) : t.add(s.name)} title={has ? t.remove(s.name) : t.add(s.name)}
                onClick={() => onChange(has ? list.filter((n) => n !== s.name) : [...list, s.name])}
              >
                {has ? <><Icon name="check" size={14} />{t.inWatchlist}</> : <Icon name="plus" size={18} />}
              </button>
            </li>
          )
        })}
      </ul>
      {all.length > mostResults && <p className="hint">{t.moreSymbols(mostResults, all.length)}</p>}
      <footer><span>{t.enterOpens}</span><span>{t.plusKeeps}</span></footer>
    </dialog>
  )
}

const popular = ['EURUSD', 'XAUUSD', 'GER40', 'US500', 'BTCUSD']

/** Instead of a chart as long as no symbol was chosen. */
export function FirstSymbol({ symbols, onSelect, onSearch }: { symbols: Map<string, SymbolInfo>; onSelect: (symbol: string) => void; onSearch: () => void }) {
  const known = popular.filter((s) => symbols.has(s))
  return (
    <section className="chart first-symbol">
      <Icon name="chart-candlestick" size={36} width={1.4} />
      <h1>{t.whichMarket}</h1>
      <button className="search-field" onClick={onSearch}><Icon name="search" />{t.searchExample}</button>
      <p>{known.map((s) => <button key={s} className="second" onClick={() => onSelect(s)}>{s}</button>)}</p>
    </section>
  )
}
