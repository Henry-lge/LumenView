import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { createPortal } from 'react-dom'
import { alarmOn, allow, type Alarms, AlarmsPanel, openAlarms } from './alarms'
import { isBare } from './bare'
import { type Analysis, AnalysisPanel, type AnalysisStore, Events, EventWindow, ideaOf, openAnalysis, OteMenu } from './analysis'
import { ownLibrary, ownOf } from './analysis/own'
import { ownWords } from './analysis/words'
import { nameOf } from './analysis/Panel'
import { allViews } from './analysis/views'
import { api, type Settings, type State, type SymbolInfo } from './api'
import { Banners } from './Banners'
import { Bottom } from './Bottom'
import { calendar, CalendarPanel, SourceQuestion } from './calendar'
import { w as calendarWords } from './calendar/words'
import { type Drawing, kinds as drawingKinds } from './chart/drawings'
import type { CandleChart } from './chart/engine'
import { ChartGrid, pageOf } from './ChartGrid'
import { Connection, Latency } from './data'
import { type DeskStore, type Grid, grids, openDesk, shownOf, type Side, useDesk, windowsOf } from './desk'
import { DrawingBar, DrawingSettings } from './DrawingBar'
import { RangeBar } from './RangeBar'
import { serverFrame } from './core/frames'
import type { Timeframe } from './core/feed'
import { labelOf, timeframes } from './feed'
import { serverClock, utcOffset } from './format'
import { Export, Exporting, type ExportPage } from './export'
import { w as exportWords } from './export/words'
import { Icon, type IconName } from './icons'
import { journal } from './journal/store'
import { live, now, useCell } from './live'
import { library as supplied } from './pine/library'
import { useOn } from './pine/shelf'
import { type Kind, Library, type Notice, openPine, OwnSettings, PineSettings, type PineStore, usePine } from './pine'
import { replay } from './practice/replay'
import { ReplayBar, ReplayStatus } from './practice/ReplayBar'
import { ReplayPanel } from './practice/ReplayPanel'
import { Strip } from './practice/Strip'
import { venue } from './practice/venue'
import { attachBells } from './alarms/marks'
import { startSources, turnMute } from './notify'
import { Notices } from './notify/Notices'
import { w as notifyWords } from './notify/words'
import { useRemote } from './remote'
import { type OptionPlace, optionPages, Options } from './Options'
import { AiStatus, stopAi, useAiAccess } from './remote/Access'
import { Screener } from './screener/Screener'
import { LockedTicket, useRules } from './rules'
import { w as screenerWords } from './screener/words'
import { t } from './strings'
import { type Entry, timeframeOf } from './quick/find'
import { Find, Shortcuts } from './quick/Find'
import { type Action, actionOf, type CommandId, keysOf, loses } from './quick/keys'
import { keysText, w as quickWords } from './quick/words'
import { openPlugins } from './plugins/store'
import { RiskNotice } from './RiskNotice'
import { find as findSymbols, SymbolSearch } from './SymbolSearch'
import { Account, TopBar } from './TopBar'
import { instant, lines, planner } from './trading/ask'
import { chooseSize, openDraft } from './trading/draft'
import { sizer } from './trading/follow'
import { useLocked } from './trading/gate'
import { Ladder } from './ladder/Ladder'
import { w as ladderWords } from './ladder/words'
import { OrderForm } from './trading/OrderForm'
import { ChartMenu, PlanBar } from './trading/PlanBar'
import { Templates } from './trading/Templates'
import { AskedDialog } from './trading/Portfolio'
import { isUnclear } from './trading/rules'
import { ExtraWindow } from './Windows'
import { useWatchlists, WatchlistStore } from './watchlists/store'
import { Watchlist } from './watchlists/Watchlist'

