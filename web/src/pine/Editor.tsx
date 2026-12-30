import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { Icon } from '../icons'
import { t } from '../strings'
import type { Script } from './library'
import { callAt, indentAfter, offersAt, type Offer, type Offers, ownNames, written } from './complete'
import { Debugger } from './Debugger'
import { highlight } from './highlight'
import type { Name } from './protocol'
import { usePine, type PineStore } from './store'

/** The page with the code. Without an open script it offers the user's own. */
export function Editor({ store, chart, hidden, onTester }: { store: PineStore; chart: string; hidden: boolean; onTester: () => void }) {
  const { scripts, open } = usePine(store)
  const script = scripts.find((s) => s.id === open)
  if (script) return <ScriptEditor key={script.id} store={store} script={script} chart={chart} hidden={hidden} onTester={onTester} />
  return (
    <div className="scripts" hidden={hidden}>
      <p className="hint">{t.pine.noScript}</p>
      {scripts.map((s) => <button key={s.id} className="second" onClick={() => store.edit(s.id)}>{s.name}</button>)}
      <button className="primary" onClick={() => store.create(t.pine.newName)}>{t.pine.create}</button>
    </div>
  )
}

const lineHeight = 20
const top = 10

/** Types into the field, so that Ctrl+Z takes it back. */
function type(field: HTMLTextAreaElement, from: number, to: number, text: string) {
  field.setSelectionRange(from, to)
  if (!document.execCommand('insertText', false, text)) field.setRangeText(text, from, to, 'end')
}

/** Where a letter of the field is on the screen. */
function placeOf(field: HTMLTextAreaElement, at: number) {
  const before = field.value.slice(0, at)
  const line = before.slice(before.lastIndexOf('\n') + 1)
  let columns = 0
  for (const c of line) columns += c === '\t' ? 4 - (columns % 4) : 1
  const pen = document.createElement('canvas').getContext('2d')!
  pen.font = getComputedStyle(field).font
  const box = field.getBoundingClientRect()
  return {
    x: box.left + parseFloat(getComputedStyle(field).paddingLeft) + columns * pen.measureText('0').width - field.scrollLeft,
    y: box.top + top + (before.split('\n').length - 1) * lineHeight - field.scrollTop,
  }
}

