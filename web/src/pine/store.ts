import { useSyncExternalStore } from 'react'
import { type Own, readOwn } from '../analysis/own'
import type { Chart } from '../chart/api'
import type { Frame } from '../core/frames'
import type { Kind, Ways } from '../notify/settings'
import type { Fired } from './alerts'
import type { PineClient } from './client'
import { forCopy, library, template, type Script, withTitles } from './library'
import type { Inspected, Name, Prepared, Tested, Value } from './protocol'
import type { Terms } from './properties'
import { Search, type Setup } from './search'
import { Session } from './session'
import { Walk, type WalkSetup } from './walk'

/** A script on a chart. */
export interface Active {
  id: string
  chart: string
  script: string
  inputs: Record<string, Value>
  /** A strategy's changed properties. */
  properties: Record<string, Value>
  visible: boolean
  /** Tells the user about its alerts and a strategy's trades. */
  alerts: boolean
}
export type Status = { kind: 'computing' | 'ready' } | { kind: 'error'; message: string; /** 0: unknown. */ line: number }
export interface Test { symbol: string; timeframe: string; tested: Tested; times: Float64Array; /** Units in a lot, if the sizes are in lots. */ lot: number | null; spread: number }
export interface Notice {
  id: number
  from: string
  at: number
  time: number
  symbol: string
  text: string
  /** Instead of `from`, for what is not from a script. */
  detail?: string
  /** Where to look at it. */
  timeframe?: Frame
  /** Missing: an alarm. */
  about?: Kind
  /** How this one is told, if not like the others of its kind. */
  by?: Partial<Ways>
  /** What a voice says instead of `text`. */
  spoken?: string
  /** What the user wrote to it. */
  note?: string
  /** The alarm that told it. */
  alarm?: string
}

/** Indicators with their settings, to put on any chart. */
export interface Template {
  id: string
  name: string
  items: Pick<Active, 'script' | 'inputs' | 'properties' | 'visible'>[]
  /** The program's own indicators. Those from before they could be kept have none. */
  own?: Own[]
}

interface Saved { version: 1; scripts: Script[]; active: Active[]; templates: Template[]; favorites: string[] }

export interface View {
  scripts: Script[]
  templates: Template[]
  /** What the user marked in the library, by its id there. */
  favorites: string[]
  active: Active[]
  status: Record<string, Status>
  /** What the engine found in each script. */
  prepared: Record<string, Prepared>
  tests: Record<string, Test>
  /** The script in the editor. */
  open: string | null
  /** The active script in the settings window. */
  settings: string | null
  /** The strategy that was last chosen for the strategy tester. */
  tester: string | null
  /** The last alerts, newest first, and how many of them are still on screen. */
  notices: Notice[]
  shown: number[]
  /** The last change could not be stored. */
  unsaved: boolean
  /** The last search for better settings of each strategy. */
  searches: Record<string, Search>
  /** The last walk-forward test of each strategy. */
  walks: Record<string, Walk>
  /** What each script wrote with `log.*`, newest last. */
  logs: Record<string, string[]>
}

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const values = (x: unknown) => (isRecord(x) ? (x as Record<string, Value>) : {})

/** Takes what it understands: the file may come from another version. Scripts of charts that are gone go too. */
export function readSaved(value: unknown, charts: string[]): Saved {
  const empty: Saved = { version: 1, scripts: [], active: [], templates: [], favorites: [] }
  if (!isRecord(value) || value.version !== 1) return empty
  const scripts = (Array.isArray(value.scripts) ? value.scripts : []).filter(
    (s): s is Script => isRecord(s) && typeof s.id === 'string' && typeof s.name === 'string' && typeof s.source === 'string',
  )
  const known = new Set([...library, ...scripts].map((s) => s.id))
  const active = (Array.isArray(value.active) ? value.active : [])
    .filter((a): a is Active => isRecord(a) && typeof a.id === 'string' && typeof a.chart === 'string' && charts.includes(a.chart) && typeof a.script === 'string' && known.has(a.script))
    .map((a) => ({
      id: a.id, chart: a.chart, script: a.script, inputs: values(a.inputs), properties: values(a.properties), visible: a.visible !== false, alerts: a.alerts === true,
    }))
  const templates = (Array.isArray(value.templates) ? value.templates : []).flatMap((x): Template[] => {
    if (!isRecord(x) || typeof x.id !== 'string' || typeof x.name !== 'string' || !Array.isArray(x.items)) return []
    const items = x.items.filter((i) => isRecord(i) && typeof i.script === 'string')
      .map((i) => ({ script: i.script as string, inputs: values(i.inputs), properties: values(i.properties), visible: i.visible !== false }))
    const own = readOwn(x.own)
    return [{ id: x.id, name: x.name, items, ...(own && { own }) }]
  })
  const favorites = [...new Set((Array.isArray(value.favorites) ? value.favorites : []).filter((x) => typeof x === 'string'))]
  return { version: 1, scripts, active, templates, favorites }
}

