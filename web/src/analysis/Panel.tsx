import { type DragEvent, type FormEvent, type KeyboardEvent, useContext, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import type { State } from '../api'
import type { Timeframe } from '../core/feed'
import { Exporting } from '../export'
import { Icon, type IconName } from '../icons'
import './analysis.css'
import { Frame, Loading } from './Card'
import { type CardProps, cards } from './cards'
import { Drop } from './Drop'
import { Log } from './Log'
import type { PluginStore } from '../plugins/store'
import { PluginCard, titleOf } from '../plugins/PluginCard'
import { ReadingDialog } from './ReadingDialog'
import type { AnalysisStore } from './store'
import { Asking, Together } from './study'
import type { Analysis } from './types'
import { addCard, addView, allViews, type CardId, type AnyCard, columnsOf, isPlugin, foldCard, moveCard, mostOwn, openView, pluginOf, removeCard, resetView, suggest, suggested, type ViewInfo, type Views } from './views'
import { cardWords, say, viewNames, w } from './words'

interface Props { store: AnalysisStore; symbol: string; timeframe: Timeframe; state: State }

/** The analysis of a chart, as long as somebody looks at it. */
function useAnalysis(store: AnalysisStore, symbol: string, timeframe: Timeframe, every?: number) {
  const [a, setAnalysis] = useState<Analysis | null>(null)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    return store.watch(symbol, timeframe, (answer, bad) => {
      if (answer) setAnalysis(answer)
      setFailed(bad)
    }, every).end
  }, [store, symbol, timeframe, every])
  return { a, failed }
}

interface PageProps extends Props, Pick<CardProps, 'onPlan' | 'onRules' | 'onShow' | 'symbols' | 'watched' | 'onSources'> {
  plugins: PluginStore
  /** The chart that a card can draw into. */
  chart: string
  /** Too little room for two columns. */
  small: boolean
  onAlarms: () => void
  /** Opens the library at the cards. */
  onTool: () => void
}

/** The page in the column on the right. Closed, nobody asks for anything. */
export function AnalysisPanel(props: PageProps) {
  const { store, plugins, symbol, timeframe, small, onTool } = props
  return (
    <section className="analysis" aria-label={w.title}>
      {symbol ? <Followed key={`${symbol} ${timeframe}`} {...props} /> : <><Head store={store} plugins={plugins} small={small} onTool={onTool} name="" a={null} /><p className="hint">{w.chooseSymbol}</p></>}
    </section>
  )
}

/** Of a plugin only its own title is known. */
function wordsFor(card: AnyCard, plugins: PluginStore): { name: string; short: string } {
  if (!isPlugin(card)) return cardWords[card]
  const name = titleOf(plugins, pluginOf(card))
  return { name, short: name }
}

export const nameOf = (view: ViewInfo) => view.name ?? viewNames[view.builtIn!]

function Head({ store, plugins, small, name, a, onTool }: { store: AnalysisStore; plugins: PluginStore; small: boolean; onTool: () => void; name: string; a: Analysis | null }) {
  const { wide } = useSyncExternalStore(store.subscribe, store.snapshot)
  const label = wide ? w.narrow : w.widen
  return (
    <>
      <header className="side-head">
        <h1>{w.title}</h1>
        <span className="of">{name}</span>
        {a && <span className={`quality ${a.data.quality}`} title={say.data(a)}>{w.quality[a.data.quality]}</span>}
        {!small && <button className="icon" aria-label={label} title={label} onClick={() => void store.change({ wide: !wide })}><Icon name={wide ? 'minimize-2' : 'maximize-2'} size={15} /></button>}
      </header>
      <ViewBar store={store} plugins={plugins} onTool={onTool} />
    </>
  )
}

const Item = ({ icon, name, hint, keys, current, onClick }: { icon: IconName; name: string; hint: string; keys?: string; current?: boolean; onClick: () => void }) => (
  <button type="button" className="big-item" aria-current={current || undefined} onClick={onClick}>
    <Icon name={icon} size={17} /><span><b>{name}</b><small>{hint}</small></span>{current ? <Icon name="check" size={15} /> : keys && <kbd>{keys}</kbd>}
  </button>
)

