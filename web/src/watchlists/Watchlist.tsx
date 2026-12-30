import { locale } from '../lang'
import { type CSSProperties, type FormEvent, type ReactNode, useEffect, useMemo, useRef, useState } from 'react'
import type { State, SymbolInfo } from '../api'
import { useAway } from '../away'
import { price, withPercent } from '../format'
import { Icon } from '../icons'
import { now, useCell } from '../live'
import { venue } from '../practice/venue'
import { t } from '../strings'
import { inPips } from '../trading/pips'
import { changeOf, type Day, days } from './days'
import { visible } from '../chart/view'
import { activeOf, change, cleanName, colors, type Entry, type Group, isGroup, type List, mostLists, rowsOf, stepOf, symbolsOf, useWatchlists, type View, views, type WatchlistStore } from './store'
import { w } from './words'

interface Props {
  store: WatchlistStore
  symbols: Map<string, SymbolInfo>
  active: string
  state: State
  /** In the replay. The day is the one of today, so it does not fit the prices. */
  past: boolean
  onSearch: () => void
  onSelect: (symbol: string) => void
}

/** What the menu of a row is about, and where it opened. */
interface Place { at: number; x: number; y: number }

export function Watchlist({ store, symbols, active, state, past, onSearch, onSelect }: Props) {
  const book = useWatchlists(store)
  const list = activeOf(book)
  const view = past ? 'quotes' : book.view
  const [menu, setMenu] = useState<Place | null>(null)
  const [dragged, setDragged] = useState<number | null>(null)
  const [over, setOver] = useState<number | null>(null)
  const rows = useMemo(() => rowsOf(list), [list])

  const wanted = view === 'day' && state.phase === 'online' ? rows.flatMap(({ item }) => (!isGroup(item) && symbols.has(item.symbol) ? [item.symbol] : [])).join('\n') : ''
  useEffect(() => {
    days.want(wanted ? wanted.split('\n') : [])
    return () => days.want([])
  }, [wanted])

  const edit = (what: (l: List) => List) => store.editList(list.id, what)
  const drop = (to: number) => {
    if (dragged !== null) edit((l) => change.move(l, dragged, to))
    setDragged(null)
    setOver(null)
  }
  const drag = (at: number) => ({
    draggable: true,
    onDragStart: (e: React.DragEvent) => { e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', ''); setDragged(at) },
    onDragOver: (e: React.DragEvent) => { if (dragged !== null) { e.preventDefault(); setOver(at) } },
    onDrop: (e: React.DragEvent) => {
      e.preventDefault()
      // A symbol goes into the group it is dropped on.
      drop(isGroup(list.items[at]!) && dragged !== null && !isGroup(list.items[dragged]!) ? at + 1 : at)
    },
    onDragEnd: () => { setDragged(null); setOver(null) },
    onContextMenu: (e: React.MouseEvent) => { e.preventDefault(); setMenu({ at, x: e.clientX, y: e.clientY }) },
  })
  const more = (at: number) => (e: React.MouseEvent) => {
    const box = e.currentTarget.getBoundingClientRect()
    setMenu({ at, x: box.right, y: box.bottom })
  }
  return (
    <section className={`watchlist ${view}`} aria-label={t.watchlist}>
      <header className="side-head">
        <Lists store={store} />
        <button className="icon" aria-label={t.addSymbol} title={t.addSymbol} onClick={onSearch}><Icon name="plus" size={18} /></button>
      </header>
      {list.items.length === 0 ? (
        <div className="none-yet">
          <Icon name="list" size={28} width={1.5} />
          <strong>{t.noSymbols}</strong>
          <p>{t.noSymbolsHint}</p>
        </div>
      ) : (
        <div className="quotes" role="table">
          <Head view={view} />
          {rows.map(({ item, at, count }) => {
            const mark = over === at && dragged !== at ? ' over' : ''
            return isGroup(item) ? (
              <div key={`g ${item.group}`} className={`group${mark}`} role="row" {...drag(at)}>
                <button role="cell" aria-expanded={!item.closed} onClick={() => edit((l) => change.fold(l, at))}>
                  <Icon name={item.closed ? 'chevron-right' : 'chevron-down'} size={14} />{item.group}<span>{count}</span>
                </button>
                <button className="icon more" aria-label={w.more(item.group)} title={w.more(item.group)} onClick={more(at)}><Icon name="ellipsis" size={14} /></button>
              </div>
            ) : (
              <div key={item.symbol} className={`item${mark}`} {...drag(at)}>
                <Row entry={item} info={symbols.get(item.symbol)} view={view} active={item.symbol === active} state={state} onSelect={onSelect} />
                <button className="icon more" aria-label={w.more(item.symbol)} title={w.more(item.symbol)} onClick={more(at)}><Icon name="ellipsis" size={14} /></button>
              </div>
            )
          })}
          <div className="end" onDragOver={(e) => { if (dragged !== null) { e.preventDefault(); setOver(null) } }} onDrop={(e) => { e.preventDefault(); drop(list.items.length) }} />
        </div>
      )}
      {menu && list.items[menu.at] && <ItemMenu key={`${menu.at} ${menu.x} ${menu.y}`} list={list} place={menu} onEdit={edit} onClose={() => setMenu(null)} />}
    </section>
  )
}

function Head({ view }: { view: View }) {
  const cell = (text: string, hint?: string) => <span role="columnheader" title={hint}>{text}</span>
  return (
    <div className="head" role="row">
      {cell(t.symbol)}
      {view === 'day' ? <>{cell(w.chart)}{cell(w.price)}{cell(w.change, w.changeHint)}</> : <>{cell(t.bid)}{cell(t.ask)}{cell(t.spread, t.spreadHint)}</>}
    </div>
  )
}

interface RowProps { entry: Entry; info: SymbolInfo | undefined; view: View; active: boolean; state: State; onSelect: (symbol: string) => void }

function Row({ entry: { symbol: name, color }, info, view, active, state, onSelect }: RowProps) {
  const quote = useCell(venue.quote(name))
  const at = useCell(now)
  const digits = info?.digits ?? quote?.digits ?? 0
  const stale = quote !== null && !venue.isFresh(quote, at)
  const hint = !info ? w.unknown : !stale ? info.description : state.phase === 'online' ? t.staleHint : t.staleOffline
  return (
    <div className={`row${active ? ' active' : ''}${stale || !info ? ' stale' : ''}`} role="row" title={hint}>
      <button role="cell" className="name" disabled={!info} style={{ '--flag': color ? visible(color) : 'transparent' } as CSSProperties} onClick={() => onSelect(name)}>{name}{stale && state.phase === 'online' && <em>{t.stale}</em>}</button>
      {view === 'day' ? <DayCells symbol={name} bid={quote?.bid} digits={digits} /> : (
        <>
          <Price value={quote?.bid} digits={digits} />
          <Price value={quote?.ask} digits={digits} />
          <span role="cell" className="spread">{quote?.bid && quote.ask ? inPips(quote.ask - quote.bid, name, digits) : ''}</span>
        </>
      )}
    </div>
  )
}

const percent = new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2, signDisplay: 'exceptZero' })