function ScriptEditor({ store, script, chart, hidden, onTester }: { store: PineStore; script: Script; chart: string; hidden: boolean; onTester: () => void }) {
  const { active, status, tests } = usePine(store)
  const [name, setName] = useState(script.name)
  const [source, setSource] = useState(script.source)
  const [asking, setAsking] = useState(false)
  const gutter = useRef<HTMLPreElement>(null)
  const colors = useRef<HTMLPreElement>(null)
  const colored = useMemo(() => highlight(source), [source])
  const lines = useMemo(() => source.split('\n').map((_, i) => i + 1).join('\n'), [source])
  const uses = active.filter((a) => a.script === script.id && a.chart === chart)
  const tested = uses.find((a) => tests[a.id])
  const changed = name !== script.name || source !== script.source
  const state = uses.map((a) => status[a.id])
  const error = state.find((s) => s?.kind === 'error')
  const wrong = error?.kind === 'error' && !changed ? error.line : 0
  const field = useRef<HTMLTextAreaElement>(null)
  const [names, setNames] = useState<Name[]>([])
  const [offers, setOffers] = useState<(Offers & { x: number; y: number; at: number }) | null>(null)
  const [caret, setCaret] = useState(0)
  const [debugging, setDebugging] = useState(false)
  useEffect(() => void store.names().then(setNames), [store])
  const call = useMemo(() => {
    const found = callAt(source, caret)
    const params = found && [...ownNames(source), ...names].find((n) => n.name === found.name)?.params
    return found && params?.length ? { ...found, params } : null
  }, [source, caret, names])

  const look = (el: HTMLTextAreaElement, asked = false) => {
    const found = el.selectionStart === el.selectionEnd ? offersAt(el.value, el.selectionStart, names, asked) : null
    setOffers(found && { ...found, ...placeOf(el, found.from), at: 0 })
  }
  const take = (offer: Offer) => {
    const el = field.current!
    const end = el.selectionStart
    const { text, back } = written(offer, el.value.slice(end))
    type(el, offers!.from, end, text)
    el.setSelectionRange(el.selectionStart - back, el.selectionStart - back)
    setSource(el.value)
    setCaret(el.selectionStart)
    setOffers(null)
    el.focus()
  }
  const toLine = (line: number) => {
    const el = field.current!
    const from = el.value.split('\n').slice(0, line - 1).join('\n').length + (line > 1 ? 1 : 0)
    const end = el.value.indexOf('\n', from)
    el.focus()
    el.setSelectionRange(from, end < 0 ? el.value.length : end)
    el.scrollTop = Math.max(0, (line - 1) * lineHeight + top - el.clientHeight / 2)
  }

  const run = () => {
    store.write(script.id, name.trim() || script.name, source)
    if (uses.length === 0) store.add(script.id, chart)
  }
  const keys = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    const field = e.currentTarget
    if (offers && !e.ctrlKey && !e.metaKey && !e.altKey) {
      const move = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[e.key]
      if (move) {
        e.preventDefault()
        const count = offers.list.length
        // One step goes around, a page stops at the end.
        const at = Math.abs(move) === 1 ? (offers.at + move + count) % count : Math.min(count - 1, Math.max(0, offers.at + move))
        return setOffers({ ...offers, at })
      }
      if ((e.key === 'Enter' || e.key === 'Tab') && !e.shiftKey) {
        e.preventDefault()
        return take(offers.list[offers.at]!)
      }
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        return setOffers(null)
      }
    }
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault()
      setOffers(null)
      run()
    } else if (e.key === ' ' && e.ctrlKey) {
      e.preventDefault()
      look(field, true)
    } else if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
      const from = field.selectionStart
      const indent = indentAfter(field.value.slice(field.value.lastIndexOf('\n', from - 1) + 1, from))
      if (!indent) return
      e.preventDefault()
      type(field, from, field.selectionEnd, `\n${indent}`)
      setSource(field.value)
    } else if (e.key === 'Tab' && !e.shiftKey) {
      // Pine needs indentation. Shift+Tab still leaves the field.
      e.preventDefault()
      type(field, field.selectionStart, field.selectionEnd, '    ')
      setSource(field.value)
    }
  }
  return (
    <section className="pine" aria-label={t.pine.editor} hidden={hidden}>
      <header>
        <label className="name"><input value={name} size={Math.max(8, name.length)} onChange={(e) => setName(e.target.value)} aria-label={t.pine.name} maxLength={80} /><Icon name="pencil" size={14} /></label>
        <span className="state" role="status">
          {error?.kind === 'error' ? (error.line ? <button className="error" title={error.message} onClick={() => toLine(error.line)}>{error.message}</button> : <span className="error" title={error.message}>{error.message}</span>)
            : state.some((s) => s?.kind === 'computing') ? t.pine.computing
              : changed ? t.pine.changed : uses.length ? <><Icon name="check" size={14} />{t.pine.running}</> : ''}
        </span>
        {asking ? (
          <button className="error" onBlur={() => setAsking(false)} onClick={() => store.delete(script.id)}>{t.pine.reallyDelete}</button>
        ) : (
          <button className="quiet" onClick={() => setAsking(true)}>{t.pine.delete}</button>
        )}
        <button className="second" aria-pressed={debugging} onClick={() => setDebugging(!debugging)}>{t.pine.debug.title}</button>
        {tested && <button className="second" onClick={() => { store.openTester(tested.id); onTester() }}>{t.pine.tester}</button>}
        <button className="primary" onClick={run} title={t.pine.runKeys}><Icon name="play" size={13} />{uses.length ? t.pine.apply : t.pine.run}</button>
        <button className="icon" aria-label={t.pine.close} title={t.pine.close} onClick={() => (!changed || confirm(t.pine.discard)) && store.closeEditor()}><Icon name="x" /></button>
      </header>
      <div className="code">
        <pre ref={gutter} aria-hidden>{lines}{wrong > 0 && <i style={{ top: top + (wrong - 1) * lineHeight }}>{wrong}</i>}</pre>
        <div className="text">
          <pre ref={colors} aria-hidden>{colored.map(([kind, text], i) => (kind ? <span key={i} className={`code-${kind}`}>{text}</span> : text))}{'\n'}</pre>
          <textarea
            ref={field} value={source} onKeyDown={keys} onBlur={() => setOffers(null)}
            onChange={(e) => {
              setSource(e.target.value)
              // Only while typing: taking something away should not open a list.
              if ((e.nativeEvent as InputEvent).inputType?.startsWith('insertText') || offers) look(e.target)
            }}
            onSelect={({ currentTarget: el }) => {
              setCaret(el.selectionStart)
              if (offers && (el.selectionStart < offers.from || el.selectionStart !== el.selectionEnd)) setOffers(null)
            }}
            role="combobox" aria-autocomplete="list" aria-expanded={offers !== null} aria-controls="pine-offers" aria-activedescendant={offers ? `pine-offer-${offers.at}` : undefined}
            onScroll={({ currentTarget: field }) => {
              setOffers(null)
              gutter.current!.scrollTop = colors.current!.scrollTop = field.scrollTop
              colors.current!.scrollLeft = field.scrollLeft
            }}
            aria-label={t.pine.code} spellCheck={false} autoCapitalize="off" autoCorrect="off" wrap="off"
          />
        </div>
        {debugging && !hidden && <Debugger store={store} chart={chart} id={uses[0]?.id ?? null} onLine={toLine} />}
      </div>
      {offers && <OfferList offers={offers} onTake={take} />}
      {call && <p className="hint call"><b>{call.name}</b>({call.params.map((p, i) => <span key={p}>{i > 0 && ', '}{(call.named ? p === call.named : i === call.index) ? <mark>{p}</mark> : p}</span>)})</p>}
      {/request\.\w+/.test(source) && <p className="hint">{t.pine.notLive}</p>}
    </section>
  )
}

