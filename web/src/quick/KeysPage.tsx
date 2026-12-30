import { type ReactNode, useEffect, useState } from 'react'
import type { DeskStore } from '../desk'
import { Icon } from '../icons'
import { OptionHead } from '../OptionHead'
import { asRange, type CommandId, commandIds, commands, defaultOf, type Group, groupOf, isFree, keysOf, loses, nameOf, rivals, type Shortcuts } from './keys'
import { keysText, keyText, w } from './words'

const p = w.page
const fixed: [string, string][] = [[p.send, 'Enter'], [p.discard, 'Esc']]

/** All shortcuts, to change. Only the user can. */
export function KeysPage({ desk, onClose }: { desk: DeskStore; onClose: () => void }) {
  const [own, setOwn] = useState<Shortcuts>(() => desk.snapshot().shortcuts)
  const [query, setQuery] = useState('')
  const [waiting, setWaiting] = useState<CommandId | null>(null)
  const [refused, setRefused] = useState<string | null>(null)

  const give = (id: CommandId, keys: string | null) => {
    const { [id]: _, ...others } = own
    setOwn(keys === defaultOf(id) ? others : { ...own, [id]: keys })
    setWaiting(null)
    setRefused(null)
  }
  useEffect(() => {
    if (!waiting) return
    const press = (e: KeyboardEvent) => {
      // Nothing else may react to it, not even Escape of the window.
      e.preventDefault()
      e.stopImmediatePropagation()
      if (e.repeat) return
      const keys = nameOf(e)
      if (keys === 'Escape') {
        setWaiting(null)
        return setRefused(null)
      }
      if (keys === null) return
      if (isFree(keys, waiting)) give(waiting, asRange(keys, waiting))
      else setRefused('range' in commands[waiting] ? p.range : p.taken(keyText(keys)))
    }
    addEventListener('keydown', press, true)
    return () => removeEventListener('keydown', press, true)
  })

  const wanted = query.trim().toLowerCase()
  const matches = (...texts: (string | null)[]) => texts.some((x) => x?.toLowerCase().includes(wanted))
  const text = (id: CommandId) => {
    const keys = keysOf(own, id)
    return keys === null ? null : keysText(keys, id)
  }
  const row = (id: CommandId) => {
    const [name, keys] = [w.commands[id], text(id)]
    if (waiting === id) {
      return (
        <li key={id} className="waiting">
          <span>{name}</span><small>{p.escape}</small><kbd>{p.press}</kbd>
          <button className="icon" aria-label={p.clear} title={p.clear} onClick={() => give(id, null)}><Icon name="ban" size={14} /></button>
        </li>
      )
    }
    const changed = Object.hasOwn(own, id)
    const lost = loses(own, id)
    const begin = () => { setWaiting(id); setRefused(null) }
    return (
      <li key={id} className={lost ? 'lost' : ''}>
        <span>{name}</span>
        {lost ? <small>{p.also(w.commands[rivals(own, id)[0]!])}</small> : changed && <small>{p.changed}</small>}
        <button className="keys" aria-label={`${p.change(name)}: ${keys ?? p.none}`} onClick={begin}>{keys ? <kbd>{keys}</kbd> : <em>{p.none}</em>}</button>
        {changed
          ? <button className="icon" aria-label={p.reset(name)} title={p.reset(name)} onClick={() => give(id, defaultOf(id))}><Icon name="rotate-ccw" size={14} /></button>
          : <button className="icon" aria-label={p.change(name)} title={p.change(name)} onClick={begin}><Icon name="pencil" size={14} /></button>}
      </li>
    )
  }
  const section = (group: Group, between: ReactNode = null) => {
    const found = commandIds.filter((id) => groupOf(id) === group && matches(w.commands[id], text(id)))
    // Those for sending belong after those for preparing.
    const at = group === 'trade' ? found.filter((id) => id === 'buy' || id === 'sell').length : found.length
    if (!found.length && !between) return null
    return <section><h3>{p.groups[group]}</h3><ul>{found.slice(0, at).map(row)}{between}{found.slice(at).map(row)}</ul></section>
  }
  const always = fixed.filter(([name, keys]) => matches(name, keys))
  const lost = commandIds.find((id) => loses(own, id))
  const back = lost && Object.hasOwn(own, lost) && defaultOf(lost) !== null && rivals({ ...own, [lost]: defaultOf(lost) }, lost).length === 0 ? defaultOf(lost) : null
  const letter = commandIds.map((id) => own[id]).find((k) => k && /^\p{L}$/u.test(k))
  const right = section('trade', always.length > 0 ? always.map(([name, keys]) => <li key={name}><span>{name}</span><small>{p.fixed}</small><kbd>{keys}</kbd><i className="icon" aria-hidden><Icon name="lock" size={14} /></i></li>) : null)
  const left = [section('chart'), section('draw')]
  return (
    <>
      <OptionHead>
        <label className="find"><Icon name="search" size={14} /><input type="search" aria-label={p.search} placeholder={p.search} value={query} onChange={(e) => setQuery(e.target.value)} /></label>
      </OptionHead>
      <div className="shortcut-page">
        <div>{left[0]}{left[1]}{left.every((x) => x === null) && !right && <p className="hint">{p.nothing}</p>}</div>
        <div>
          {right}
          {refused && <p className="note error" role="alert"><Icon name="triangle-alert" size={15} />{refused}</p>}
          <p className="note"><Icon name="info" size={15} />{p.drafts}</p>
          {letter && <p className="note"><Icon name="info" size={15} />{p.letter(letter)}</p>}
          {lost && (
            <div className="note twice" role="status">
              <Icon name="triangle-alert" size={15} />
              <div>
                <p>{p.twice(text(lost)!, w.commands[rivals(own, lost).find((id) => !loses(own, id)) ?? rivals(own, lost)[0]!])}</p>
                {back && <button className="link" onClick={() => give(lost, back)}>{p.proposal(keysText(back, lost), w.commands[lost])}</button>}
              </div>
            </div>
          )}
        </div>
      </div>
      <footer>
        <button className="link reset" onClick={() => { setOwn({}); setWaiting(null); setRefused(null) }}>{p.resetAll}</button>
        <button onClick={onClose}>{p.cancel}</button>
        <button className="primary" onClick={() => { desk.setShortcuts(own); onClose() }}>{p.apply}</button>
      </footer>
    </>
  )
}