function DayCells({ symbol, bid, digits }: { symbol: string; bid: number | undefined; digits: number }) {
  const day = useCell(days.of(symbol))
  const price = bid || day?.closes.at(-1)
  const moved = day && price ? changeOf(price, day) : null
  const way = moved === null ? '' : moved > 0 ? 'up' : moved < 0 ? 'down' : ''
  return (
    <>
      <span role="cell" className={`spark ${way}`}>{day && <Spark day={day} now={price} />}</span>
      <Price value={price} digits={digits} />
      <span role="cell" className={way}>{moved === null ? '' : withPercent(percent.format(moved))}</span>
    </>
  )
}

const [width, height] = [56, 20]

/** The last 24 hours as a line. The dashed one is where the day before ended. */
function Spark({ day, now: last }: { day: Day; now: number | undefined }) {
  const all = last ? [...day.closes.slice(0, -1), last] : day.closes
  if (all.length < 2) return null
  const [low, high] = [Math.min(...all), Math.max(...all)]
  const y = (v: number) => 1 + (height - 2) * (high === low ? 0.5 : (high - v) / (high - low))
  const points = all.map((v, i) => `${((i * width) / (all.length - 1)).toFixed(1)},${y(v).toFixed(1)}`).join(' ')
  const base = day.before !== null && day.before >= low && day.before <= high ? y(day.before) : null
  return (
    <svg width={width} height={height} aria-hidden="true">
      {base !== null && <line x1="0" x2={width} y1={base} y2={base} stroke="var(--faint)" strokeDasharray="2 2" opacity="0.6" />}
      <polyline points={points} fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinejoin="round" />
    </svg>
  )
}