export function Workspace({ state, settings }: { state: State; settings: Settings }) {
  const [symbols, setSymbols] = useState<Map<string, SymbolInfo> | null>(null)
  const [watchlists, setWatchlists] = useState<WatchlistStore | null>(null)
  const [desk, setDesk] = useState<DeskStore | null>(null)
  const [pine, setPine] = useState<PineStore | null>(null)
  const [analysis, setAnalysis] = useState<AnalysisStore | null>(null)
  const saved = useRef(settings)

  useEffect(() => {
    let current = true
    Promise.all([api.symbols(), api.watchlist(), api.watchlists()]).then(
      ([all, list, lists]) => {
        if (!current) return
        const known = new Map(all.map((s) => [s.name, s]))
        const { symbol, timeframe, layouts } = saved.current
        setSymbols(known)
        setWatchlists(new WatchlistStore(lists, list, (s) => known.has(s), t.watchlist))
        const bare = isBare(saved.current)
        const opened = openDesk(layouts, bare, {
          symbol: known.has(symbol) ? symbol : (list[0] ?? ''),
          timeframe: timeframes.find((x) => x.name === timeframe)?.name ?? 'H1',
        })
        // Before anything can be traded it has to be clear on which account.
        venue.load(opened.snapshot().paper, opened.setPaper)
        setDesk(opened)
        setPine(openPine(saved.current.pine, opened.charts()))
        setAnalysis(openAnalysis(saved.current.analysis, bare, opened.charts, (symbol) => calendar.last(symbol)?.time ?? null))
      },
      () => {},
    )
    return () => void (current = false)
  }, [])

  return (
    <>
      {symbols && watchlists && desk && pine && analysis ? (
        <Charts desk={desk} pine={pine} analysis={analysis} symbols={symbols} state={state} watchlists={watchlists} />
      ) : (
        <>
          <header className="topbar"><span className="space" /><Account state={state} /></header>
          <Banners state={state} />
          <div className="main"><section className="chart empty" /></div>
          <StatusBar state={state} symbol="" />
        </>
      )}
    </>
  )
}

interface ChartsProps {
  desk: DeskStore
  pine: PineStore
  analysis: AnalysisStore
  symbols: Map<string, SymbolInfo>
  state: State
  watchlists: WatchlistStore
}

/** Below this the window has no room for words in the bars and for a column that is always open. */
const narrow = matchMedia('(max-width: 1199px)')
const onNarrow = (f: () => void) => {
  narrow.addEventListener('change', f)
  return () => narrow.removeEventListener('change', f)
}

type Column = Side | 'analysis'
const columns: [Column, IconName, string][] = [
  ['watchlist', 'list', t.watchlist], ['screener', 'scan-search', screenerWords.title], ['trade', 'arrow-left-right', t.trade.title], ['analysis', 'chart-candlestick', t.analysis], ['alarms', 'bell', t.alarms.title],
  ['calendar', 'calendar', calendarWords.title],
]