const without = <T,>(all: Record<string, T>, id: string): Record<string, T> => Object.fromEntries(Object.entries(all).filter(([k]) => k !== id))
/** A script that reports more often than this is broken. */
const mostAlerts = { count: 15, ms: 180_000 }

export interface Tools {
  client: PineClient
  /** The server's clock in Unix milliseconds. */
  now: () => number
  /** The moment the charts show if that is not now. Then no script reports anything. */
  past?: () => number | null
  save: (value: unknown) => Promise<void>
  /** null while the broker's terms are not known. */
  terms?: (symbol: string) => Terms | null
  /** Workers for a search, apart from the one of the charts. */
  searchers?: () => PineClient[]
  /** Tells the user about an alert, also while the window is in the background. */
  ring: (notice: Notice) => void
  /** Whether it comes up on the screen. The list of what was told has it anyway. */
  shows?: (notice: Notice) => boolean
  describe: (fired: Fired, digits: number) => string
  tooMany: string
}

/** The user's scripts, which of them are on which chart, and what they report. */
export class PineStore {
  private view: View
  private listeners = new Set<() => void>()
  private charts = new Map<string, Chart>()
  private sessions = new Map<string, Session>()
  private timer: ReturnType<typeof setTimeout> | undefined
  private nextNotice = 1
  private times = new Map<string, number[]>()
  /** Just added: its test opens by itself. */
  private fresh: string | null = null

  /** For scripts that run without a chart. */
  readonly engine: Pick<Tools, 'client' | 'now' | 'searchers'>

  constructor(saved: unknown, charts: string[], private tools: Tools) {
    this.engine = tools
    const { scripts, active, templates, favorites } = readSaved(saved, charts)
    this.view = {
      scripts, active, templates, favorites, status: {}, prepared: {}, tests: {}, open: null, settings: null, tester: null, notices: [], shown: [], unsaved: false, searches: {}, walks: {}, logs: {},
    }
  }

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  snapshot = () => this.view

  /** Stores at once what still waits. */
  flush = () => {
    if (this.timer !== undefined) this.store()
  }

  find = (id: string) => [...library, ...this.view.scripts].find((s) => s.id === id)
  nameOf = (a: Active | undefined) => (a && this.find(a.script)?.name) ?? ''

  /** A chart opened, or closed with null. Its scripts wait until it opens again. */
  attach = (chart: Chart | null, id: string) => {
    const own = this.view.active.filter((a) => a.chart === id)
    for (const a of own) {
      this.sessions.get(a.id)?.stop()
      this.sessions.delete(a.id)
    }
    if (chart) {
      this.charts.set(id, chart)
      return own.forEach((a) => this.mount(a))
    }
    this.charts.delete(id)
    const gone = new Set(own.map((a) => a.id))
    const { tests, settings, tester } = this.view
    this.publish({
      tests: Object.fromEntries(Object.entries(tests).filter(([k]) => !gone.has(k))),
      settings: settings && gone.has(settings) ? null : settings, tester: tester && gone.has(tester) ? null : tester,
    })
  }

  add(script: string, chart: string) {
    const active: Active = { id: crypto.randomUUID(), chart, script, inputs: {}, properties: {}, visible: true, alerts: false }
    this.fresh = active.id
    this.update({ active: [...this.view.active, active] })
    this.mount(active)
  }

