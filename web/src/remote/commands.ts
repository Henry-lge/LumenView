// What an AI can do in this window. Each command does what a click of the user
// does, on the same stores. Nothing here trades, signs in or changes what the
// AI is allowed to do: that stays in crates/guard and with the user.

import type { Probe, Wanted } from '../alarms/script'
import { type Alarm, type Alarms, alarmOn, closing, crossings, depthSides, limits, longestNote, mostAlarms, mostMarkets, type NewAlarm, newsImpacts, oftens, sessionNames, structures } from '../alarms/store'
import { nameOf } from '../alarms/words'
import type { AnalysisStore } from '../analysis'
import { inputsOf, type Own, ownLibrary, ownOf, scriptOf, type Shown, specs as ownSpecs, standard, toShown, withShown } from '../analysis/own'
import { ownWords } from '../analysis/words'
import { type Flaw, type look as page, paintNames, themes } from '../appearance'
import type { SymbolInfo } from '../api'
import type { StudyContent } from '../chart/api'
import { type Drawing, type DrawingStore, type Kind, kinds, hasText, plainStyle, pointsOf, takesPoints } from '../chart/drawings'
import { mostCompared } from '../chart/compare'
import type { CandleChart } from '../chart/engine'
import { scaleModes, styles } from '../chart/look'
import type { Timeframe } from '../core/feed'
import { readFrame } from '../core/frames'
import { comparedOf, type DeskStore, type Grid, grids, type Links, lookOf, shownOf } from '../desk'
import { timeframes } from '../feed'
import { library } from '../pine/library'
import { choose, propertySpecs } from '../pine/properties'
import { countOf, type Goal, valuesOf } from '../pine/search'
import { fewWindows, verdict } from '../pine/walk'
import type { InputSpec, Prepared, Value } from '../pine/protocol'
import { useOn } from '../pine/shelf'
import type { Active, PineStore, Template } from '../pine/store'
import type { Sources } from '../feeds/store'
import { type Agenda, impacts, newsFor } from '../calendar/news'
import { averages, noFilter, readScreen, resultsOf, type Scanned, scanned, signals, sorts, symbolsIn, trends } from '../screener/filter'
import type { ScanStore } from '../screener/store'
import { activeOf, type Book, change, cleanName, isGroup, type List, mostLists, mostSymbols, symbolsOf, withSymbols } from '../watchlists/store'
import type { View as PluginView } from '../plugins/types'
import { type Diary, journalCommands } from './journal'
import { Refused } from './refused'

export type View = Pick<CandleChart, 'market' | 'bars' | 'image' | 'showRange' | 'contentOf'>

export interface Desktop {
  desk: DeskStore
  pine: PineStore
  analysis: AnalysisStore
  alarms: Alarms
  /** Runs a script without a chart, to see which lines and inputs it has. */
  look: (want: Wanted) => Promise<Probe>
  appearance: Pick<typeof page, 'value' | 'shade' | 'change'>
  symbols: Map<string, SymbolInfo>
  journal: Diary
  watchlists: () => Book
  /** Fails if the program does not accept it. */
  setWatchlists: (book: Book) => Promise<void>
  scans: Pick<ScanStore, 'start' | 'read' | 'snapshot'>
  agenda: () => Promise<Agenda>
  /** What an AI may know about the data sources. The program decides that. */
  sources: () => Promise<Sources>
  plugins: () => Promise<PluginView>
  /** An open chart. */
  chart: (id: string) => View | undefined
  /** Which account the buttons of the window trade on. The tools that trade always mean the broker's. */
  account: () => 'broker' | 'paper' | 'replay'
  /** In the replay: the moment that the charts show, in Unix milliseconds. */
  past: () => number | null
  /** The user drags a line, plans an order or has a trade dialog open, so no chart may change under their hands. */
  busy: () => boolean
  /** The user holds an order line right now. Its price is where the pointer is, so nothing may move the scale. */
  holds: () => boolean
  /** Someone switched alerts on without a click. */
  onAlerts: () => void
}

const invalid = (message: string) => new Refused('invalidArgument', message)
const missing = (message: string) => new Refused('notFound', message)

/** For the time after a change, when a missing part no longer means that nothing was changed. */
function changed<T>(read: () => T): T {
  try {
    return read()
  } catch (err) {
    throw err instanceof Refused ? new Error(err.message) : err
  }
}

/** Drawings of an AI are known by their id, also after a restart. */
const mark = 'ai-'
export const isByAi = (d: Drawing) => d.id.startsWith(mark)

/** Removes what AIs drew on one symbol, or on all. Returns how much that was. */
export function removeAiDrawings(store: DrawingStore, only?: string): number {
  let count = 0
  for (const symbol of only === undefined ? Object.keys(store.toJSON()) : [only]) {
    const all = store.of(symbol)
    const rest = all.filter((d) => !isByAi(d))
    if (rest.length < all.length) store.commit(symbol, rest)
    count += all.length - rest.length
  }
  return count
}

const unseen: Record<Flaw, string> = {
  numbers: 'the numbers of the axes could not be read on this background',
  up: 'rising candles and the target of an order could hardly be seen on the background',
  down: 'falling candles and the stop of an order could hardly be seen on the background',
  same: 'rising and falling could hardly be told apart, nor target and stop',
}

const mostDrawings = 500
const mostText = 300
/** How long to wait for candles or a script. The program gives up later. */
const patience = 20_000

async function until(done: () => boolean, ms = patience): Promise<boolean> {
  for (const end = Date.now() + ms; !done();) {
    if (Date.now() > end) return false
    await new Promise((r) => setTimeout(r, 40))
  }
  return true
}

type Args = Record<string, any>