/** Which view is open, and what else could be in it. */
function ViewBar({ store, plugins, onTool }: { store: AnalysisStore; plugins: PluginStore; onTool: () => void }) {
  const { views, log } = useSyncExternalStore(store.subscribe, store.snapshot)
  const [reading, setReading] = useState(false)
  const all = allViews(views)
  const open = openView(views)
  const item = (v: ViewInfo, close: () => void) => {
    const at = all.indexOf(v)
    return (
      <Item
        key={v.id} icon={v.icon} name={nameOf(v)} hint={v.cards.slice(0, 3).map((c) => wordsFor(c, plugins).short).join(', ') || w.noCards} keys={at < 9 ? w.keyOf(at + 1) : undefined}
        current={v.id === open.id} onClick={() => { store.arrange((x) => ({ ...x, view: v.id })); close() }}
      />
    )
  }
  return (
    <div className="view-bar">
      <Drop className="view" label={`${w.view}: ${nameOf(open)}`} width={316} button={(on) => <><Icon name={open.icon} size={15} /><b>{nameOf(open)}</b><Icon name={on ? 'chevron-up' : 'chevron-down'} size={14} /></>}>
        {(close) => (
          <>
            {all.filter((v) => v.builtIn).map((v) => item(v, close))}
            {views.own.length > 0 && <><hr /><h2>{w.ownViews}</h2>{all.filter((v) => !v.builtIn).map((v) => item(v, close))}</>}
            <hr />
            <button type="button" aria-pressed={log} onClick={() => { void store.change({ log: !log }); close() }}><Icon name={log ? 'check' : 'list'} size={15} />{w.showLog}</button>
            <button type="button" aria-haspopup="dialog" onClick={() => { setReading(true); close() }}><Icon name="settings" size={15} />{w.reading}</button>
            <NewView store={store} full={views.own.length >= mostOwn} onDone={close} />
            {open.builtIn && <button type="button" onClick={() => { store.arrange((x) => suggest(x, open.builtIn!)); close() }}><Icon name="rotate-ccw" size={15} />{w.suggestFor(nameOf(open))}</button>}
            <Reset key={open.id} view={open} onDone={() => { store.arrange((x) => resetView(x, open.id)); close() }} />
          </>
        )}
      </Drop>
      <button type="button" className="tool" aria-haspopup="dialog" title={w.addTool} onClick={onTool}><Icon name="plus" size={15} /><span>{w.tool}</span></button>
      {reading && <ReadingDialog store={store} onClose={() => setReading(false)} />}
    </div>
  )
}

function NewView({ store, full, onDone }: { store: AnalysisStore; full: boolean; onDone: () => void }) {
  const [name, setName] = useState<string | null>(null)
  const save = (e: FormEvent) => {
    e.preventDefault()
    if (!name?.trim()) return
    store.arrange((x) => addView(x, crypto.randomUUID(), name))
    onDone()
  }
  if (name === null) return <button type="button" className="accent" disabled={full} onClick={() => setName('')}><Icon name="plus" size={15} />{w.newView}</button>
  return <form onSubmit={save}><input autoFocus maxLength={40} aria-label={w.viewName} placeholder={w.viewName} value={name} onChange={(e) => setName(e.target.value)} /><button className="primary" disabled={!name.trim()}>{w.create}</button></form>
}

/** An own view is gone for good, so it asks once more. */
function Reset({ view, onDone }: { view: ViewInfo; onDone: () => void }) {
  const [sure, setSure] = useState(false)
  const text = view.builtIn ? w.resetView(nameOf(view)) : sure ? w.reallyDelete : w.deleteView(nameOf(view))
  return (
    <button type="button" className={sure ? 'red' : ''} disabled={view.builtIn !== null && !view.changed} onClick={() => (view.builtIn || sure ? onDone() : setSure(true))} onBlur={() => setSure(false)}>
      <Icon name={view.builtIn ? 'x' : 'trash-2'} size={15} />{text}
    </button>
  )
}