function Charts({ desk, pine, analysis, symbols, state, watchlists }: ChartsProps) {
  const { scene, active, panels, planning, news, warned, shortcuts } = useDesk(desk)
  const { open: analysing, wide, log, risk } = useSyncExternalStore(analysis.subscribe, analysis.snapshot)
  const { tester } = usePine(pine)
  const small = useSyncExternalStore(onNarrow, () => narrow.matches)
  const ai = useAiAccess()
  const locked = useLocked(state)
  const barred = useRules()?.status?.locked ?? null
  const past = useCell(venue.mode) === 'replay'
  useEffect(() => analysis.setPast(past), [analysis, past])
  const [exporting, setExporting] = useState<ExportPage | null>(null)
  const exports = { open: setExporting, journal: () => desk.arrange({ page: 'journal', open: true }), events: () => setLogged(true) }
  const [logged, setLogged] = useState(false)
  const [dialog, setDialog] = useState<'search' | OptionPlace | null>(null)
  const [quick, setQuick] = useState<Extract<Action, { do: 'find' | 'help' | 'symbol' }> | null>(null)
  // In a small window the column starts closed, whatever was open in a large one.
  const [away, setAway] = useState(small)
  const { symbol, timeframe } = scene.charts.find((c) => c.id === active)!
  // The analysis only knows the timeframes of the server.
  const analysed = serverFrame(timeframe)
  const info = symbols.get(symbol)
  const select = (s: string) => desk.show({ symbol: s })
  const search = () => setDialog('search')
  const [shelf, setShelf] = useState<{ chart: string; kind: Kind } | null>(null)
  const library = (chart: string, kind: Kind) => setShelf({ chart, kind })
  // It closes with the chart it is for, and that can go with its window.
  const orphaned = shelf !== null && !shownOf(scene).some((c) => c.id === shelf.chart)
  useEffect(() => { if (orphaned) setShelf(null) }, [orphaned])
  const column: Column | null = away ? null : analysing ? 'analysis' : panels.side
  useWatchlists(watchlists)
  const watchlist = watchlists.active()
  const plugins = openPlugins(desk)
  const alarms: Alarms = openAlarms(desk, pine, analysis, calendar)
  const remote = useRemote({ desk, pine, analysis, alarms, symbols, watchlists })
  // Another function would build all charts anew.
  const charts = useRef(new Map<string, CandleChart>())
  const current = useCallback(() => charts.current.get(desk.snapshot().active) ?? null, [desk])
  const attach = useCallback((chart: CandleChart | null, id: string) => {
    if (chart) charts.current.set(id, chart)
    else charts.current.delete(id)
    pine.attach(chart, id)
    // In another window they are only to look at: its questions would come up here.
    lines.attach(chart, id, chart?.isElsewhere)
    journal.attach(chart, id)
    analysis.attach(chart, id)
    calendar.attach(chart, id)
    plugins.attach(chart, id)
    attachBells(pine, chart, id)
    remote(chart, id)
  }, [pine, analysis, plugins, remote])

  useEffect(() => calendar.start(), [])
  const askSource = useSyncExternalStore(calendar.subscribe, () => calendar.snapshot().ask)
  useEffect(() => startSources(desk, pine, calendar, (s) => symbols.get(s)?.digits ?? 5), [desk, pine, symbols])
  useEffect(() => calendar.follow(news), [news, state.clockOffset])
  useEffect(() => calendar.subscribe(analysis.renew), [analysis])
  useEffect(() => setAway(small), [small])
  useEffect(() => sizer.choose(planning.byRisk, risk.percent), [planning.byRisk, risk.percent])
  useEffect(() => {
    journal.marks.onOff = () => desk.prefer({ trades: false })
    journal.marks.turn(planning.trades)
  }, [desk, planning.trades])
  // An AI can open the analysis too.
  const before = useRef(analysing)
  useEffect(() => {
    if (analysing && !before.current) setAway(false)
    before.current = analysing
  }, [analysing])
  // A strategy that was just added shows its test by itself.
  useEffect(() => {
    if (tester) desk.arrange({ page: 'tester', open: true })
  }, [desk, tester])

  useEffect(() => analysis.announce((notice) => pine.announce(notice)), [analysis, pine])
  useEffect(() => alarms.start((s) => symbols.has(s)), [alarms, symbols])
  useEffect(() => { if (state.phase === 'online') alarms.renew() }, [alarms, state.phase, state.since])
  const alarmAt = (s: string, at: number, digits: number) => {
    allow()
    alarms.add({ kind: 'price', symbol: s, digits, price: Number(at.toFixed(digits)), rises: null })
    showAlarms()
  }
  const alarmOnDrawing = (s: string, d: Drawing) => {
    // The line is straight in this timeframe, and a little different in others.
    const own = scene.charts.find((c) => c.id === active)!
    const alarm = alarmOn(d, s, serverFrame(own.timeframe), symbols.get(s)?.digits ?? 5)
    if (!alarm) return
    allow()
    alarms.add(alarm)
    showAlarms()
  }
  const showAlarms = () => {
    // The list shows that it is there, or that there is no more room.
    if (column !== 'alarms') choose('alarms')
  }
  const look = ({ symbol: s, timeframe: tf }: Notice) => {
    if (!symbols.has(s)) return
    const shown = shownOf(scene)
    const there = shown.find((c) => c.symbol === s && (!tf || c.timeframe === tf))
    if (there) desk.activate(there.id)
    else desk.show({ symbol: s, ...(tf && { timeframe: tf }) })
  }
  const [sought, setSought] = useState<{ symbol: string; timeframe: Timeframe | null; time: number } | null>(null)
  const jump = (s: string, tf: Timeframe | null, time: number) => {
    if (s !== symbol || (tf && tf !== timeframe)) desk.show({ symbol: s, ...(tf && { timeframe: tf }) })
    setSought({ symbol: s, timeframe: tf, time })
  }
  // Runs after the effect with which the chart itself takes the new symbol.
  useEffect(() => {
    if (!sought || sought.symbol !== symbol || (sought.timeframe && sought.timeframe !== timeframe)) return
    setSought(null)
    void current()?.showTime(sought.time)
  }, [sought, symbol, timeframe, current])
  const size = (byRisk: boolean, percent: number | null) => {
    if (byRisk !== planning.byRisk) desk.prefer({ byRisk })
    if (percent !== risk.percent) void analysis.change({ risk: { ...risk, percent } })
  }
  const plan = (a: Analysis) => {
    const idea = ideaOf(a)
    if (!idea || !openDraft(planner, idea, true)) return
    // The setup tells the lots for this risk, so the draft has to as well. Later orders keep the size
    // that the user chose: with a risk that stayed on they would all need a stop loss.
    if (risk.percent !== null && !planning.byRisk) planner.editOrder(idea.symbol, idea.digits, { size: { on: true, percent: risk.percent, from: null } })
  }
  const choose = (next: Column) => {
    const close = next === column
    setAway(close && small)
    if (close && small) return
    if (analysing !== (next === 'analysis' && !close)) void analysis.change({ open: !analysing })
    desk.arrange({ side: close || next === 'analysis' ? null : next })
  }
  /** Unlike `choose` it never closes the column. */
  const reveal = (next: Column) => { if (column !== next) choose(next) }
  const keep = () => symbol && void watchlists.setSymbols(watchlist.includes(symbol) ? watchlist.filter((s) => s !== symbol) : [...watchlist, symbol]).catch(() => {})
  const step = (by: 1 | -1) => {
    if (!watchlist.length) return
    const at = watchlist.indexOf(symbol)
    select(watchlist[at < 0 ? 0 : (at + by + watchlist.length) % watchlist.length]!)
  }
  const alarmHere = () => {
    const bid = live.quote(symbol).value?.bid
    // Alarms wait for prices of today.
    if (info && bid && !past) alarmAt(symbol, bid, info.digits)
  }
  const showView = (view: string | undefined) => {
    if (!view) return
    analysis.arrange((v) => ({ ...v, view }))
    reveal('analysis')
  }
  const act = (a: Action) => {
    if (a.do === 'symbol' || a.do === 'find' || a.do === 'help') setQuick(a)
    else if (a.do === 'draw') desk.tools.set({ kind: a.kind, selected: null })
    else if (a.do === 'alarm') alarmHere()
    else if (a.do === 'keep') keep()
    else if (a.do === 'step') step(a.by)
    else if (a.do === 'replay') void (a.by > 0 ? replay.forward() : replay.back())
    else if (a.do === 'draft') {
      if (info && locked === null) openDraft(planner, { symbol, digits: info.digits, side: a.side })
      else if (locked) planner.notice(locked)
    } else if (a.do === 'stop') void stopAi().then(ai.load)
    else if (a.do === 'mute') planner.notice(turnMute(desk) ? notifyWords.mutedNow : notifyWords.mutedEnd)
    else if (a.do === 'view') showView(allViews(analysis.snapshot().views)[a.at]?.id)
    else {
      const there = shownOf(scene)[a.at]
      if (there) desk.activate(there.id)
    }
  }
  const latest = useRef(act)
  latest.current = act
  useEffect(() => {
    const press = (e: KeyboardEvent) => {
      // An open window or menu has its own keys, and nothing may change while a line is being dragged.
      if (document.querySelector('dialog[open], [role=menu], .menu:not(.said)') || planner.snapshot().drag) return
      const field = e.target instanceof HTMLElement && e.target.closest('input, textarea, select, [contenteditable]')
      const action = actionOf(e, !!field, desk.snapshot().shortcuts)
      // Outside of the replay its keys do nothing.
      if (!action || (action.do === 'replay' && replay.state.value.phase !== 'on')) return
      e.preventDefault()
      latest.current(action)
    }
    addEventListener('keydown', press)
    return () => removeEventListener('keydown', press)
  }, [desk])
  /** As it is written on the keyboard, nothing if it has none or another command got them. */
  const keysFor = (id: CommandId) => {
    const keys = keysOf(shortcuts, id)
    return keys === null || loses(shortcuts, id) ? undefined : keysText(keys, id)
  }
  const entries = (): Entry[] => {
    const entry = (group: Entry['group'], id: string, text: string, run: () => void, part: Partial<Entry> = {}): Entry => ({ group, id: `${group} ${id}`, text, run, ...part })
    const drawn: Partial<Record<Drawing['kind'], CommandId>> = { trend: 'trend', horizontal: 'horizontal', vertical: 'vertical', rectangle: 'rectangle', fibonacci: 'fibonacci' }
    const { scripts, templates } = pine.snapshot()
    return [
      ...columns.map(([name, , label]) => entry('page', name, label, () => reveal(name))),
      ...allViews(analysis.snapshot().views).map((v, i) => entry('page', `view ${v.id}`, quickWords.view(nameOf(v)), () => showView(v.id), { keys: i < 9 ? quickWords.viewKey(i + 1) : undefined })),
      ...quickWords.pages.filter(([page]) => page !== 'closed' || venue.mode.value !== 'broker').map(([page, name]) => entry('page', page, name, () => desk.arrange({ page, open: true }))),
      ...optionPages(ai.access !== null).map((p) => entry('page', `options ${p.id}`, quickWords.options(p.name), () => setDialog(p.id))),
      ...timeframes.map((x) => entry('timeframe', x.name, x.label, () => desk.show({ timeframe: x.name }))),
      ...templates.map((x) => entry('template', x.id, x.name, () => useOn(pine, analysis, x.id, active), { hint: quickWords.template([...(x.own ?? []).map((o) => ownWords.names[o.id]), ...x.items.flatMap((i) => pine.find(i.script)?.name ?? [])].join(', ')) })),
      ...ownLibrary.map((s) => entry('indicator', s.id, s.name, () => analysis.add(active, ownOf(s.id)!), { hint: s.hint })),
      ...[...supplied, ...scripts].map((s) => entry('indicator', s.id, s.name, () => pine.add(s.id, active), { hint: s.hint })),
      ...desk.snapshot().layouts.map((l) => entry('layout', l.id, l.name, () => desk.open(l.id))),
      ...(Object.keys(grids) as Grid[]).map((g) => entry('layout', `grid ${g}`, t.layout.grids[g], () => desk.setGrid(g))),
      ...drawingKinds.map((k) => entry('tool', k, t.draw.kinds[k], () => act({ do: 'draw', kind: k }), { keys: drawn[k] && keysFor(drawn[k]) })),
      entry('action', 'alarm', quickWords.alarm, alarmHere, { keys: keysFor('alarm') }),
      entry('action', 'keep', quickWords.keep, keep, { keys: keysFor('keep') }),
      entry('action', 'next', quickWords.next, () => step(1), { keys: keysFor('next') }),
      entry('action', 'previous', quickWords.previous, () => step(-1), { keys: keysFor('previous') }),
      entry('action', 'magnet', quickWords.magnet, () => desk.tools.set({ magnet: !desk.tools.magnet })),
      entry('action', 'export', exportWords.action, () => setExporting('candles')),
      entry('action', 'help', quickWords.shortcuts, () => setQuick({ do: 'help' }), { keys: keysFor('help') }),
    ]
  }
  const typed = (query: string): Entry[] => {
    const tf = timeframeOf(query)
    return [
      ...(tf ? [{ id: `timeframe ${tf}`, group: 'timeframe' as const, text: labelOf(tf), run: () => desk.show({ timeframe: tf }) }] : []),
      ...findSymbols(symbols, query).slice(0, 8).map((s): Entry => ({ id: `symbol ${s.name}`, group: 'symbol', text: s.name, hint: s.description, run: () => select(s.name) })),
    ]
  }
  return (
    <>
      <TopBar
        desk={desk} state={state} symbols={symbols} chart={current} small={small} onSearch={search}
        ai={<AiStatus ai={ai} onOpen={() => setDialog('ai')} />} onLibrary={() => setShelf({ chart: active, kind: 'supplied' })}
        onRules={() => setDialog('rules')} onStanding={() => showView('account')}
      />
      <Strip ai={ai} />
      <ReplayBar symbol={symbol} />
      <Banners state={state} onRules={() => setDialog('rules')} onLock={() => reveal('trade')} />
      <div className="main">
        <DrawingBar tools={desk.tools} symbol={symbol} />
        <div className="center">
          <div className="charts">
            <ChartGrid store={desk} pine={pine} analysis={analysis} plugins={plugins} symbols={symbols} state={state} onSearch={search} onLibrary={library} onChart={attach} />
            {windowsOf(scene).map((w) => <ExtraWindow key={w.id} window={w} store={desk} pine={pine} analysis={analysis} plugins={plugins} symbols={symbols} state={state} onSearch={search} onLibrary={library} onChart={attach} />)}
            <Notices store={pine} desk={desk} alarms={alarms} onLook={look} />
            <DrawingSettings tools={desk.tools} onAlarm={past ? null : alarmOnDrawing} />
            <PlanBar symbols={symbols} state={state} form={column === 'trade' ? symbol : null} />
            <ChartMenu state={state} tools={desk.tools} onAlarm={past ? null : alarmAt} />
          </div>
          <RangeBar desk={desk} chart={current} state={state} />
          <Bottom desk={desk} pine={pine} analysis={analysis} chart={active} symbols={symbols} state={state} onSelect={select} />
        </div>
        <aside className={`side ${column === 'analysis' && wide && !small ? 'wide' : ''}`} hidden={column === null}>
          {column === 'watchlist' && <Watchlist store={watchlists} symbols={symbols} active={symbol} state={state} past={past} onSearch={search} onSelect={select} />}
          {column === 'watchlist' && log && symbol && !past && <Events key={`${symbol} ${analysed}`} store={analysis} symbol={symbol} timeframe={analysed} state={state} />}
          {column === 'screener' && <Screener desk={desk} symbols={symbols} watchlists={watchlists} active={symbol} state={state} onSelect={(symbol, timeframe) => desk.show({ symbol, timeframe })} />}
          {column === 'analysis' && past && <ReplayPanel symbol={symbol} timeframe={analysed} />}
          {column === 'analysis' && !past && <Exporting value={exports}><AnalysisPanel store={analysis} plugins={plugins} chart={active} symbol={symbol} timeframe={analysed} state={state} symbols={symbols} small={small} onPlan={locked === null ? plan : null} onRules={() => setDialog('rules')} onShow={(time) => void current()?.showTime(time)} onAlarms={() => reveal('alarms')} onTool={() => library(active, 'tools')} watched={watchlist} onSources={() => setDialog('sources')} /></Exporting>}
          {column === 'alarms' && <AlarmsPanel alarms={alarms} desk={desk} pine={pine} symbols={symbols} onPhone={() => setDialog('notify')} />}
          {column === 'calendar' && <CalendarPanel desk={desk} symbol={symbol} state={state} />}
          <div className="trade-side" hidden={column !== 'trade'}>
            <header className="side-head"><h1>{t.trade.title}</h1><span>{symbol}</span></header>
            {barred && <LockedTicket info={info} onJournal={() => desk.arrange({ page: 'journal', open: true })} onRules={() => setDialog('rules')} />}
            {!barred && info && (
              <div className="ways segments" role="group" aria-label={t.trade.title}>
                {[false, true].map((ladder) => <button key={String(ladder)} type="button" aria-pressed={planning.ladder === ladder} onClick={() => desk.prefer({ ladder })}>{ladder ? 'DOM' : ladderWords.order}</button>)}
              </div>
            )}
            {!barred && info && planning.ladder && <Ladder key={symbol} desk={desk} analysis={past ? null : analysis} info={info} timeframe={analysed} state={state} open={column === 'trade'} onSize={size} />}
            {!barred && info && !planning.ladder && <Templates key={`${symbol} ${analysed}`} desk={desk} info={info} timeframe={analysed} state={state} percent={risk.percent} />}
            {!barred && !(info && planning.ladder) && (info ? <OrderForm key={symbol} info={info} state={state} onSize={(on, percent) => chooseSize(planner, symbol, { on, percent }, size)} /> : <p className="hint">{t.trade.chooseSymbol}</p>)}
          </div>
        </aside>
        <nav className="rail" aria-label={t.panels}>
          {columns.map(([name, icon, label]) => (
            <button key={name} aria-pressed={column === name} aria-label={label} title={label} onClick={() => choose(name)}><Icon name={icon} size={20} width={1.6} /><span>{label}</span></button>
          ))}
          <span className="space" />
          {ai.access && <button aria-label={t.ai.title} title={t.ai.title} onClick={() => setDialog('ai')}><Icon name="bot" size={20} width={1.6} /><span>{t.ai.short}</span></button>}
          <button aria-label={t.options.title} title={t.options.title} onClick={() => setDialog('rules')}><Icon name="settings" size={20} width={1.6} /><span>{t.options.title}</span></button>
        </nav>
      </div>
      <PineSettings store={pine} pageOf={pageOf} />
      <OwnSettings store={analysis} alarms={alarms} desk={desk} pageOf={pageOf} onTemplate={(chart) => library(chart, 'templates')} />
      <OteMenu store={analysis} pageOf={pageOf} onPlan={locked === null && !past ? (idea) => { if (openDraft(planner, idea, true)) reveal('trade') } : null} onAlarm={alarmAt} />
      {shelf && !orphaned && createPortal(<Library desk={desk} plugins={plugins} store={pine} analysis={analysis} chart={shelf.chart} symbol={scene.charts.find((c) => c.id === shelf.chart)!.symbol} server={state.server} first={shelf.kind} onPage={(page) => desk.arrange({ page, open: true })} onSources={() => { setShelf(null); setDialog('sources') }} onClose={() => setShelf(null)} />, pageOf(shelf.chart))}
      <AskedDialog symbols={symbols} />
      {quick?.do === 'find' && <QuickFind quick={quick} help={keysFor('help') ?? null} entries={entries} more={typed} onClose={() => setQuick(null)} />}
      {quick?.do === 'help' && <Shortcuts own={shortcuts} onClose={() => setQuick(null)} />}
      {(dialog === 'search' || quick?.do === 'symbol') && <SymbolSearch first={quick?.do === 'symbol' ? quick.text : ''} symbols={symbols} list={watchlist} onSelect={select} onChange={(list) => void watchlists.setSymbols(list).catch(() => {})} onClose={() => { setDialog(null); setQuick(null) }} />}
      {logged && symbol && !past && <EventWindow symbol={symbol} timeframe={analysed} state={state} symbols={symbols} watchlists={watchlists} alarms={alarms} pine={pine} onShow={jump} onClose={() => setLogged(false)} />}
      {exporting && symbol && <Export first={exporting} symbol={symbol} timeframe={analysed} symbols={symbols} analysis={analysis} pine={pine} plugins={plugins} chart={active} onClose={() => setExporting(null)} />}
      {dialog && dialog !== 'search' && <Options first={dialog} desk={desk} plugins={plugins} analysis={analysis} ai={ai} symbols={symbols} watched={watchlist} onClose={() => setDialog(null)} />}
      <Connection state={state} symbol={symbol} digits={info?.digits ?? 5} onArchive={() => setDialog('data')} />
      {!warned ? <RiskNotice onRead={desk.setWarned} /> : askSource && <SourceQuestion />}
      <StatusBar state={state} symbol={symbol} onInstant={() => setDialog('trade')} />
    </>
  )
}