/** A price that briefly lights up in the direction it moved. */
function Price({ value, digits }: { value: number | undefined; digits: number }) {
  const cell = useRef<HTMLSpanElement>(null)
  const last = useRef(value)
  useEffect(() => {
    const before = last.current
    last.current = value
    if (!before || !value || before === value) return
    const color = value > before ? 'var(--up)' : 'var(--down)'
    // In steps, as WebKit otherwise redraws the window 60 times a second.
    cell.current?.animate([{ color }, {}], { duration: 900, easing: 'steps(3)' })
  }, [value])
  return <span role="cell" ref={cell}>{value ? price(value, digits) : '–'}</span>
}

function Swatches({ value, onChange }: { value: string | null; onChange: (color: string | null) => void }) {
  return (
    <span className="swatches" role="group" aria-label={w.color}>
      <button type="button" className="without" aria-label={w.noColor} title={w.noColor} aria-pressed={value === null} onClick={() => onChange(null)}><Icon name="x" size={12} /></button>
      {colors.map((c, i) => <button type="button" key={c} style={{ background: visible(c) }} aria-label={w.colorOf(i + 1)} aria-pressed={value === c} onClick={() => onChange(c)} />)}
    </span>
  )
}

function NameForm({ label, button, first = '', onDone }: { label: string; button: string; first?: string; onDone: (name: string) => void }) {
  const [name, setName] = useState(first)
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (cleanName(name)) onDone(cleanName(name))
  }
  return (
    <form onSubmit={submit}>
      <input autoFocus maxLength={40} aria-label={label} placeholder={label} value={name} onChange={(e) => setName(e.target.value)} />
      <button className="primary" disabled={!cleanName(name)}>{button}</button>
    </form>
  )
}

