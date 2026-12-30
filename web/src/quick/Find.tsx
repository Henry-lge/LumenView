import { useEffect, useMemo, useRef, useState } from 'react'
import { useModal } from '../away'
import { Icon } from '../icons'
import { t } from '../strings'
import { type Entry, matching } from './find'
import { type CommandId, keysOf, loses, type Shortcuts as Own } from './keys'
import { keysText, w } from './words'

const mostResults = 40

interface Props {
  /** What was typed before it opened. */
  first: string
  /** The key that shows all others. */
  help: string | null
  only?: 'indicator'
  /** All that is always there. */
  entries: Entry[]
  /** What depends on the text, like symbols and timeframes. In order. */
  more: (query: string) => Entry[]
  onClose: () => void
}

/** Finds everything the window can show or do. */
export function Find({ first, help, only, entries, more, onClose }: Props) {
  const dialog = useModal('input')
  const rows = useRef<HTMLUListElement>(null)
  const [query, setQuery] = useState(first)
  const [at, setAt] = useState(0)
  useEffect(() => void rows.current?.children[at]?.scrollIntoView({ block: 'nearest' }), [at])
  const results = useMemo(() => {
    const own = only ? entries.filter((e) => e.group === only || e.group === 'template') : entries
    const [exact, others] = only || !query.trim() ? [[], []] : split(more(query.trim()))
    const twice = new Set(exact.map((e) => e.id))
    return [...exact, ...matching([...own.filter((e) => !twice.has(e.id)), ...others], query)].slice(0, mostResults)
  }, [entries, more, only, query])
  const chosen = Math.min(at, results.length - 1)
  const open = (e: Entry) => {
    // First, so that the focus goes back and what opens can take it.
    onClose()
    e.run()
  }
  return (
    <dialog ref={dialog} className="symbol-search quick-find" aria-label={w.title} onCancel={onClose} onClick={(e) => e.target === dialog.current && onClose()}>
      <label>
        <Icon name="search" size={18} />
        <input
          value={query} placeholder={only ? w.exampleIndicator : w.example} aria-label={w.title} spellCheck={false} autoComplete="off"
          role="combobox" aria-expanded aria-controls="quick-found" aria-activedescendant={results[chosen] && `quick-${chosen}`}
          onChange={(e) => { setQuery(e.target.value); setAt(0) }}
          onKeyDown={(e) => {
            const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0
            if (step && results.length) setAt((chosen + step + results.length) % results.length)
            else if (e.key === 'Enter' && results[chosen]) open(results[chosen])
            else return
            e.preventDefault()
          }}
        />
        <span>Esc</span>
      </label>
      {results.length === 0 && <p className="hint">{w.nothing}</p>}
      <ul ref={rows} id="quick-found" role="listbox" aria-label={w.title}>
        {results.map((e, i) => (
          <li key={e.id} id={`quick-${i}`} role="option" aria-selected={i === chosen} onPointerMove={() => i !== at && setAt(i)}>
            <button tabIndex={-1} onClick={() => open(e)}><strong>{e.text}</strong><span>{e.hint}</span>{e.keys && <kbd>{e.keys}</kbd>}<em>{w.groups[e.group]}</em></button>
          </li>
        ))}
      </ul>
      <footer><span>{w.open}</span>{help && <span>{w.help(help)}</span>}</footer>
    </dialog>
  )
}

/** A timeframe is meant as soon as it is complete. The rest competes by name. */
const split = (all: Entry[]): [Entry[], Entry[]] => [all.filter((e) => e.group === 'timeframe'), all.filter((e) => e.group !== 'timeframe')]

/** With the user's own keys for what they can change. */
const written = (key: string, own: Own) => (key.startsWith('@') ? key.split(' ').map((k) => {
  const id = k.slice(1) as CommandId
  const keys = keysOf(own, id)
  return keys === null || loses(own, id) ? '–' : keysText(keys, id)
}).join(', ') : key)

export function Shortcuts({ own, onClose }: { own: Own; onClose: () => void }) {
  const dialog = useModal()
  return (
    <dialog ref={dialog} className="shortcuts" aria-label={w.shortcuts} onCancel={onClose} onClick={(e) => e.target === dialog.current && onClose()}>
      <header><h1>{w.shortcuts}</h1><button className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={18} /></button></header>
      <div>
        {w.list.map(([name, keys]) => (
          <section key={name}>
            <h2>{name}</h2>
            <dl>{keys.map(([key, what]) => <div key={key}><dt><kbd>{written(key, own)}</kbd></dt><dd>{what}</dd></div>)}</dl>
          </section>
        ))}
      </div>
    </dialog>
  )
}
