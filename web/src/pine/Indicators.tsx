import { type FormEvent, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import type { AnalysisStore } from '../analysis'
import { detailOf, type Own, ownOf, scriptOf, specs } from '../analysis/own'
import { addCard, openView, removeCard } from '../analysis/views'
import { nameOf as viewName } from '../analysis/Panel'
import { ownWords } from '../analysis/words'
import { useModal } from '../away'
import type { DeskStore, Page } from '../desk'
import { Market } from '../market/Market'
import { w as marketWords } from '../market/words'
import type { PluginStore } from '../plugins/store'
import { Icon, type IconName } from '../icons'
import { t } from '../strings'
import { isStrategy, reports, type Script } from './library'
import { Preview } from './Preview'
import { allowAlerts } from './ring'
import { about, cardOf, categories, type Category, countsTicks, type Group, groups as toolGroups, inCategory, inGroup, madeOf, tools, isLocked, isNear, isDepth, isPublic, matching, needsOf, notInReplay, shelfWords as w, strategies, supplied, useOn } from './shelf'
import { type Active, usePine, type PineStore } from './store'

interface Props {
  store: PineStore
  analysis: AnalysisStore
  /** What the tab with the marketplace needs. */
  desk: DeskStore
  plugins: PluginStore
  chart: string
  symbol: string
  server: string | null
  /** What it opens with. */
  first: Kind
  onPage: (page: Page) => void
  /** Closes this and opens the data sources. */
  onSources: () => void
  onClose: () => void
}

/** What the library opens with. */
export type Kind = 'supplied' | 'templates' | 'tools'
const tabs = ['indicators', 'tools', 'strategies', 'own'] as const
type Tab = (typeof tabs)[number]
type Place = 'favorites' | 'active' | 'templates' | 'all' | Category | Group
const home: Record<Tab, Place> = { indicators: 'structure', tools: 'decision', strategies: 'all', own: 'all' }

const isGroup = (p: Place): p is Group => (toolGroups as readonly string[]).includes(p)

/** The window with everything that can be put on a chart. */
export function Library({ store, analysis, desk, plugins, chart, symbol, server, first, onPage, onSources, onClose }: Props) {
  const { views } = useSyncExternalStore(analysis.subscribe, analysis.snapshot)
  const view = openView(views)
  const viewed = tools.filter((s) => view.cards.includes(cardOf(s.id)!))
  const ours = analysis.of(chart)
  const { scripts, templates, favorites, active: all, unsaved } = usePine(store)
  const active = all.filter((a) => a.chart === chart)
  const box = useModal('input')
  const rows = useRef<HTMLDivElement>(null)
  const [tab, setTab] = useState<Tab>(first === 'tools' ? 'tools' : 'indicators')
  const [place, setPlace] = useState<Place>(first === 'templates' ? 'templates' : first === 'tools' ? home.tools : home.indicators)
  const [market, setMarket] = useState(false)
  const [query, setQuery] = useState('')
  const [at, setAt] = useState(0)

  const lists: Record<Tab, Script[]> = { indicators: supplied, tools, strategies, own: scripts }
  const marked = lists[tab].filter((s) => favorites.includes(s.id))
  // A search looks everywhere, whatever is chosen.
  const searching = query.trim() !== ''
  // A category and a group of tools can have the same name, so the title is no key.
  const sections: [key: string, title: string, scripts: Script[]][] = searching
    ? [...categories.map((c): [string, string, Script[]] => [`category ${c}`, w.names[c], matching(inCategory(c), query)]), ...toolGroups.map((g): [string, string, Script[]] => [`group ${g}`, w.groups[g], matching(inGroup(g), query)]), ['strategies', w.tabs.strategies, matching(strategies, query)], ['own', w.tabs.own, matching(scripts, query)]]
    : place === 'favorites' ? [[place, w.favorites, marked]] : place === 'all' ? [[place, w.tabs[tab], lists[tab]]] : place === 'active' && tab === 'tools' ? [[place, w.inView, viewed]] : place === 'active' || place === 'templates' ? [] 
      // The other tools follow the chosen group.
      : isGroup(place) ? [place, ...toolGroups.filter((g) => g !== place)].map((g) => [`group ${g}`, w.groups[g], inGroup(g)]) : [[`category ${place}`, w.names[place], inCategory(place)]]
  const groups = sections.filter(([, , list]) => list.length > 0)
  const found = groups.flatMap(([, , list]) => list)
  const chosen = Math.min(at, found.length - 1)
  const pick = found[chosen]
  useEffect(() => void rows.current?.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' }), [chosen])

  const onChart = (id: string) => view.cards.some((c) => `card:${c}` === id) || active.some((a) => a.script === id) || ours.some((x) => scriptOf(x.id) === id)
  const add = (id: string) => {
    if (isLocked(id)) return
    const [card, own] = [cardOf(id), ownOf(id)]
    if (card) analysis.arrange((v) => addCard(v, view.id, card))
    else if (own) analysis.add(chart, own)
    else store.add(id, chart)
  }
  const show = (page: Page) => {
    onPage(page)
    onClose()
  }
  const go = (next: Place) => {
    setPlace(next)
    setQuery('')
    setAt(0)
  }
  const step = (by: number) => {
    const next = (chosen + by + found.length) % found.length
    setAt(next)
  }
  const entry = (p: Place, name: string, count: number) => (
    <button key={p} aria-pressed={!searching && p === place} onClick={() => go(p)}>{name}<span>{count}</span></button>
  )
  let index = -1
  return (
    <dialog ref={box} className="indicators" aria-labelledby="indicators" onCancel={onClose} onClick={(e) => e.target === box.current && onClose()}>
      <header>
        <h1 id="indicators">{w.title}</h1>
        <div className="segments" role="group" aria-label={w.kinds}>
          {tabs.map((x) => <button key={x} aria-pressed={!market && !searching && x === tab} onClick={() => { setMarket(false); setTab(x); go(home[x]) }}>{w.tabs[x]}</button>)}
          <button aria-pressed={market} onClick={() => setMarket(true)}>{marketWords.name}</button>
        </div>
        <button className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={18} /></button>
      </header>
      {market ? <Market desk={desk} pine={store} plugins={plugins} analysis={analysis} /> : <>
      <label className="find">
        <Icon name="search" />
        <input
          value={query} placeholder={tab === 'tools' ? w.findTool : w.find} aria-label={t.pine.find} spellCheck={false} autoComplete="off"
          role="combobox" aria-expanded aria-controls="scripts-found" aria-activedescendant={pick && `script-${chosen}`}
          onChange={(e) => { setQuery(e.target.value); setAt(0) }}
          onKeyDown={(e) => {
            const by = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0
            if (by && found.length) step(by)
            else if (e.key === 'Enter' && pick) add(pick.id)
            else return
            e.preventDefault()
          }}
        />
      </label>
      <div className="body">
        <nav aria-label={w.categories}>
          {entry('favorites', w.favorites, marked.length)}
          {tab === 'tools' ? entry('active', w.inView, viewed.length) : entry('active', t.pine.onChart, ours.length + active.length)}
          <hr />
          {tab === 'indicators' ? categories.map((c) => entry(c, w.names[c], inCategory(c).length))  : tab === 'tools' ? toolGroups.map((g) => entry(g, w.groups[g], inGroup(g).length)) : entry('all', w.all, lists[tab].length)}
          <span className="space" />
          {tab !== 'tools' && entry('templates', t.pine.templates, templates.length)}
          {tab === 'own' && <button className="second" onClick={() => { store.create(t.pine.newName); show('editor') }}><Icon name="code" size={15} />{t.pine.create}</button>}
        </nav>
        <div className="list" ref={rows}>
          {!searching && place === 'templates' ? <Templates store={store} analysis={analysis} chart={chart} /> : !searching && place === 'active' && tab !== 'tools' ? (
            <>
              {ours.length + active.length === 0 && <p className="hint">{t.pine.noneOnChart}</p>}
              <ul>
                {ours.map((x) => <OwnOnChart key={x.id} store={analysis} chart={chart} own={x} onSettings={() => { onClose(); analysis.edit({ chart, id: x.id }) }} />)}
                {active.map((a) => <OnChart key={a.id} store={store} active={a} onSettings={() => { onClose(); store.openSettings(a.id) }} onTester={() => { store.openTester(a.id); show('tester') }} />)}
              </ul>
            </>
          ) : (
            <>
              {found.length === 0 && <p className="hint">{searching ? t.pine.nothingFound : place === 'favorites' ? w.noFavorites : tab === 'tools' ? w.emptyView : t.pine.noOwn}</p>}
              <div id="scripts-found" role="listbox" aria-label={w.list}>
                {groups.map(([key, title, list]) => (
                  <div key={key} role="group" aria-label={title}>
                    <h2 aria-hidden="true">{title}</h2>
                    {list.map((s) => {
                      const i = ++index
                      return (
                        // The keys stay in the search field, so a click must not take the focus from it.
                        <div key={s.id} id={`script-${i}`} className={`entry ${isLocked(s.id) ? 'locked' : onChart(s.id) ? 'on' : ''}`} role="option" aria-selected={i === chosen} onMouseDown={(e) => e.preventDefault()} onClick={() => setAt(i)} onDoubleClick={() => !onChart(s.id) && add(s.id)}>
                          <p><strong>{s.name}</strong><span>{cardOf(s.id) ? s.hint : scripts.includes(s) ? w.ownScript : w.needs[needsOf(s.id)]}</span></p>
                          {isLocked(s.id) ? <em>{w.noSource}</em> : onChart(s.id) ? <em>{cardOf(s.id) ? w.inNamed(viewName(view)) : t.pine.onChart}</em> : isNear(s.id) && <em>{w.near}</em>}
                          {isLocked(s.id) || onChart(s.id)
                            ? <Icon name={isLocked(s.id) ? 'lock' : 'check'} size={17} />
                            : <button className="icon" tabIndex={-1} aria-label={cardOf(s.id) ? w.toView(viewName(view)) : t.pine.add(s.name)} title={cardOf(s.id) ? w.toView(viewName(view)) : t.pine.add(s.name)} onDoubleClick={(e) => e.stopPropagation()} onClick={(e) => { e.stopPropagation(); setAt(i); add(s.id) }}><Icon name="plus" size={17} /></button>}
                        </div>
                      )
                    })}
                  </div>
                ))}
              </div>
            </>
          )}
        </div>
        {pick && isLocked(pick.id) && <Locked script={pick} symbol={symbol} server={server} onSources={onSources} />}
        {pick && !isLocked(pick.id) && (
          <aside aria-label={pick.name}>
            <Preview id={pick.id} strategy={isStrategy(pick.source)} />
            <div><h2>{pick.name}</h2><p>{about[pick.id] ?? pick.hint ?? w.ownScript}</p></div>
            <Facts script={pick} own={scripts.includes(pick)} />
            <span className="space" />
            <Actions store={store} script={pick} own={scripts.includes(pick)} marked={favorites.includes(pick.id)} view={cardOf(pick.id) && viewName(view)} removable={(cardOf(pick.id) ?? ownOf(pick.id)) !== null && onChart(pick.id)}
              onAdd={() => add(pick.id)} onRemove={() => { const card = cardOf(pick.id); if (card) analysis.arrange((v) => removeCard(v, view.id, card)); else analysis.remove(chart, ownOf(pick.id)!) }} onEdit={() => { store.edit(pick.id); show('editor') }} />
          </aside>
        )}
      </div>
      </>}
      {unsaved && <p className="error">{t.pine.unsaved}</p>}
    </dialog>
  )
}

/** What the connected sources have, and why that is not enough. */
function Locked({ script: s, symbol, server, onSources }: { script: Script; symbol: string; server: string | null; onSources: () => void }) {
  return (
    <aside aria-label={s.name}>
      <div><h2>{s.name}</h2><p>{s.hint}</p></div>
      <hr />
      <h3>{w.sources(symbol)}</h3>
      <dl>
        {[[server ?? w.broker, w.brokerHas], [w.exchange, w.notConnected]].map(([name, has]) => <div key={name}><dt><Icon name="x" size={14} />{name}</dt><dd>{has}</dd></div>)}
      </dl>
      <p className="note"><Icon name="info" size={16} />{w.whyOrders}</p>
      <span className="space" />
      <footer><button className="second" disabled><Icon name="lock" size={15} />{w.unlocks}</button></footer>
      <button className="link sources" onClick={onSources}>{w.toSources}</button>
    </aside>
  )
}

/** Where its values come from, and what has to be known about them. */
function Facts({ script: s, own }: { script: Script; own: boolean }) {
  const card = cardOf(s.id)
  const facts: [IconName, string][] = card ? [['database', w.made[madeOf(card)]], ['cpu', w.lazy], ['bot', card === 'sentiment' ? w.notAi : w.ai]] : [
    ['database', s.id === 'lumen:profile' ? w.profile : isPublic(s.id) ? w.made.public : isDepth(s.id) ? w.made.book : w.fromCandles],
    ...(s.source ? [['code', own ? w.ownScript : w.script] as [IconName, string]] : []),
    ...(countsTicks(s.id) ? [['info', w.ticks] as [IconName, string]] : []),
    ...(notInReplay(s.id) ? [['history', w.noReplay] as [IconName, string]] : []),
    ['bot', w.ai],
  ]
  return <ul className="facts">{facts.map(([icon, text]) => <li key={icon}><Icon name={icon} size={14} />{text}</li>)}</ul>
}

interface ActionsProps { store: PineStore; script: Script; own: boolean; marked: boolean; view: string | null; removable: boolean; onAdd: () => void; onRemove: () => void; onEdit: () => void }

/** One of the program's own is there once or not at all. A script can be there several times. */
function Actions({ store, script: s, own, marked, view, removable, onAdd, onRemove, onEdit }: ActionsProps) {
  const [edit, star] = [own ? t.pine.editOne(s.name) : t.pine.copyOne(s.name), marked ? w.unstar(s.name) : w.star(s.name)]
  return (
    <footer>
      {removable ? <button className="second" onClick={onRemove}>{view === null ? w.off : w.offView(view)}</button> : <button className="primary" onClick={onAdd}><Icon name="plus" size={15} />{view === null ? w.toChart : w.toView(view)}</button>}
      {s.source && <button className="second square" aria-label={edit} title={edit} onClick={onEdit}><Icon name="pencil" size={15} /></button>}
      <button className="second square star" aria-pressed={marked} aria-label={star} title={star} onClick={() => store.mark(s.id, !marked)}><Icon name="star" size={15} /></button>
    </footer>
  )
}

/** Sets of indicators that were kept. */
function Templates({ store, analysis, chart }: { store: PineStore; analysis: AnalysisStore; chart: string }) {
  const { templates, active } = usePine(store)
  const own = analysis.of(chart)
  const none = own.length === 0 && !active.some((a) => a.chart === chart)
  const [name, setName] = useState('')
  const save = (e: FormEvent) => {
    e.preventDefault()
    if (name.trim() && store.keepTemplate(name.trim(), chart, own)) setName('')
  }
  return (
    <>
      <form className="keep-template" onSubmit={save}>
        <input value={name} maxLength={60} disabled={none} placeholder={t.pine.templateName} aria-label={t.pine.templateName} onChange={(e) => setName(e.target.value)} />
        <button className="primary" disabled={none || !name.trim()}>{t.pine.keepTemplate}</button>
      </form>
      <p className="hint">{none ? t.pine.nothingToKeep : t.pine.templateHint}</p>
      <ul>
        {templates.map((x) => (
          <li key={x.id}>
            <button className="add" title={t.pine.applyTemplate(x.name)} onClick={() => useOn(store, analysis, x.id, chart)}><strong>{x.name}</strong><span>{[...(x.own ?? []).map((o) => ownWords.names[o.id]), ...x.items.map((i) => store.find(i.script)?.name ?? t.pine.goneScript)].join(', ')}</span></button>
            <button className="icon" aria-label={t.pine.forgetTemplate(x.name)} title={t.pine.forgetTemplate(x.name)} onClick={() => store.forgetTemplate(x.id)}><Icon name="x" size={15} /></button>
          </li>
        ))}
      </ul>
    </>
  )
}

/** One that the program draws itself. Its details need no timeframe here. */
function OwnOnChart({ store, chart, own, onSettings }: { store: AnalysisStore; chart: string; own: Own; onSettings: () => void }) {
  const name = ownWords.names[own.id]
  const icon = (label: string, image: IconName, run: () => void) => <button className="icon" aria-label={label} title={label} onClick={run}><Icon name={image} size={15} /></button>
  return (
    <li>
      <p><strong>{name}</strong><small>{detailOf(own)}</small></p>
      {icon(own.hidden ? t.pine.show(name) : t.pine.hide(name), own.hidden ? 'eye-off' : 'eye', () => store.setVisible(chart, own.id, own.hidden === true))}
      {specs[own.id].length > 0 && icon(t.pine.settingsOf(name), 'settings', onSettings)}
      {icon(t.pine.remove(name), 'x', () => store.remove(chart, own.id))}
    </li>
  )
}

/** A script of this chart, with everything that can be done to it. */
function OnChart({ store, active: a, onSettings, onTester }: { store: PineStore; active: Active; onSettings: () => void; onTester: () => void }) {
  const { status, prepared, tests } = usePine(store)
  const now = status[a.id]
  const name = store.nameOf(a)
  const icon = (label: string, image: IconName, run: () => void) => <button className="icon" aria-label={label} title={label} onClick={run}><Icon name={image} size={15} /></button>
  return (
    <li>
      <p>
        <strong>{name}</strong>
        {now?.kind === 'computing' && <small>{t.pine.computing}</small>}
        {now?.kind === 'error' && <small className="error">{now.message}</small>}
      </p>
      {tests[a.id] && <button className="quiet" onClick={onTester}>{t.pine.tester}</button>}
      {reports(store.find(a.script)?.source) && (
        <button className="quiet" aria-pressed={a.alerts} title={t.pine.alertsHint} onClick={() => { if (!a.alerts) allowAlerts(); store.setAlerts(a.id, !a.alerts) }}>{a.alerts ? t.pine.alertsOn : t.pine.alertsOff}</button>
      )}
      {icon(a.visible ? t.pine.hide(name) : t.pine.show(name), a.visible ? 'eye' : 'eye-off', () => store.setVisible(a.id, !a.visible))}
      {prepared[a.id] && icon(t.pine.settingsOf(name), 'settings', onSettings)}
      {icon(t.pine.remove(name), 'x', () => store.remove(a.id))}
    </li>
  )
}