export function commands(on: Desktop): Record<string, (args: Args) => unknown> {
  const { desk, pine, analysis, alarms, symbols } = on
  const { store: drawings } = desk.tools

  const known = (name: string) => {
    if (!symbols.has(name)) throw new Refused('notFound', `there is no symbol ${JSON.stringify(name)}, see search_symbols`)
    return name
  }
  const undisturbed = () => {
    if (on.busy()) throw new Refused('notSent', 'the user is dragging a line or preparing an order, so the charts stay as they are. Try again later')
  }
  const unheld = () => {
    if (on.holds()) throw new Refused('notSent', 'the user is dragging a line in the chart. Try again in a few seconds')
  }
  /** A chart the user sees, the active one without an id. */
  const visible = (id?: string) => {
    const { scene, active } = desk.snapshot()
    const spec = shownOf(scene).find((c) => c.id === (id ?? active))
    if (!spec) throw missing('there is no open chart with this id, see get_workspace')
    return spec
  }
  const viewOf = (id?: string) => {
    const spec = visible(id)
    const view = on.chart(spec.id)
    if (!view) throw new Refused('internal', 'this chart shows nothing, its symbol may be unknown')
    return { spec, view }
  }
  const loaded = (id: string) => until(() => {
    const spec = desk.snapshot().scene.charts.find((c) => c.id === id)
    const view = on.chart(id)
    return !!spec && !!view && view.market.symbol === spec.symbol && view.market.timeframe === spec.timeframe && view.bars.length > 0
  })
  /** In the replay nothing a chart shows is of now, so everything read from one says so. */
  const replayed = () => {
    const at = on.past()
    return at === null ? {} : { replay: { at, note: 'the user replays the past: this chart ends at that time and does not show the market of now' } }
  }
  const stateOf = (id: string) => {
    const spec = desk.snapshot().scene.charts.find((c) => c.id === id)!
    const bars = on.chart(id)?.bars
    return {
      id, ...(spec.window && { window: spec.window }), symbol: spec.symbol, timeframe: spec.timeframe, look: lookOf(spec), compare: comparedOf(spec),
      candles: bars?.length ? { count: bars.length, from: bars.time(0), to: bars.time(bars.length - 1) } : null,
      ...replayed(),
    }
  }

  const lookNow = () => ({ theme: on.appearance.value.theme, shows: on.appearance.shade, colors: on.appearance.value.colors[on.appearance.shade] })

  const activeScript = (id: string) => {
    const found = pine.snapshot().active.find((a) => a.id === id)
    if (!found) throw missing('there is no indicator with this id, see get_workspace')
    return found
  }
  /** The program's own indicators are on a chart once at most, so both make the id. */
  const ownId = (chart: string, x: Own) => `${scriptOf(x.id)}@${chart}`
  const ownAt = (id: string): { chart: string; own: Own } | null => {
    const [, script, chart] = /^(.+?)@(.+)$/.exec(id) ?? []
    const kind = script && ownOf(script)
    if (!kind) return null
    const own = desk.charts().includes(chart!) && analysis.of(chart!).find((x) => x.id === kind)
    if (!own) throw missing('there is no indicator with this id, see get_workspace')
    return { chart: chart!, own }
  }
  const ownSummary = (chart: string, x: Own) => ({
    id: ownId(chart, x), name: ownWords.names[x.id], script: scriptOf(x.id), visible: !x.hidden, alerts: false, strategy: false,
    status: x.hidden || analysis.contentOf(chart, x.id) ? 'ready' : 'waiting',
  })
  const ownIndicator = (id: string) => {
    const { chart, own } = ownAt(id)!
    const view = on.chart(chart)
    const content = analysis.contentOf(chart, own.id)
    const now = inputsOf(own)
    return {
      ...ownSummary(chart, own), chart, symbol: view?.market.symbol, timeframe: view?.market.timeframe, ...replayed(),
      inputs: ownSpecs[own.id].map((s) => ({ key: s.key, title: s.title, type: s.type, value: now[s.key]!, default: s.defval, min: s.min, max: s.max, options: s.options })),
      shows: view && content ? readContent(content, view.bars) : null,
    }
  }
  const configureOwn = (id: string, inputs: Args, properties: Args, alerts?: boolean) => {
    const { chart, own } = ownAt(id)!
    if (Object.keys(properties).length || alerts) throw invalid('this indicator has only inputs, no properties and no alerts')
    if (Object.keys(inputs).length) analysis.configure(chart, own.id, configured(ownSpecs[own.id], own.inputs ?? {}, inputs, 'input'))
  }

  const summary = (a: Active) => {
    const { status, prepared } = pine.snapshot()
    const now = status[a.id]
    return {
      id: a.id, name: pine.nameOf(a), script: a.script, visible: a.visible, alerts: a.alerts, strategy: prepared[a.id]?.strategy ?? null,
      // Scripts of charts that are not open do not run.
      status: now?.kind ?? 'waiting', ...(now?.kind === 'error' && { error: now.message }),
    }
  }
  const template = (x: Template) => ({ id: x.id, name: x.name, builtIn: (x.own ?? []).map((o) => ({ script: scriptOf(o.id), name: ownWords.names[o.id], inputs: inputsOf(o), visible: !o.hidden })), indicators: x.items.map((i) => ({ script: i.script, name: pine.find(i.script)?.name ?? null, inputs: i.inputs, properties: i.properties, visible: i.visible })) })
  const computed = (id: string) => until(() => {
    const { status, active } = pine.snapshot()
    return !active.some((a) => a.id === id) || (status[id] !== undefined && status[id].kind !== 'computing')
  })
  const indicator = (id: string, trades = 20) => {
    const a = activeScript(id)
    const { prepared, tests } = pine.snapshot()
    const script = prepared[id]
    const values = (specs: InputSpec[], own: Record<string, Value>) => specs.map((s) => ({
      key: s.key, title: s.title, type: s.type, value: own[s.key] ?? s.defval, default: s.defval, min: s.min, max: s.max, options: s.options,
    }))
    const view = on.chart(a.chart)
    const content = view?.contentOf(id)
    const test = tests[id]
    return {
      ...summary(a), chart: a.chart, symbol: view?.market.symbol, timeframe: view?.market.timeframe, ...replayed(),
      inputs: script && values(script.inputs, a.inputs),
      properties: script?.properties ? values(propertySpecs(script.properties, a.properties, pine.termsOf(id)), a.properties) : undefined,
      ...(pine.snapshot().logs[id]?.length && { log: pine.snapshot().logs[id]!.slice(-50) }),
      shows: view && content ? readContent(content, view.bars) : null,
      test: test && {
        symbol: test.symbol, timeframe: test.timeframe, from: test.times[0], candles: test.times.length, summary: test.tested.summary,
        trades: trades > 0 ? test.tested.trades.slice(-trades) : [],
      },
    }
  }

  /** The changed values, checked like in the settings window. */
  const configured = (specs: InputSpec[], before: Record<string, Value>, change: Args, what: string): Record<string, Value> => {
    const all = { ...before }
    for (const [key, value] of Object.entries(change)) {
      const spec = specs.find((s) => s.key === key)
      if (!spec) throw invalid(`there is no ${what} ${JSON.stringify(key)}, only ${specs.map((s) => s.key).join(', ') || 'none'}`)
      check(spec, value, symbols)
      if (value === spec.defval) delete all[key]
      else all[key] = value as Value
    }
    return all
  }
  const strategyOf = (id: string) => {
    activeScript(id)
    const script = pine.snapshot().prepared[id]
    if (!script?.strategy) throw invalid('only a strategy without mistakes can be searched')
    return script
  }
  /** Which values a search shall try. */
  const aimOf = (script: Prepared, inputs: Args, goal = 'net_profit', minTrades = 10) => {
    const axes = Object.entries(inputs as Record<string, { from: number; to: number; step: number }>).map(([key, range]) => {
      const spec = script.inputs.find((s) => s.key === key)
      if (!spec || spec.options || (spec.type !== 'int' && spec.type !== 'float')) throw invalid(`${JSON.stringify(key)} is no number input of this strategy, see get_indicator`)
      const axis = { key, ...range }
      if (valuesOf(axis).length === 0) throw invalid(`${key} needs from <= to and a step above 0`)
      for (const x of [axis.from, axis.to]) check(spec, x, symbols)
      if (spec.type === 'int' && !Number.isInteger(axis.step)) throw invalid(`the step of ${key} must be a whole number`)
      return axis
    })
    if (countOf(axes) === 0) throw invalid('name at least one input')
    return { axes, goal: searchGoals[goal]!, minTrades }
  }
  const configure = (id: string, inputs: Args, properties: Args) => {
    const a = activeScript(id)
    if (Object.keys(inputs).length + Object.keys(properties).length === 0) return
    const script = pine.snapshot().prepared[id]
    if (!script) throw invalid('the script has a mistake, so its inputs are unknown')
    const nextInputs = configured(script.inputs, a.inputs, inputs, 'input')
    // A changed kind drops the number that belonged to the old one.
    const chosen = choose(a.properties, properties as Record<string, Value>)
    const kept = Object.fromEntries(Object.entries(a.properties).filter(([key]) => key in chosen))
    const nextProperties = configured(script.properties ? propertySpecs(script.properties, chosen, pine.termsOf(id)) : [], kept, properties, 'property')
    pine.configure(id, nextInputs, nextProperties)
  }
  const setAlerts = (id: string, alerts: boolean) => {
    if (alerts) on.onAlerts()
    pine.setAlerts(id, alerts)
  }

  /** What a chart shows, in the names of change_overlays. Not the risk rules: those belong to the user. */
  const overlays = (chart = desk.snapshot().active) => {
    const { shown, blocks } = toShown(analysis.of(chart))
    return { shown, blocks, page: analysis.snapshot().open }
  }

  const alarmOf = (id: string) => {
    const found = desk.snapshot().alarms.find((a) => a.id === id)
    if (!found) throw missing('there is no alarm with this id, see list_alarms')
    return found
  }
  const describeAlarm = (a: Alarm) => {
    const { rises: _, what, digits: __, until, kind, by, mute, often, ...rest } = a as Alarm & Args
    const trouble = alarms.trouble(a.id)
    return {
      ...rest, kind: kind === 'line' || kind === 'zone' || kind === 'note' ? 'drawing' : kind === 'zones' ? 'analysisZones' : kind, name: nameOf(a),
      ...(kind === 'structure' && { structure: what }), howOften: kind === 'price' || kind === 'line' || kind === 'note' ? 'once' : (often ?? 'every'),
      tellsWith: { ...desk.snapshot().notify.ways.alarms, ...by }, ...(mute !== undefined && mute > Date.now() && { silentUntil: new Date(mute).toISOString() }),
      expires: until === undefined ? null : new Date(until).toISOString(),
      ...(trouble && { problem: trouble.kind === 'error' ? trouble.message : trouble.kind === 'unavailable' ? 'not available: no market depth comes from the broker, so this alarm cannot tell anything' : trouble.kind === 'noCalendar' ? 'the calendar is off, so this alarm cannot tell anything' : trouble.kind === 'noLimit' ? 'the user set no loss limit' : 'its drawing, script or line does not exist any more' }),
    }
  }
  const scanState = () => {
    const { state, timeframe, total, done, empty, began, ended } = on.scans.snapshot()
    return { state, timeframe, total, done, empty, began: began ? new Date(began).toISOString() : null, ended: ended === null ? null : new Date(ended).toISOString() }
  }
  const noteOf = (note: unknown) => {
    if (typeof note !== 'string' || note.length > longestNote) throw invalid(`a note has at most ${longestNote} characters`)
    return note.trim()
  }
  /** null: never. */
  const endIn = (hours: number) => {
    if (!Number.isFinite(hours) || hours < 0 || hours > 24 * 366) throw invalid('expiresInHours must be 0 to 8784')
    return hours === 0 ? null : Date.now() + hours * 3_600_000
  }
  const newAlarm = async ({ kind, symbol, timeframe, price, drawing, script, inputs = {}, plot, when, than, times, structure, side, percent, seconds, way, session, window: opening, ticks, minutes, impact }: Args): Promise<NewAlarm> => {
    const { digits } = symbols.get(known(symbol))!
    const frame = () => {
      if (!timeframes.some((x) => x.name === timeframe)) throw invalid('this kind needs a timeframe')
      return timeframe as Timeframe
    }
    switch (kind) {
      case 'price':
        if (!(Number.isFinite(price) && price > 0)) throw invalid('this kind needs a price')
        return { kind, symbol, digits, price: Number(price.toFixed(digits)), rises: null }
      case 'setup': return { kind, symbol, timeframe: frame() }
      case 'analysisZones': return { kind: 'zones', symbol, digits, timeframe: frame() }
      case 'spread':
        if (!(times >= limits.times[0] && times <= limits.times[1])) throw invalid(`this kind needs times, ${limits.times.join(' to ')}`)
        if (seconds !== undefined && !(seconds >= 0 && seconds <= limits.seconds[1])) throw invalid(`seconds must be ${limits.seconds.join(' to ')}`)
        return { kind, symbol, times, ...(seconds > 0 && { seconds }) }
      case 'structure':
        if (!structures.includes(structure)) throw invalid(`this kind needs structure, one of ${structures.join(', ')}`)
        if (way !== undefined && way !== 'up' && way !== 'down') throw invalid('way must be up or down')
        return { kind, symbol, timeframe: frame(), what: structure, ...(way && { way }) }
      case 'session':
        if (!sessionNames.includes(session)) throw invalid(`this kind needs session, one of ${sessionNames.join(', ')}`)
        return { kind, symbol, session }
      case 'killzone': {
        const names = analysis.windowsFor(symbol).spans.map((s) => s.name)
        if (!names.includes(opening)) throw invalid(`this kind needs window, one of ${names.join(', ')}`)
        return { kind, symbol, window: opening }
      }
      case 'trades':
        if (!(Number.isInteger(ticks) && ticks >= limits.ticks[0] && ticks <= limits.ticks[1])) throw invalid(`this kind needs ticks, ${limits.ticks.join(' to ')}`)
        return { kind, symbol, ticks }
      case 'divergence': return { kind, symbol, timeframe: frame() }
      case 'news':
        if (!(Number.isInteger(minutes) && minutes >= limits.minutes[0] && minutes <= limits.minutes[1])) throw invalid(`this kind needs minutes, ${limits.minutes.join(' to ')}`)
        if (!newsImpacts.includes(impact ?? 'high')) throw invalid(`impact must be one of ${newsImpacts.join(', ')}`)
        return { kind, symbol, minutes, impact: impact ?? 'high' }
      case 'rule':
        if (!(percent >= limits.used[0] && percent <= limits.used[1])) throw invalid(`this kind needs percent, ${limits.used.join(' to ')}`)
        return { kind, symbol, percent }
      case 'imbalance':
        if (!depthSides.includes(side)) throw invalid(`this kind needs side, one of ${depthSides.join(', ')}`)
        if (!(percent >= limits.percent[0] && percent <= limits.percent[1])) throw invalid(`this kind needs percent, ${limits.percent.join(' to ')}`)
        if (seconds !== undefined && !(seconds >= 0 && seconds <= limits.seconds[1])) throw invalid(`seconds must be ${limits.seconds.join(' to ')}`)
        return { kind, symbol, side, percent, ...(seconds > 0 && { seconds }) }
      case 'drawing': {
        const d = drawings.of(symbol).find((x) => x.id === drawing)
        if (!d) throw missing('there is no drawing with this id on this symbol, see list_drawings')
        const alarm = alarmOn(d, symbol, timeframe as Timeframe, digits)
        if (!alarm) throw invalid('an alarm fits only lines, channels, zones like rectangles, and notes')
        if (alarm.kind === 'line') frame()
        return alarm
      }
      case 'indicator': {
        const found = pine.find(script)
        if (!found) throw missing('there is no script with this id, see list_scripts')
        const at = frame()
        const ask = (own: Record<string, Value>) => on.look({ symbol, timeframe: at, digits, source: found.source, inputs: own }).catch((err: Error) => { throw invalid(`the script does not run: ${err.message}`) })
        let { script: prepared, lines } = await ask({})
        if (prepared.strategy) throw invalid('a strategy cannot have such an alarm, see change_indicator')
        const own = configured(prepared.inputs, {}, inputs, 'input')
        if (Object.keys(own).length) lines = (await ask(own)).lines
        const isLine = (x: unknown) => x === closing || lines.includes(x as string)
        const all = [...lines, closing].map((l) => JSON.stringify(l)).join(', ')
        if (!isLine(plot)) throw invalid(`plot must be one of ${all}`)
        if (!crossings.includes(when)) throw invalid(`when must be one of ${crossings.join(', ')}`)
        if (!Number.isFinite(than) && !(isLine(than) && than !== plot)) throw invalid(`than must be a number or another one of ${all}`)
        return { kind, symbol, digits, timeframe: at, script, name: found.name, inputs: own, plot, when, than }
      }
      default: throw invalid('unknown kind')
    }
  }

  return {
    async list_plugins() {
      const { sandbox, plugins } = await on.plugins()
      return {
        canRun: sandbox.state === 'ready', sandbox,
        plugins: plugins.map(({ id, state, manifest, allowed }) => ({ id, state, allowed, ...(manifest && { title: manifest.title, version: manifest.version, author: manifest.author, about: manifest.about, rights: manifest.rights }) })),
      }
    },
    ...journalCommands(on.journal, desk, on.account),

    list_alarms({ symbol }) {
      if (symbol !== undefined) known(symbol)
      return { alarms: desk.snapshot().alarms.filter((a) => symbol === undefined || a.symbol === symbol).map(describeAlarm), most: mostAlarms, spokenAloud: desk.snapshot().notify.ways.alarms.voice && !desk.snapshot().notify.muted }
    },
    async add_alarm({ expiresInHours = 0, note, howOften, ...wanted }) {
      const extras = { ...(note !== undefined && { note: noteOf(note) }), ...(howOften !== undefined && howOften !== 'every' && { often: howOften }) }
      if (howOften !== undefined && howOften !== 'every' && !oftens.includes(howOften)) throw invalid(`howOften must be one of every, ${oftens.join(', ')}`)
      const until = endIn(expiresInHours)
      const alarm = await newAlarm(wanted)
      const before = new Set(desk.snapshot().alarms)
      if (!alarms.add({ ...alarm, ...extras, ...(until !== null && { until }) })) {
        throw new Refused('limitExceeded', `there can be at most ${mostAlarms} alarms, on at most ${mostMarkets} pairs of symbol and timeframe`)
      }
      on.onAlerts()
      // An equal one that was there is on again.
      const made = desk.snapshot().alarms.find((a) => !before.has(a))
      return { alarm: made ? describeAlarm(made) : null }
    },
    change_alarm({ id, on: turned, expiresInHours, note }) {
      alarmOf(id)
      if (note !== undefined) alarms.adjust(id, { note: noteOf(note) })
      const until = expiresInHours === undefined ? undefined : endIn(expiresInHours)
      if (until !== undefined) alarms.setEnd(id, until)
      if (turned !== undefined) {
        if (turned) on.onAlerts()
        alarms.turn(id, turned)
      }
      return { alarm: changed(() => describeAlarm(alarmOf(id))) }
    },
    remove_alarm({ id }) {
      const alarm = describeAlarm(alarmOf(id))
      alarms.remove(id)
      return { removed: alarm }
    },

    get_workspace() {
      const { scene, active, layouts, unsaved } = desk.snapshot()
      const { active: scripts, notices, unsaved: unsavedScripts } = pine.snapshot()
      return {
        grid: scene.grid, links: scene.links, appearance: lookNow(), windowTradesOn: on.account(), ...replayed(),
        charts: shownOf(scene).map((c) => ({
          ...stateOf(c.id), active: c.id === active, indicators: [...analysis.of(c.id).map((x) => ownSummary(c.id, x)), ...scripts.filter((a) => a.chart === c.id).map(summary)],
        })),
        layouts: layouts.map((l) => ({ id: l.id, name: l.name, charts: l.scene.charts.map((c) => `${c.symbol} ${c.timeframe}`) })),
        watchlist: symbolsOf(activeOf(on.watchlists())), watchlists: on.watchlists().lists.map((l) => describeList(l, on.watchlists().active)),
        drawings: Object.fromEntries(Object.entries(drawings.toJSON()).filter(([, list]) => list.length).map(([symbol, list]) => [symbol, list.length])),
        lastAlerts: notices.slice(0, 20).map(({ from, time, symbol, text }) => ({ from, time, symbol, text })),
        overlays: overlays(), unsaved: unsaved || unsavedScripts,
      }
    },

    get_chart_image({ chart }) {
      const { spec, view } = viewOf(chart)
      const { symbol, timeframe } = view.market
      return { image: view.image(), chart: spec.id, symbol, timeframe, ...replayed() }
    },

    async show_chart({ chart, symbol, timeframe }) {
      const spec = visible(chart)
      if (symbol !== undefined) known(symbol)
      const frame = timeframe === undefined ? undefined : readFrame(timeframe)
      if (frame === null) throw invalid('unknown timeframe')
      undisturbed()
      desk.activate(spec.id)
      if (symbol !== undefined || frame !== undefined) {
        desk.show({ ...(symbol !== undefined && { symbol }), ...(frame !== undefined && { timeframe: frame }) })
      }
      return { loaded: await loaded(spec.id), chart: stateOf(spec.id) }
    },

    change_look({ chart, style, box, scale, inverted }) {
      const spec = visible(chart)
      if (style !== undefined && !styles.includes(style)) throw invalid('unknown style')
      if (scale !== undefined && !scaleModes.includes(scale)) throw invalid('unknown scale')
      if (box !== undefined && !(Number.isFinite(box) && box >= 0)) throw invalid('box must be a price, a volume or 0')
      undisturbed()
      const other = style !== undefined && style !== lookOf(spec).style
      desk.dress({
        // The size of one kind of brick means nothing for another.
        ...(other && { style, box: 0 }), ...(box !== undefined && { box }), ...(scale !== undefined && { scale }),
        ...(inverted !== undefined && { inverted: inverted === true }),
      }, spec.id)
      return { chart: spec.id, look: lookOf(visible(spec.id)) }
    },

    change_theme({ theme, ...colors }) {
      const { appearance } = on
      if (theme !== undefined && !themes.includes(theme)) throw invalid('unknown theme')
      const given = paintNames.filter((p) => colors[p] !== undefined)
      for (const p of given) if (colors[p] !== 'default' && !/^#[0-9a-f]{6}$/i.test(colors[p])) throw invalid(`${p} must look like "#1a2b3c", or be "default"`)
      const [flaw] = appearance.change(theme, Object.fromEntries(given.map((p) => [p, colors[p] === 'default' ? null : colors[p]])))
      if (flaw) throw invalid(`${unseen[flaw]}, so nothing was changed`)
      return lookNow()
    },

    compare_symbols({ chart, symbols: list }) {
      const spec = visible(chart)
      if (!Array.isArray(list) || list.length > mostCompared) throw invalid(`symbols must be a list of at most ${mostCompared}`)
      list.forEach(known)
      if (list.includes(spec.symbol)) throw invalid('the chart already shows this symbol')
      undisturbed()
      desk.compare(list, spec.id)
      return { chart: spec.id, compare: comparedOf(visible(spec.id)), look: lookOf(visible(spec.id)) }
    },

    async show_range({ chart, from, to }) {
      const { spec } = viewOf(chart)
      if (!(from <= to)) throw invalid('from must not be after to')
      undisturbed()
      await loaded(spec.id)
      const { view } = viewOf(spec.id)
      undisturbed()
      return { complete: await view.showRange(from, to) }
    },

    arrange_charts({ grid, linkSymbol, linkTimeframe, linkCrosshair }) {
      if (grid !== undefined && !Object.hasOwn(grids, grid)) throw invalid('unknown grid')
      undisturbed()
      const links: Partial<Links> = {
        ...(linkSymbol !== undefined && { symbol: linkSymbol }), ...(linkTimeframe !== undefined && { timeframe: linkTimeframe }),
        ...(linkCrosshair !== undefined && { crosshair: linkCrosshair }),
      }
      if (grid !== undefined) desk.setGrid(grid as Grid)
      if (Object.keys(links).length) desk.link(links)
      const { scene } = desk.snapshot()
      return { grid: scene.grid, links: scene.links, charts: shownOf(scene).map((c) => stateOf(c.id)) }
    },

    save_layout({ name }) {
      const text = String(name).trim()
      if (!text || text.length > 60) throw invalid('the name must have 1 to 60 characters')
      desk.keep(text)
      const { id } = desk.snapshot().layouts.find((l) => l.name.toLowerCase() === text.toLowerCase())!
      return { id, name: text }
    },
    async open_layout({ id }) {
      if (!desk.snapshot().layouts.some((l) => l.id === id)) throw missing('there is no layout with this id, see get_workspace')
      undisturbed()
      desk.open(id)
      const { scene } = desk.snapshot()
      const shown = shownOf(scene)
      const all = await Promise.all(shown.map((c) => loaded(c.id)))
      return { loaded: all.every(Boolean), charts: shown.map((c) => stateOf(c.id)) }
    },
    delete_layout({ id }) {
      const layout = desk.snapshot().layouts.find((l) => l.id === id)
      if (!layout) throw missing('there is no layout with this id, see get_workspace')
      desk.forget(id)
      return { deleted: layout.name }
    },

    change_overlays({ chart, shown = {}, blocks, page }) {
      for (const [name, on] of Object.entries(shown as Args)) {
        if (!Object.hasOwn(standard, name) || typeof on !== 'boolean') throw invalid(`there is no overlay ${JSON.stringify(name)}`)
      }
      if (blocks !== undefined && ![3, 4, 5].includes(blocks)) throw invalid('blocks must be 3 to 5')
      const { id } = visible(chart)
      unheld()
      if (Object.keys(shown).length || blocks !== undefined) analysis.set(id, withShown(analysis.of(id), shown as Partial<Shown>, blocks))
      if (page !== undefined) void analysis.change({ open: page === true })
      return { chart: id, ...overlays(id) }
    },

    async change_watchlist({ list: name, add = [], remove = [], group, show }) {
      let book = on.watchlists()
      const shown = book.active
      let list = name === undefined ? activeOf(book) : book.lists.find((l) => l.id === name || l.name === name)
      if (!list) {
        if (!cleanName(String(name))) throw invalid('the list needs a name')
        if (book.lists.length >= mostLists) throw new Refused('limitExceeded', `there can be at most ${mostLists} lists`)
        book = change.add(book, String(name))
        list = activeOf(book)
      }
      const { id } = list
      add.forEach(known)
      const symbols = [...new Set([...symbolsOf(list).filter((s) => !remove.includes(s)), ...add])]
      if (symbols.length > mostSymbols) throw new Refused('limitExceeded', `a list can have at most ${mostSymbols} symbols`)
      book = change.list(withSymbols(book, id, symbols), id, (l) => {
        if (group === undefined) return l
        const title = cleanName(String(group))
        if (!title) throw invalid('the group needs a name')
        const grouped = change.group(l, title) ?? l
        return add.reduce((all: List, s: string) => change.into(all, s, title), grouped)
      })
      await on.setWatchlists({ ...book, active: show ? id : shown })
      return { watchlist: describeList(on.watchlists().lists.find((l) => l.id === id)!, on.watchlists().active) }
    },
    async start_screener({ timeframe, scope = 'all', symbols: only, show }) {
      if (!scanned.includes(timeframe as Scanned)) throw invalid(`the timeframe must be one of ${scanned.join(', ')}`)
      only?.forEach(known)
      const shown = symbolsOf(activeOf(on.watchlists())).filter((s) => symbols.has(s))
      const wanted: string[] = only ? [...new Set<string>(only)] : symbolsIn(scope === 'all' || scope === 'watchlist' ? scope : { path: scope }, symbols.values(), shown)
      if (!wanted.length) throw missing('there are no symbols in this scope. It is all, watchlist, or the first part of a path from search_symbols')
      await on.scans.start(wanted, timeframe)
      if (show) desk.arrange({ side: 'screener' })
      return { scan: scanState() }
    },
    async get_calendar({ symbol, currency, impact = 'medium', hoursBack = 12, hoursAhead = 168 }) {
      if (symbol !== undefined) known(symbol)
      if (!impacts.includes(impact)) throw invalid('impact must be holiday, low, medium or high')
      const { on: turnedOn, read, failed, releases } = await on.agenda()
      if (!turnedOn) throw new Refused('notSent', 'the calendar is off, so nothing is known about news. The user can turn it on in the calendar page')
      if (read === null) throw new Refused('internal', 'the calendar could not be loaded')
      const now = Date.now()
      const code = currency && String(currency).toUpperCase()
      const shown = releases.filter((r) => symbol !== undefined || impacts.indexOf(r.impact) >= impacts.indexOf(impact))
      const found = (symbol === undefined ? shown : newsFor(symbol, shown, impact))
        .filter((r) => (!code || r.currency === code) && r.at >= now - hoursBack * 3_600_000 && r.at <= now + hoursAhead * 3_600_000)
      return {
        read: new Date(read).toISOString(), ...(failed && { problem: 'the last attempt to renew it failed' }),
        releases: found.slice(0, 200).map(({ at, ...r }) => ({ time: new Date(at).toISOString(), inMinutes: Math.round((at - now) / 60_000), ...r })),
      }
    },
    async get_data_sources() {
      const { mt5, capital } = await on.sources()
      const { withheld, read, ...rest } = capital
      return {
        broker: { abilities: mt5 },
        capitalCom: {
          ...rest, lastRead: read === null ? null : new Date(read).toISOString(), withheld,
          ...(withheld && { reason: 'The terms of Capital.com do not clearly allow passing its data on to an AI, so only the user sees it in the app, in the analysis under markets.' }),
        },
      }
    },
    async get_screener({ limit = 50, ...wanted }) {
      const lists = { trend: trends, average: averages, signal: signals, sort: sorts }
      for (const [key, all] of Object.entries(lists)) {
        if (wanted[key] !== undefined && !(all as readonly string[]).includes(wanted[key])) throw invalid(`${key} must be one of ${all.join(', ')}`)
      }
      await on.scans.read()
      // What it does not understand would be left out in silence.
      const screen = readScreen({ ...noFilter, ...wanted })
      for (const key of ['rsiFrom', 'rsiTo', 'volumeFrom', 'within'] as const) {
        if (wanted[key] !== undefined && screen[key] !== wanted[key]) throw invalid(`${key} is out of range`)
      }
      const found = resultsOf(on.scans.snapshot(), screen)
      return { scan: scanState(), matches: found.length, findings: found.slice(0, Math.max(1, Math.min(200, limit))).map(({ at: _, ...f }) => f) }
    },
    async delete_watchlist({ list: name }) {
      const book = on.watchlists()
      const list = book.lists.find((l) => l.id === name || l.name === name)
      if (!list) throw missing('there is no such watchlist, see get_workspace')
      if (book.lists.length === 1) throw invalid('the last watchlist stays')
      await on.setWatchlists(change.drop(book, list.id))
      return { deleted: describeList(list, book.active) }
    },

    list_drawings({ symbol }) {
      return { drawings: drawings.of(known(symbol)).map(describe) }
    },
    draw({ symbol, drawings: wanted }) {
      known(symbol)
      const before = drawings.of(symbol)
      if (!Array.isArray(wanted) || wanted.length < 1 || wanted.length > 100) throw invalid('pass 1 to 100 drawings')
      if (before.length + wanted.length > mostDrawings) throw new Refused('limitExceeded', `a symbol can have at most ${mostDrawings} drawings`)
      const added = wanted.map((d: Args): Drawing => {
        const { kind } = d
        if (!kinds.includes(kind)) throw invalid('unknown kind')
        if (hasText(kind) && !String(d.text ?? '').trim()) throw invalid('a text needs a text')
        return {
          id: mark + crypto.randomUUID(), kind, points: points(kind, d.points), locked: false,
          text: '', ...plainStyle, ...look(kind, d),
        }
      })
      drawings.commit(symbol, [...before, ...added])
      return { drawings: added.map(describe) }
    },
    change_drawing({ symbol, id, locked, hidden, ...change }) {
      const d = drawings.of(known(symbol)).find((x) => x.id === id)
      if (!d) throw missing('there is no drawing with this id, see list_drawings')
      drawings.change(symbol, id, {
        ...look(d.kind, change), ...(change.points !== undefined && { points: points(d.kind, change.points) }), ...(locked !== undefined && { locked }), ...(hidden !== undefined && { hidden: hidden === true }),
      })
      return { drawing: describe(drawings.of(symbol).find((x) => x.id === id)!) }
    },
    remove_drawings({ symbol, ids, by }) {
      const all = drawings.of(known(symbol))
      const unknown = (ids ?? []).filter((id: string) => !all.some((d) => d.id === id))
      if (unknown.length) throw missing(`there is no drawing ${unknown.join(', ')}, nothing was removed`)
      if (!ids && by !== 'ai' && by !== 'all') throw invalid('pass ids or by')
      const rest = all.filter((d) => (ids ? !ids.includes(d.id) : by === 'ai' && !isByAi(d)))
      if (rest.length < all.length) drawings.commit(symbol, rest)
      return { removed: all.length - rest.length, left: rest.length }
    },

    list_scripts() {
      const row = (supplied: boolean) => (s: { id: string; name: string }) => ({ id: s.id, name: s.name, supplied })
      return { scripts: [...ownLibrary.map((s) => ({ ...row(true)(s), builtIn: true })), ...library.map(row(true)), ...pine.snapshot().scripts.map(row(false))], templates: pine.snapshot().templates.map(template) }
    },
    get_script({ id }) {
      if (ownOf(id)) throw invalid('the program draws this indicator itself, it has no Pine source')
      const script = pine.find(id)
      if (!script) throw missing('there is no script with this id, see list_scripts')
      return { ...script, supplied: library.includes(script) }
    },
    async save_script({ id, name, source }) {
      const text = String(name).trim()
      if (!text || text.length > 80) throw invalid('the name must have 1 to 80 characters')
      if (!String(source).trim()) throw invalid('the source is empty')
      const { open, tester, scripts } = pine.snapshot()
      if (id === undefined) {
        pine.create(text, source)
        // What the user has in the editor stays there, with all they typed.
        if (open) pine.edit(open)
        else pine.closeEditor()
        if (tester) pine.openTester(tester)
        const made = pine.snapshot().scripts.at(-1)!
        return { id: made.id, name: made.name, usedBy: [] }
      }
      if (library.some((s) => s.id === id)) throw invalid('supplied scripts cannot be changed, save a new one without an id')
      if (!scripts.some((s) => s.id === id)) throw missing('there is no script with this id, see list_scripts')
      if (open === id) throw invalid('the user has this script open in the editor. Ask them to close it, or save a new one')
      unheld()
      pine.write(id, text, source)
      const uses = pine.snapshot().active.filter((a) => a.script === id && on.chart(a.chart))
      await Promise.all(uses.map((a) => computed(a.id)))
      return { id, name: text, usedBy: pine.snapshot().active.filter((a) => a.script === id).map(summary) }
    },
    delete_script({ id }) {
      const script = pine.snapshot().scripts.find((s) => s.id === id)
      if (!script) throw missing('there is no script of the user with this id, see list_scripts')
      if (pine.snapshot().open === id) throw invalid('the user has this script open in the editor. Ask them to close it')
      unheld()
      pine.delete(id)
      return { deleted: script }
    },

    save_template({ name, chart }) {
      const { id } = visible(chart)
      const text = String(name).trim()
      if (!text || text.length > 60) throw invalid('the name must have 1 to 60 characters')
      const made = pine.keepTemplate(text, id, analysis.of(id))
      if (!made) throw invalid('this chart has no indicators')
      return { template: template(made) }
    },
    async apply_template({ id, chart }) {
      const { spec } = viewOf(chart)
      if (!pine.snapshot().templates.some((x) => x.id === id)) throw missing('there is no template with this id, see list_scripts')
      unheld()
      const mine = () => pine.snapshot().active.filter((a) => a.chart === spec.id)
      const replaced = pine.snapshot().templates.find((x) => x.id === id)!.own ? analysis.of(spec.id).map((x) => ownSummary(spec.id, x)) : []
      const removed = mine().map((a) => ({ script: a.script, name: pine.nameOf(a), inputs: a.inputs, properties: a.properties }))
      useOn(pine, analysis, id, spec.id)
      await Promise.all(mine().map((a) => computed(a.id)))
      return { indicators: [...analysis.of(spec.id).map((x) => ownSummary(spec.id, x)), ...mine().map(summary)], removed: [...replaced, ...removed] }
    },
    delete_template({ id }) {
      const found = pine.snapshot().templates.find((x) => x.id === id)
      if (!found) throw missing('there is no template with this id, see list_scripts')
      pine.forgetTemplate(id)
      return { deleted: template(found) }
    },

    async add_indicator({ script, chart, inputs = {}, properties = {}, alerts = false }) {
      const { spec } = viewOf(chart)
      const own = ownOf(script)
      if (own) {
        unheld()
        const before = analysis.of(spec.id)
        if (before.some((x) => x.id === own)) throw invalid('this chart has it already, see change_indicator')
        analysis.add(spec.id, own)
        const id = `${script}@${spec.id}`
        try {
          configureOwn(id, inputs, properties, alerts)
        } catch (err) {
          analysis.remove(spec.id, own)
          throw err
        }
        return { indicator: changed(() => ownIndicator(id)) }
      }
      if (!pine.find(script)) throw missing('there is no script with this id, see list_scripts')
      unheld()
      pine.add(script, spec.id)
      const { id } = pine.snapshot().active.at(-1)!
      if (Object.keys(inputs).length + Object.keys(properties).length) {
        // The inputs are known only after a first look at the script.
        await until(() => pine.snapshot().prepared[id] !== undefined || pine.snapshot().status[id]?.kind === 'error')
        try {
          configure(id, inputs, properties)
        } catch (err) {
          pine.remove(id)
          throw err
        }
      }
      if (alerts) setAlerts(id, true)
      await computed(id)
      return { indicator: changed(() => indicator(id)) }
    },
    async change_indicator({ id, inputs = {}, properties = {}, visible, alerts }) {
      const found = ownAt(id)
      if (found) {
        unheld()
        configureOwn(id, inputs, properties, alerts)
        if (visible !== undefined) analysis.setVisible(found.chart, found.own.id, visible === true)
        return { indicator: changed(() => ownIndicator(id)) }
      }
      const a = activeScript(id)
      unheld()
      configure(id, inputs, properties)
      if (visible !== undefined && visible !== a.visible) pine.setVisible(id, visible)
      if (alerts !== undefined && alerts !== a.alerts) setAlerts(id, alerts)
      if (on.chart(a.chart)) await computed(id)
      return { indicator: changed(() => indicator(id)) }
    },
    remove_indicator({ id }) {
      const found = ownAt(id)
      if (found) {
        unheld()
        analysis.remove(found.chart, found.own.id)
        return { removed: ownWords.names[found.own.id] }
      }
      const a = activeScript(id)
      unheld()
      pine.remove(id)
      return { removed: pine.nameOf(a) }
    },
    async search_inputs({ id, inputs, goal, min_trades }) {
      const script = strategyOf(id)
      if (inputs) {
        const aim = aimOf(script, inputs, goal, min_trades)
        if (pine.snapshot().searches[id]?.busy()) throw invalid('a search for this strategy is still running')
        if (!pine.search(id, { ...aim, byAi: true })) throw invalid(noTest)
      }
      const search = pine.snapshot().searches[id]
      if (!search) throw missing('there was no search for this strategy yet, name inputs to start one')
      await until(() => !search.busy(), 30_000)
      const { phase, done, total, all, trials, current, split, error, setup } = search.state
      const plain = (x: (typeof trials)[number]) => ({ inputs: Object.fromEntries(setup.axes.map((a) => [a.key, x.inputs[a.key]])), summary: x.summary, later: x.later })
      return {
        symbol: search.market.symbol, phase, tried: done, total, combinations: all, splitAt: split, ...(error && { error }), ...replayed(),
        current: current && plain(current), best: trials.filter((x) => x.score !== null).slice(0, 10).map(plain),
      }
    },
    async walk_forward({ id, inputs, goal, min_trades, search_weeks = 12, test_weeks = 4 }) {
      const script = strategyOf(id)
      if (inputs) {
        const aim = aimOf(script, inputs, goal, min_trades)
        if (pine.snapshot().walks[id]?.busy()) throw invalid('a walk-forward test of this strategy is still running')
        if (!(search_weeks >= 1) || !(test_weeks >= 1)) throw invalid('search_weeks and test_weeks must be 1 or more')
        const walk = pine.walk(id, { ...aim, search: search_weeks, test: test_weeks, byAi: true })
        if (!walk) throw invalid(noTest)
        if (!walk.state.windows.length) throw invalid(`the test has candles of ${walk.weeks.toFixed(1)} weeks, one window needs ${search_weeks + test_weeks}: choose fewer weeks or a longer timeframe`)
      }
      const walk = pine.snapshot().walks[id]
      if (!walk) throw missing('there was no walk-forward test of this strategy yet, name inputs to start one')
      await until(() => !walk.busy(), 30_000)
      const { phase, done, total, windows, setup, error } = walk.state
      const { count, positive, together, drawdown, kept } = verdict(windows, setup)
      const percent = (x: number | null) => x && Number((x * 100).toPrecision(4))
      return {
        symbol: walk.market.symbol, phase, tried: done, total, searchWeeks: setup.search, testWeeks: setup.test, withSpread: walk.spread, ...(error && { error }), ...replayed(),
        testedWindows: count, windowsInProfit: positive, testProfitPercent: percent(together), testDrawdownPercent: percent(drawdown), keptPercent: percent(kept),
        fewWindows: count < fewWindows,
        windows: windows.map((x) => ({
          from: x.from, splitAt: x.split, to: x.to, inputs: x.inputs && Object.fromEntries(setup.axes.map((a) => [a.key, x.inputs![a.key]])),
          searchProfitPercent: percent(x.searched), testProfitPercent: percent(x.tested), testTrades: x.trades,
        })),
      }
    },
    async get_indicator({ id, trades = 20, at }) {
      if (ownAt(id)) return { indicator: ownIndicator(id) }
      const found = indicator(id, Math.min(200, trades))
      if (at === undefined) return { indicator: found }
      const inspected = await pine.inspect(id, at)
      if (!inspected) throw invalid('the script has not run yet, or it has a mistake that keeps it from starting')
      return { indicator: { ...found, inspected } }
    },
  }
}

const noTest = 'the test of this strategy has not worked yet, see get_indicator'
const searchGoals: Record<string, Goal> = { net_profit: 'netProfit', profit_factor: 'profitFactor', profit_per_drawdown: 'calm', sharpe: 'sharpe' }

function describeList(l: List, active: string) {
  const groups: { group: string | null; symbols: string[] }[] = [{ group: null, symbols: [] }]
  for (const i of l.items) {
    if (isGroup(i)) groups.push({ group: i.group, symbols: [] })
    else groups.at(-1)!.symbols.push(i.symbol)
  }
  return { id: l.id, name: l.name, shown: l.id === active, groups: groups.filter((g) => g.group !== null || g.symbols.length) }
}

const describe = (d: Drawing) => ({ ...d, by: isByAi(d) ? 'ai' : 'user' })

function points(kind: Kind, value: unknown): Drawing['points'] {
  const count = pointsOf[kind]
  if (!Array.isArray(value) || !takesPoints(kind, value.length)) throw invalid(count ? `${kind} needs ${count} point${count > 1 ? 's' : ''}` : `${kind} needs 2 to 1000 points`)
  return value.map(({ time, price }) => {
    // Seconds instead of milliseconds would end up in January 1970.
    if (!Number.isFinite(time) || !Number.isFinite(price) || time < 1e11) throw invalid('each point needs a time in Unix milliseconds and a price')
    return { time, price }
  })
}

/** The given parts of the look of a drawing. */
function look(kind: Kind, { text, color, width, dash }: Args): Partial<Drawing> {
  if (color !== undefined && !/^#[0-9a-f]{6}$/i.test(color)) throw invalid('color must be like #4c8dff')
  if (width !== undefined && !(Number.isInteger(width) && width >= 1 && width <= 6)) throw invalid('width must be 1 to 6')
  if (dash !== undefined && !['solid', 'dashed', 'dotted'].includes(dash)) throw invalid('unknown dash')
  if (text !== undefined && !hasText(kind)) throw invalid('only the kinds "text" and "callout" have a text')
  if (text !== undefined && (!text.trim() || text.length > mostText)) throw invalid(`a text has 1 to ${mostText} characters`)
  return { ...(text !== undefined && { text }), ...(color !== undefined && { color }), ...(width !== undefined && { width }), ...(dash !== undefined && { dash }) }
}

const kindOf: Record<InputSpec['type'], 'number' | 'boolean' | 'string'> = {
  int: 'number', float: 'number', price: 'number', time: 'number', bool: 'boolean', string: 'string', source: 'string', color: 'string',
  session: 'string', timeframe: 'string', symbol: 'string', text_area: 'string',
}

function check(spec: InputSpec, value: unknown, symbols: Map<string, SymbolInfo>) {
  // A choice can be between numbers, whatever the type is called.
  const wanted = spec.options ? typeof spec.defval : kindOf[spec.type]
  if (typeof value !== wanted) throw invalid(`${spec.key} must be a ${wanted}`)
  if (typeof value === 'number') {
    if (!Number.isFinite(value) || (spec.type === 'int' && !Number.isInteger(value))) throw invalid(`${spec.key} must be a whole number`)
    if ((spec.min !== undefined && value < spec.min) || (spec.max !== undefined && value > spec.max)) {
      throw invalid(`${spec.key} must be ${spec.min ?? 'any'} to ${spec.max ?? 'any'}`)
    }
  }
  if (spec.options && !spec.options.includes(String(value))) throw invalid(`${spec.key} must be one of ${spec.options.join(', ')}`)
  if (spec.type === 'symbol' && value !== '' && !symbols.has(String(value))) throw missing(`there is no symbol ${JSON.stringify(value)}`)
}

const lastValues = 10
const lastObjects = 20

/** What an indicator shows, as numbers with times instead of positions. */
export function readContent(content: StudyContent, bars: View['bars']) {
  const first = bars.find(content.start)
  const at = (bar: number) => (first + bar >= 0 && first + bar < bars.length ? bars.time(first + bar) : null)
  const time = (x: number, counts: boolean) => (counts ? at(x) : x)
  const last = <T,>(all: T[] | undefined) => (all ?? []).slice(-lastObjects)
  const plots = (content.plots ?? []).map((p) => {
    if (p.kind === 'shape') {
      return { title: p.title, marks: p.marks.slice(-lastValues).map((m) => ({ time: at(m.bar), ...(p.location === 'price' && { price: m.price }), text: p.text || undefined })) }
    }
    const series = 'values' in p ? p.values : p.close
    const from = Math.max(0, series.length - lastValues)
    // NaN is a gap, too, and JSON has none.
    return { title: p.title, values: Array.from({ length: series.length - from }, (_, i) => ({ time: at(from + i), value: Number.isFinite(series[from + i]) ? series[from + i] : null })) }
  })
  return {
    plots,
    levels: (content.levels ?? []).map(({ title, price }) => ({ title, price })),
    labels: last(content.labels).map((l) => ({ time: time(l.x, l.bars), price: l.yloc === 'price' ? l.y : null, text: l.text })),
    lines: last(content.lines).map((l) => ({ from: { time: time(l.x1, l.bars), price: l.y1 }, to: { time: time(l.x2, l.bars), price: l.y2 } })),
    boxes: last(content.boxes).map((b) => ({ from: time(b.left, b.bars), to: time(b.right, b.bars), top: b.top, bottom: b.bottom, text: b.text || undefined })),
    ...(content.heat && { orderBook: { state: content.heat.state, since: content.heat.since, ...(content.heat.names && { walls: content.heat.names.map((n) => ({ price: n.price, text: n.text })) }) } }),
    tables: (content.tables ?? []).map((x) => Array.from({ length: x.rows }, (_, r) => x.cells.slice(r * x.columns, (r + 1) * x.columns).map((c) => c.text))),
  }
}