/** The entries stay as they were when it opened, or every price would sort them anew. */
function QuickFind({ quick, help, entries, more, onClose }: { help: string | null; quick: Extract<Action, { do: 'find' }>; entries: () => Entry[]; more: (query: string) => Entry[]; onClose: () => void }) {
  const [all] = useState(entries)
  const [find] = useState(() => more)
  return <Find first={quick.text} help={help} only={quick.only} entries={all} more={find} onClose={onClose} />
}

interface StatusProps {
  state: State
  symbol: string
  /** Opens where it can be turned off. */
  onInstant?: () => void
}

function StatusBar({ state, symbol, onInstant }: StatusProps) {
  const atOnce = useCell(instant)
  const at = useCell(now)
  const link = useCell(live.link)
  const mode = useCell(venue.mode)
  const portfolio = useCell(live.portfolio)
  const quote = useCell(live.quote(symbol))
  const clock = state.clockOffset === null ? '–' : `${serverClock(Math.floor(at / 1000) + state.clockOffset)} (${utcOffset(state.clockOffset)})`
  const orders = state.phase !== 'online' || link !== 'ok' ? t.trade.offline
    : mode !== 'broker' ? t.practice.status[mode]
    : !portfolio ? t.trade.loading
      : portfolio.blocked ? t.trade.blocked[portfolio.blocked]
        : portfolio.problem ? t.trade.certainAgain : isUnclear(portfolio) ? t.trade.clearAgain : t.trade.possible[portfolio.kind]
  return (
    <footer className="statusbar">
      <span>{orders}</span>
      {atOnce && onInstant && <button className="at-once" title={t.plan.instantHint} onClick={onInstant}><Icon name="triangle-alert" size={13} />{t.plan.instant}</button>}
      <span className="space" />
      {mode !== 'replay' && <Latency symbol={symbol} state={state} />}
      {mode === 'replay' ? <ReplayStatus symbol={symbol} /> : quote && <span>{t.lastTick(Math.max(0, Math.round((at - quote.received) / 1000)))}</span>}
      {mode !== 'replay' && <span title={t.serverTimeHint}>{t.serverTime} {link === 'ok' ? clock : '–'}</span>}
    </footer>
  )
}