/** Below the word, or above it if there is more room. */
function OfferList({ offers, onTake }: { offers: Offers & { x: number; y: number; at: number }; onTake: (offer: Offer) => void }) {
  const box = useRef<HTMLUListElement>(null)
  useLayoutEffect(() => {
    const el = box.current!
    const { width } = el.getBoundingClientRect()
    const below = innerHeight - offers.y - lineHeight - 8
    const above = offers.y - 8
    const down = below >= Math.min(220, el.scrollHeight) || below >= above
    el.style.maxHeight = `${Math.min(220, down ? below : above)}px`
    el.style.left = `${Math.max(8, Math.min(offers.x - 8, innerWidth - width - 8))}px`
    el.style.top = down ? `${offers.y + lineHeight}px` : `${offers.y - el.getBoundingClientRect().height}px`
    el.children[offers.at]?.scrollIntoView({ block: 'nearest' })
  }, [offers])
  return (
    <ul ref={box} className="offers" id="pine-offers" role="listbox" aria-label={t.pine.offers}>
      {offers.list.map((o, i) => (
        // The field keeps the focus.
        <li key={`${o.kind} ${o.name}`} id={`pine-offer-${i}`} role="option" aria-selected={i === offers.at} onMouseDown={(e) => { e.preventDefault(); onTake(o) }}>
          <b className={`offer-${o.kind}`}>{o.name}</b>{o.params && <span>({o.params.join(', ')})</span>}
        </li>
      ))}
    </ul>
  )
}