  remove(id: string) {
    if (!this.view.active.some((a) => a.id === id)) return
    const { status, prepared, tests, settings, tester } = this.view
    this.update({
      active: this.view.active.filter((a) => a.id !== id),
      status: without(status, id), prepared: without(prepared, id), tests: without(tests, id),
      settings: settings === id ? null : settings, tester: tester === id ? null : tester,
    })
    this.sessions.get(id)?.stop()
    this.sessions.delete(id)
    this.view.searches[id]?.stop()
    this.view.walks[id]?.stop()
    this.publish({ searches: without(this.view.searches, id), walks: without(this.view.walks, id), logs: without(this.view.logs, id) })
    this.times.delete(id)
  }

  /** Marks something of the library, or takes the mark away. */
  mark(id: string, on: boolean) {
    const rest = this.view.favorites.filter((x) => x !== id)
    this.update({ favorites: on ? [...rest, id] : rest })
  }

  /** Keeps the scripts of a chart and `own` indicators of the program under a name. An equal name is replaced. Returns nothing if there are none. */
  keepTemplate(name: string, chart: string, own: Own[] = []): Template | null {
    const items = this.view.active.filter((a) => a.chart === chart).map(({ script, inputs, properties, visible }) => ({ script, inputs, properties, visible }))
    if (!items.length && !own.length) return null
    const old = this.view.templates.find((x) => x.name.toLowerCase() === name.toLowerCase())
    const template = { id: old?.id ?? crypto.randomUUID(), name, items, own }
    this.update({ templates: old ? this.view.templates.map((x) => (x === old ? template : x)) : [...this.view.templates, template] })
    return template
  }

  /** Keeps a template that others shared, instead of the one with this id. A name that is taken gets a number. */
  shareTemplate(name: string, content: Required<Pick<Template, 'items' | 'own'>>, replaced?: string): string {
    const old = this.view.templates.find((x) => x.id === replaced)
    const taken = new Set(this.view.templates.filter((x) => x !== old).map((x) => x.name.toLowerCase()))
    let free = old?.name ?? name
    for (let n = 2; taken.has(free.toLowerCase()); n++) free = `${name} ${n}`
    const template = { ...content, id: old?.id ?? crypto.randomUUID(), name: free }
    this.update({ templates: old ? this.view.templates.map((x) => (x === old ? template : x)) : [...this.view.templates, template] })
    return template.id
  }

  /** Puts its scripts on the chart instead of those that are there, see `useOn` for the rest. Those that are gone are left out. */
  applyTemplate(id: string, chart: string) {
    const template = this.view.templates.find((x) => x.id === id)
    if (!template) return
    this.view.active.filter((a) => a.chart === chart).forEach((a) => this.remove(a.id))
    const added = template.items.filter((i) => this.find(i.script)).map((i): Active => ({ ...i, id: crypto.randomUUID(), chart, alerts: false }))
    this.update({ active: [...this.view.active, ...added] })
    added.forEach((a) => this.mount(a))
  }

  forgetTemplate(id: string) {
    this.update({ templates: this.view.templates.filter((x) => x.id !== id) })
  }

  /** Opens a script in the editor. A supplied one opens as the user's own copy. */
  edit(id: string) {
    const found = this.find(id)
    if (!found) return
    if (this.view.scripts.includes(found)) return this.update({ open: id })
    this.create(found.name, forCopy(found))
  }

  create(name: string, source = template) {
    this.update({ open: this.keep(name, source) })
  }

  /** Puts a script with the user's own ones. Returns its id. */
  keep(name: string, source: string): string {
    const script: Script = { id: crypto.randomUUID(), name: this.freeName(name), source }
    this.update({ scripts: [...this.view.scripts, script] })
    return script.id
  }

  closeEditor = () => this.update({ open: null })
  openSettings = (id: string | null) => this.update({ settings: id })
  openTester = (id: string | null) => this.update({ tester: id })
  dismiss = (id: number) => this.publish({ shown: this.view.shown.filter((x) => x !== id) })

  /** Stores the script and runs it wherever it is on the chart. */
  write(id: string, name: string, source: string) {
    this.update({ scripts: this.view.scripts.map((s) => (s.id === id ? { ...s, name, source } : s)) })
    for (const a of this.view.active.filter((x) => x.script === id)) {
      this.report(a.id, { kind: 'computing' })
      this.sessions.get(a.id)?.update({ source })
    }
  }