function Empty({ view, onSuggest }: { view: ViewInfo; onSuggest: (id: NonNullable<ViewInfo['builtIn']>) => void }) {
  const id = view.builtIn
  return (
    <>
      <p className={`hint ${id ? '' : 'empty'}`}>{w.emptyView}</p>
      {id && <p className="files"><button type="button" className="second" onClick={() => onSuggest(id)}>{w.suggest}</button></p>}
      {id && <p className="hint empty">{w.suggestion(suggested[id].map((c) => cardWords[c as CardId].short).join(', '))}</p>}
    </>
  )
}

function Followed(props: PageProps) {
  const { store, plugins, symbol, timeframe, state, symbols, small, onPlan, onRules, onShow, onAlarms, onTool, watched, onSources } = props
  const { a, failed } = useAnalysis(store, symbol, timeframe)
  const settings = useSyncExternalStore(store.subscribe, store.snapshot)
  const { views } = settings
  const wide = settings.wide && !small
  const view = openView(views)
  const page = useRef<HTMLDivElement>(null)
  const exporting = useContext(Exporting)
  const [dragged, setDragged] = useState<AnyCard | null>(null)
  const [over, setOver] = useState<AnyCard | null>(null)
  const [config, setConfig] = useState<CardId | null>(null)
  const Config = config && cards[config].config
  const head = <Head store={store} plugins={plugins} small={small} onTool={onTool} name={`${symbol} ${timeframe}`} a={a} />
  if (!a) return <>{head}{failed ? <p className="hint">{w.failed}</p> : <div className="analysis-card"><Loading /></div>}</>

  const arrange = (what: (v: Views) => Views) => store.arrange(what)
  const move = (card: AnyCard, to: AnyCard | null) => arrange((v) => moveCard(v, view.id, card, to))
  const press = (card: AnyCard) => (e: KeyboardEvent) => {
    if (!e.shiftKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') || !(e.target as Element).closest('h2')) return
    e.preventDefault()
    const to = view.cards[view.cards.indexOf(card) + (e.key === 'ArrowUp' ? -1 : 1)]
    if (!to) return
    move(card, to)
    // It may have gone into the other column, and the focus with the old one.
    requestAnimationFrame(() => page.current?.querySelector<HTMLElement>(`[data-card="${card}"] h2 button`)?.focus())
  }
  const drag = (card: AnyCard) => ({
    onPointerDown: (e: React.PointerEvent<HTMLElement>) => { e.currentTarget.draggable = !!(e.target as Element).closest('h2, header, .says') && !(e.target as Element).closest('.menu') },
    onDragStart: (e: DragEvent) => { e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', wordsFor(card, plugins).name); setDragged(card) },
    onDragEnd: () => { setDragged(null); setOver(null) },
    onDragOver: (e: DragEvent) => { if (dragged) { e.preventDefault(); setOver(card) } },
    onDrop: (e: DragEvent) => { if (dragged) { e.preventDefault(); move(dragged, card); setDragged(null); setOver(null) } },
  })
  const show = (card: AnyCard) => {
    const Body = isPlugin(card) ? null : cards[card].body
    const words = wordsFor(card, plugins)
    const menu = <CardMenu card={card} {...props} view={view} views={views} wide={wide} onAlarms={onAlarms} onConfig={() => !isPlugin(card) && setConfig(card)} />
    return (
      <div key={card} data-card={card} className={`slot ${dragged === card ? 'dragged' : over === card ? 'over' : ''}`} onKeyDown={press(card)} {...drag(card)}>
        <Frame value={{ title: words.name, open: !views.folded[view.id]?.includes(card), toggle: () => arrange((v) => foldCard(v, view.id, card)), menu, remove: () => arrange((v) => removeCard(v, view.id, card)) }}>
          {isPlugin(card) ? <PluginCard store={plugins} plugin={pluginOf(card)} chart={props.chart} symbol={symbol} />
            : Body && <Body a={a} state={state} symbols={symbols} onPlan={onPlan} onRules={onRules} onConfig={() => setConfig(card)} onShow={onShow} watched={watched} onSources={onSources} />}
        </Frame>
      </div>
    )
  }
  const [left, right] = columnsOf(view.cards)
  // Only problems get a line of their own, the rest tells the dot above.
  const trouble = failed ? w.failed : a.data.quality === 'delayed' || a.data.quality === 'gaps' ? say.data(a) : null
  const events = view.id === 'start' && settings.log
  const files = view.id === 'account' && exporting && (
    <p className="files">
      <button className="second" onClick={() => exporting.open('journal')}><Icon name="download" size={14} />{w.asFile}</button>
      <button className="second" onClick={exporting.journal}>{w.openJournal}</button>
    </p>
  )
  return (
    <Asking value={store}><Together value={view.cards}>
      {head}
      {trouble && <p className="failed">{trouble}</p>}
      {view.cards.length === 0 ? <Empty view={view} onSuggest={(id) => arrange((v) => suggest(v, id))} /> : wide
        ? <div className="cards wide" ref={page}><div>{left.map(show)}</div><div>{right.map(show)}{files}</div></div>
        : <div className="cards" ref={page}>{view.cards.map(show)}{view.cards.length > 1 && (view.changed || !view.builtIn) && <p className="order-hint"><Icon name="grip-vertical" size={14} />{w.dragHint}</p>}{files}</div>}
      {events && <Log a={a} state={state} onHide={() => void store.change({ log: false })} />}
      {Config && <Config store={store} onClose={() => setConfig(null)} />}
    </Together></Asking>
  )
}

function CardMenu({ card, store, plugins, chart, view, views, wide, small, onRules, onAlarms, onConfig, onSources }: PageProps & { card: AnyCard; view: ViewInfo; views: Views; wide: boolean; onConfig: () => void }) {
  const [others, setOthers] = useState(false)
  const [setting, setSetting] = useState(false)
  const { rules, alarm, lines, config, settings: Look }: Partial<(typeof cards)[CardId]> = isPlugin(card) ? {} : cards[card]
  const free = allViews(views).filter((v) => !v.cards.includes(card))
  const button = (icon: IconName, text: string, run: () => void) => <button type="button" onClick={run}><Icon name={icon} size={15} />{text}</button>
  return (
    <Drop className="card-menu" label={w.menuOf(wordsFor(card, plugins).name)} width={setting ? 340 : 230} side="right" onOpen={() => setSetting(false)} button={() => <Icon name="ellipsis" size={14} />}>
      {(close) => {
        const go = (run: () => void) => () => { close(); run() }
        if (setting && Look) return <Look store={store} onSources={go(onSources)} onClose={close} />
        return (
          <>
            {!wide && !small && button('maximize-2', w.openWide, go(() => void store.change({ wide: true })))}
            {rules && button('settings', config ? w.riskRules : w.configure, go(onRules))}
            {config && button('settings', w.configure, go(onConfig))}
            {Look && button('settings', w.configure, () => setSetting(true))}
            {alarm && button('bell', w.setAlarm, go(onAlarms))}
            {lines && button('activity', lines === 'levels' ? w.asLevels : w.asLines, go(() => store.add(chart, lines)))}
            <hr />
            {free.length > 0 && <button type="button" aria-expanded={others} onClick={() => setOthers(!others)}><Icon name="copy" size={15} /><span>{w.alsoIn}</span><Icon name={others ? 'chevron-down' : 'chevron-right'} size={14} /></button>}
            {others && free.map((v) => <button type="button" key={v.id} className="inner" onClick={go(() => store.arrange((x) => addCard(x, v.id, card)))}>{nameOf(v)}</button>)}
            {button('x', w.removeFrom(nameOf(view)), go(() => store.arrange((x) => removeCard(x, view.id, card))))}
          </>
        )
      }}
    </Drop>
  )
}

/** What happened, for a page that shows nothing else of the analysis. */
export function Events({ store, symbol, timeframe, state }: Props) {
  const { a } = useAnalysis(store, symbol, timeframe, 5000)
  return a && <Log a={a} state={state} onHide={() => void store.change({ log: false })} />
}