/** The name of the list, with the others behind it. */
function Lists({ store }: { store: WatchlistStore }) {
  const book = useWatchlists(store)
  const list = activeOf(book)
  const [open, setOpen] = useState(false)
  const [form, setForm] = useState<'list' | 'rename' | 'group' | 'drop' | null>(null)
  const close = () => {
    setOpen(false)
    setForm(null)
  }
  const box = useAway(open, close)
  const flag = (color: string | null) => <i className="flag" style={{ background: color ? visible(color) : 'transparent' }} />
  const edit = (what: (l: List) => List) => store.editList(list.id, what)
  const entry = (text: string, what: typeof form, off = false) => <button disabled={off} aria-expanded={form === what} onClick={() => setForm(form === what ? null : what)}>{text}</button>
  return (
    <div className="drop lists" ref={box}>
      <button aria-expanded={open} title={w.lists} onClick={() => (open ? close() : setOpen(true))}>
        {list.color && flag(list.color)}<h1>{list.name}</h1><Icon name="chevron-down" size={14} />
      </button>
      {open && (
        <div className="menu">
          <div className="all">
            {book.lists.map((l) => (
              <button key={l.id} aria-pressed={l.id === list.id} onClick={() => { store.edit((b) => ({ ...b, active: l.id })); close() }}>{flag(l.color)}{l.name}<span>{symbolsOf(l).length}</span></button>
            ))}
          </div>
          {entry(w.newList, 'list', book.lists.length >= mostLists)}
          {form === 'list' && <NameForm label={w.listName} button={w.create} onDone={(name) => { store.edit((b) => change.add(b, name)); close() }} />}
          <hr />
          {entry(w.newGroup, 'group')}
          {form === 'group' && <NameForm label={w.groupName} button={w.create} onDone={(name) => { edit((l) => change.group(l, name) ?? l); close() }} />}
          {entry(w.rename, 'rename')}
          {form === 'rename' && <NameForm label={w.listName} button={w.save} first={list.name} onDone={(name) => { edit((l) => ({ ...l, name })); close() }} />}
          <p><span>{w.color}</span><Swatches value={list.color} onChange={(color) => edit((l) => ({ ...l, color }))} /></p>
          <p><span>{w.view}</span>
            <span className="segments">{views.map((v) => <button key={v} aria-pressed={book.view === v} onClick={() => store.edit((b) => ({ ...b, view: v }))}>{w.views[v]}</button>)}</span>
          </p>
          {book.lists.length > 1 && (
            <>
              <hr />
              <button className="down" onClick={() => { if (form !== 'drop') return setForm('drop'); store.edit((b) => change.drop(b, list.id)); close() }}>{form === 'drop' ? w.dropSure : w.drop(list.name)}</button>
            </>
          )}
        </div>
      )}
    </div>
  )
}

function ItemMenu({ list, place: { at, x, y }, onEdit, onClose }: { list: List; place: Place; onEdit: (what: (l: List) => List) => void; onClose: () => void }) {
  const box = useAway(true, onClose)
  const item = list.items[at]!
  const run = (what: (l: List) => List) => () => {
    onEdit(what)
    onClose()
  }
  const button = (text: string, what: (l: List) => List, off = false) => <button role="menuitem" disabled={off} onClick={run(what)}>{text}</button>
  const [up, down] = [stepOf(list, at, -1), stepOf(list, at, 1)]
  const groups = list.items.filter(isGroup).map((g) => g.group)
  return (
    <div className="chart-menu item-menu" role="menu" ref={box} style={{ left: Math.max(8, Math.min(x, innerWidth - 278)), top: Math.max(8, Math.min(y, innerHeight - 250)) }}>
      {isGroup(item) ? <GroupPart item={item} at={at} run={run} /> : (
        <>
          <p>{item.symbol}</p>
          <Swatches value={item.color} onChange={(color) => run((l) => change.color(l, at, color))()} />
          {groups.length > 0 && (
            <label><span>{w.group}</span>
              <select value={list.items.slice(0, at).findLast(isGroup)?.group ?? ''} onChange={(e) => run((l) => change.into(l, item.symbol, e.target.value || null))()}>
                <option value="">{w.noGroup}</option>
                {groups.map((g) => <option key={g} value={g}>{g}</option>)}
              </select>
            </label>
          )}
          <hr />
        </>
      )}
      {button(w.up, (l) => change.move(l, at, up!), up === null)}
      {button(w.down, (l) => change.move(l, at, down!), down === null)}
      {button(isGroup(item) ? w.dropGroup : w.remove, (l) => change.remove(l, at))}
    </div>
  )
}

function GroupPart({ item, at, run }: { item: Group; at: number; run: (what: (l: List) => List) => () => void }): ReactNode {
  return (
    <>
      <NameForm label={w.groupName} button={w.save} first={item.group} onDone={(name) => run((l) => change.rename(l, at, name))()} />
      <hr />
    </>
  )
}