  delete(id: string) {
    for (const a of this.view.active.filter((x) => x.script === id)) this.remove(a.id)
    this.update({ scripts: this.view.scripts.filter((s) => s.id !== id), favorites: this.view.favorites.filter((x) => x !== id), open: this.view.open === id ? null : this.view.open })
  }

  configure(id: string, inputs: Record<string, Value>, properties: Record<string, Value>) {
    this.change(id, { inputs, properties })
  }

  setVisible(id: string, visible: boolean) {
    this.change(id, { visible })
  }

  setAlerts(id: string, alerts: boolean) {
    this.times.delete(id)
    this.change(id, { alerts })
  }

  /** The broker's terms for the symbol a script runs on. */
  termsOf(id: string): Terms | null {
    const symbol = this.symbolOf(id)
    return (symbol && this.tools.terms?.(symbol)) || null
  }

  symbolOf = (id: string) => this.charts.get(this.view.active.find((a) => a.id === id)?.chart ?? '')?.market.symbol ?? null

  /** Tries other inputs for a strategy. null: its test has not worked yet. */
  search(id: string, setup: Setup): Search | null {
    const run = this.sessions.get(id)?.last?.()
    if (!run || !this.tools.searchers) return null
    this.view.searches[id]?.stop()
    const search = new Search(run, setup, this.tools.searchers())
    this.publish({ searches: { ...this.view.searches, [id]: search } })
    void search.start()
    return search
  }

  /** Searches and tests in turns, window after window. null: its test has not worked yet. */
  walk(id: string, setup: WalkSetup): Walk | null {
    const run = this.sessions.get(id)?.last?.()
    if (!run || !this.tools.searchers) return null
    this.view.walks[id]?.stop()
    const walk = new Walk(run, setup, this.tools.searchers())
    this.publish({ walks: { ...this.view.walks, [id]: walk } })
    void walk.start()
    return walk
  }

  /** What the variables of a script held at a candle, null: at the newest one. */
  inspect = (id: string, time: number | null): Promise<Inspected | null> => this.sessions.get(id)?.inspect(time) ?? Promise.resolve(null)

  /** Tells the time of the candle under the pointer. Outside the last one stays. */
  onHover = (chart: string, fn: (time: number) => void): (() => void) =>
    this.charts.get(chart)?.on('hover', (at) => at && fn(at.time)) ?? (() => {})

  /** The candle `by` further than the one of `time`. */
  timeBeside(chart: string, time: number, by: number): number {
    const bars = this.charts.get(chart)?.bars
    if (!bars?.length) return time
    return bars.time(Math.min(bars.length - 1, Math.max(0, bars.find(time) + by)))
  }

  private known: Promise<Name[]> | null = null
  /** All names the engine knows, for the editor. */
  names(): Promise<Name[]> {
    this.known ??= this.tools.client.request({ kind: 'names' }).then((x) => (x.kind === 'names' ? x.names : []), () => {
      this.known = null
      return []
    })
    return this.known
  }

  private freeName(name: string): string {
    const taken = new Set([...library, ...this.view.scripts].map((s) => s.name))
    for (let n = 1; ; n++) {
      const candidate = n === 1 ? name : `${name} ${n}`
      if (!taken.has(candidate)) return candidate
    }
  }

  private mount(a: Active) {
    const script = this.find(a.script)
    const chart = this.charts.get(a.chart)
    if (!chart || !script) return
    this.report(a.id, { kind: 'computing' })
    this.sessions.set(a.id, new Session(
      a.id, this.tools.client, () => this.tools.past?.() ?? this.tools.now(), chart,
      { source: script.source, inputs: a.inputs, properties: a.properties, hidden: !a.visible },
      {
        prepared: (prepared) => {
          this.publish({ prepared: { ...this.view.prepared, [a.id]: { ...prepared, inputs: withTitles(a.script, prepared.inputs) } } })
          if (!this.view.active.find((x) => x.id === a.id)?.visible) this.report(a.id, { kind: 'ready' })
          if (!prepared.strategy) this.publish({ tests: without(this.view.tests, a.id), tester: this.view.tester === a.id ? null : this.view.tester })
        },
        result: ({ tested, logs }, times) => {
          const { symbol, timeframe } = chart.market
          const own = this.view.active.find((x) => x.id === a.id)?.properties ?? {}
          const lot = own.default_qty_type === 'lots' ? (this.tools.terms?.(symbol)?.contractSize ?? null) : null
          const opens = tested && this.fresh === a.id
          if (this.fresh === a.id) this.fresh = null
          this.publish({
            status: this.view.status[a.id]?.kind === 'ready' ? this.view.status : { ...this.view.status, [a.id]: { kind: 'ready' } },
            tests: tested ? { ...this.view.tests, [a.id]: { symbol, timeframe, tested, times, lot, spread: Number(own.spread) || 0 } } : this.view.tests,
            tester: opens ? a.id : this.view.tester,
            logs: { ...this.view.logs, [a.id]: logs },
          })
        },
        error: (message, line) => this.report(a.id, { kind: 'error', message, line }),
        alerts: (fired) => this.tell(a.id, fired),
        settings: () => this.openSettings(a.id),
        visible: (visible) => {
          if (this.view.active.find((x) => x.id === a.id)?.visible !== visible) this.change(a.id, { visible })
        },
        removed: () => this.remove(a.id),
      },
      (symbol) => this.tools.terms?.(symbol) ?? null,
    ))
  }

  private tell(id: string, fired: Fired[]) {
    const active = this.view.active.find((a) => a.id === id)
    const market = active && this.charts.get(active.chart)?.market
    if (!active?.alerts || !market || (this.tools.past?.() ?? null) !== null) return
    const at = Date.now()
    const recent = (this.times.get(id) ?? []).filter((x) => x > at - mostAlerts.ms)
    const room = mostAlerts.count - recent.length
    const texts = fired.slice(0, room).map((f) => this.tools.describe(f, market.digits))
    if (fired.length > room) {
      texts.push(this.tools.tooMany)
      this.setAlerts(id, false)
    } else this.times.set(id, [...recent, ...fired.map(() => at)])
    const news = texts.map((text, i): Notice => ({
      id: this.nextNotice++, from: this.nameOf(active), at, time: (fired[i] ?? fired[fired.length - 1]!).time, symbol: market.symbol, text, timeframe: market.timeframe,
    }))
    this.show(news)
  }

  /** Tells of an alarm that no script made. */
  announce(notice: Omit<Notice, 'id' | 'at' | 'time'>) {
    this.show([{ ...notice, id: this.nextNotice++, at: Date.now(), time: this.tools.now() }])
  }

  private show(news: Notice[]) {
    this.publish({
      notices: [...news.toReversed(), ...this.view.notices].slice(0, 50),
      shown: [...news.filter((n) => this.tools.shows?.(n) ?? true).map((n) => n.id), ...this.view.shown].slice(0, 4),
    })
    news.forEach(this.tools.ring)
  }

  private change(id: string, part: Partial<Active>) {
    if (!this.view.active.some((a) => a.id === id)) return
    this.update({ active: this.view.active.map((a) => (a.id === id ? { ...a, ...part } : a)) })
    const { inputs, properties, visible } = part
    if (inputs || properties || visible !== undefined) {
      if (visible !== false) this.report(id, { kind: 'computing' })
      this.sessions.get(id)?.update({ ...(inputs && { inputs }), ...(properties && { properties }), ...(visible !== undefined && { hidden: !visible }) })
    }
  }

  private report(id: string, status: Status) {
    this.publish({ status: { ...this.view.status, [id]: status } })
  }

  private publish(part: Partial<View>) {
    this.view = { ...this.view, ...part }
    this.listeners.forEach((f) => f())
  }

  private update(part: Partial<View>) {
    this.publish(part)
    if (!part.scripts && !part.active && !part.templates && !part.favorites) return
    clearTimeout(this.timer)
    this.timer = setTimeout(() => this.store(), 500)
  }

  private store() {
    clearTimeout(this.timer)
    this.timer = undefined
    const { scripts, active, templates, favorites } = this.view
    this.tools.save({ version: 1, scripts, active, templates, favorites } satisfies Saved).then(
      () => this.publish({ unsaved: false }),
      () => this.publish({ unsaved: true }),
    )
  }
}

export const usePine = (store: PineStore): View => useSyncExternalStore(store.subscribe, store.snapshot)
