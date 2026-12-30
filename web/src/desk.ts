import { useSyncExternalStore } from 'react'
import { type Alarm, readAlarms } from './alarms/store'
import { api } from './api'
import { mostCompared } from './chart/compare'
import { DrawingStore } from './chart/drawings'
import { type Look, plainLook, readLook } from './chart/look'
import { Tools } from './chart/tools'
import { readZone, type Zone } from './chart/zone'
import { type Frame, isOwn, readFrame } from './core/frames'
import { timeframes } from './feed'
import { type Notify, readNotify } from './notify/settings'
import { type Installed, type Placed, readInstalled, readPlaced } from './plugins/placed'
import { readShortcuts, type Shortcuts } from './quick/keys'
import { readTemplates, type Template } from './trading/templates'
import { type News, readNews } from './calendar/news'
import { readScreen, type Screen } from './screener/filter'

/** The columns and pages around the charts. */
export const sides = ['watchlist', 'screener', 'trade', 'alarms', 'calendar'] as const
export type Side = (typeof sides)[number]
export const pages = ['positions', 'orders', 'closed', 'tester', 'editor', 'journal'] as const
export type Page = (typeof pages)[number]

export interface Panels {
  /** What the column on the right shows if the analysis does not take it, see `analysis/store.ts`. */
  side: Side | null
  page: Page
  /** Whether the area below the charts is open. null: as long as something is there. */
  open: boolean | null
}

/** How orders are planned. */
export interface Planning {
  /** The lots follow the risk that the analysis settings hold. */
  byRisk: boolean
  /** Sell and buy above the charts. */
  quick: boolean
  /** Marks what was traded in the charts. */
  trades: boolean
  /** The ladder of prices instead of the form. */
  ladder: boolean
  /** Orders from the ladder get a stop loss and a take profit. */
  attach: boolean
  /** How far away, as differences in price. Only for symbols where the user said so. */
  stops: Record<string, { sl: number | null; tp: number | null }>
}

/** What all charts show around the candles. */
export interface Times {
  /** The clock of the time axis. */
  zone: Zone
  /** How long the newest candle goes on. */
  countdown: boolean
  /** Timeframes that the user added to those of the server. */
  frames: Frame[]
}

/** How the charts share the window, as CSS grid areas. */
export const grids = {
  '1': ['a'],
  '2h': ['a b'],
  '2v': ['a', 'b'],
  '3': ['a a b', 'a a c'],
  '4': ['a b', 'c d'],
  '6': ['a b c', 'd e f'],
  '8': ['a b c d', 'e f g h'],
} as const
export type Grid = keyof typeof grids
export const cellsOf = (grid: Grid): string[] => [...new Set(grids[grid].join(' ').split(' '))]

export interface Spec {
  id: string
  symbol: string
  timeframe: Frame
  /** Missing: plain candles. */
  look?: Look
  /** Other symbols that this chart shows as lines. */
  compare?: string[]
  /** Missing: in the window of the program. */
  window?: string
}
export const comparedOf = (spec: Spec): string[] => spec.compare ?? none
const none: string[] = []
export const lookOf = (spec: Spec): Look => spec.look ?? plainLook

export interface Links { symbol: boolean; timeframe: boolean; crosshair: boolean }

/** Where a window was, on all screens together. */
export interface Bounds { left: number; top: number; width: number; height: number }
/** One with charts only, for another screen. */
export interface Extra { id: string; grid: Grid; bounds?: Bounds }
export const mostWindows = 4

/**
 * Which charts are open. Those beyond the grid wait until it grows again. The
 * charts of the program's own window come first, there is always one.
 */
export interface Scene { grid: Grid; charts: Spec[]; links: Links; windows?: Extra[] }
export const windowsOf = (scene: Scene): Extra[] => scene.windows ?? noWindows
const noWindows: Extra[] = []

/** The charts in sight, in the program's own window or in another one. */
export const chartsIn = (scene: Scene, window?: Extra): Spec[] =>
  scene.charts.filter((c) => c.window === window?.id).slice(0, cellsOf((window ?? scene).grid).length)
export const shownOf = (scene: Scene): Spec[] => [undefined, ...windowsOf(scene)].flatMap((w) => chartsIn(scene, w))

export interface Layout { id: string; name: string; scene: Scene }

export interface Desk {
  scene: Scene
  /** The chart that the buttons and the watchlist act on. */
  active: string
  /** The one of the program's own window that was in use last. */
  home: string
  layouts: Layout[]
  panels: Panels
  planning: Planning
  times: Times
  /** Checked by `alarms/store.ts`. */
  alarms: Alarm[]
  /** Plugins in the charts, see `plugins/store.ts`. */
  placed: Placed[]
  /** What came from the marketplace. */
  installed: Installed
  /** What the user changed, see `quick/keys.ts`. */
  shortcuts: Shortcuts
  /** The user read what can go wrong. */
  warned: boolean
  /** What tells the user something, and how. */
  notify: Notify
  /** What the screener looks for. */
  screen: Screen
  /** How the economic calendar shows. */
  news: News
  /** Checked by `practice/venue.ts`. */
  paper: unknown
  /** For orders. null: those that everybody began with before the program began empty. */
  templates: Template[] | null
  /** Began with an empty program, see `bare.ts`. */
  bare: boolean
  /** The last change could not be stored. */
  unsaved: boolean
}

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
export const mostFrames = 12
const newId = () => crypto.randomUUID()

const readCompared = (list: unknown[]) => [...new Set(list.filter((x) => typeof x === 'string' && x !== ''))].slice(0, mostCompared) as string[]

/** Takes what it understands, null if that is not enough. */
export function readScene(value: unknown): Scene | null {
  if (!isRecord(value) || !Array.isArray(value.charts)) return null
  const seen = new Set<string>()
  const gridOf = (grid: unknown): Grid => (typeof grid === 'string' && Object.hasOwn(grids, grid) ? (grid as Grid) : '1')
  const windows = (Array.isArray(value.windows) ? value.windows : []).flatMap((w): Extra[] => {
    if (!isRecord(w) || typeof w.id !== 'string' || seen.has(w.id)) return []
    seen.add(w.id)
    const bounds = readBounds(w.bounds)
    return [{ id: w.id, grid: gridOf(w.grid), ...(bounds && { bounds }) }]
  }).slice(0, mostWindows)
  const all = value.charts.flatMap((c): Spec[] => {
    if (!isRecord(c) || typeof c.id !== 'string' || typeof c.symbol !== 'string' || !c.symbol || seen.has(c.id)) return []
    const tf = readFrame(c.timeframe)
    if (!tf) return []
    seen.add(c.id)
    return [{ id: c.id, symbol: c.symbol, timeframe: tf, ...(isRecord(c.look) && { look: readLook(c.look) }), ...(Array.isArray(c.compare) && { compare: readCompared(c.compare) }), ...(typeof c.window === 'string' && { window: c.window }) }]
  })
  const charts = [undefined, ...windows].flatMap((w) => all.filter((c) => c.window === w?.id).slice(0, 8))
  if (!charts[0] || charts[0].window) return null
  const links = isRecord(value.links) ? value.links : {}
  return filled({
    grid: gridOf(value.grid),
    charts,
    ...(windows.length > 0 && { windows }),
    links: { symbol: links.symbol === true, timeframe: links.timeframe === true, crosshair: links.crosshair !== false },
  })
}

function readBounds(value: unknown): Bounds | null {
  if (!isRecord(value)) return null
  const [left, top, width, height] = [value.left, value.top, value.width, value.height].map((x) => (Number.isFinite(x) ? Math.round(x as number) : NaN)) as [number, number, number, number]
  return [left, top].some(Number.isNaN) || !(width >= 300 && height >= 200) ? null : { left, top, width, height }
}

/** Takes what it understands, the standard for everything else. */
export function readPanels(value: unknown): Panels {
  const saved = isRecord(value) ? value : {}
  return {
    side: saved.side === null ? null : (sides.find((s) => s === saved.side) ?? 'watchlist'),
    page: pages.find((p) => p === saved.page) ?? 'positions',
    open: typeof saved.open === 'boolean' ? saved.open : null,
  }
}

export function readPlanning(value: unknown): Planning {
  const saved = isRecord(value) ? value : {}
  const far = (x: unknown) => (typeof x === 'number' && Number.isFinite(x) && x > 0 ? x : null)
  const stops = Object.entries(isRecord(saved.stops) ? saved.stops : {}).flatMap(([symbol, x]) => {
    const [sl, tp] = isRecord(x) ? [far(x.sl), far(x.tp)] : [null, null]
    return sl === null && tp === null ? [] : [[symbol, { sl, tp }] as const]
  })
  return {
    byRisk: saved.byRisk === true, quick: saved.quick !== false, trades: saved.trades === true, ladder: saved.ladder === true, attach: saved.attach !== false,
    stops: Object.fromEntries(stops),
  }
}

export function readTimes(value: unknown): Times {
  const saved = isRecord(value) ? value : {}
  const frames = (Array.isArray(saved.frames) ? saved.frames : []).flatMap((x) => readFrame(x) ?? [])
  return { zone: readZone(saved.zone), countdown: saved.countdown !== false, frames: [...new Set(frames)].filter(isOwn).slice(0, mostFrames) }
}

/** Adds charts until every cell has one. */
function filled(scene: Scene): Scene {
  const charts = [undefined, ...windowsOf(scene)].flatMap((w) => {
    const own = scene.charts.filter((c) => c.window === w?.id)
    const { window: _, ...last } = own[own.length - 1] ?? scene.charts[0]!
    while (own.length < cellsOf((w ?? scene).grid).length) own.push({ ...last, id: newId(), ...(w && { window: w.id }) })
    return own
  })
  return { ...scene, charts }
}

/** The open charts, saved layouts and drawings. Lives as long as the page. */
export class DeskStore {
  private desk: Desk
  private listeners = new Set<() => void>()
  private timer: ReturnType<typeof setTimeout> | undefined
  readonly tools: Tools

  constructor(saved: unknown, first: Omit<Spec, 'id'>, private store: (value: unknown) => Promise<void>, private delay = 1000, bare = false) {
    const value = isRecord(saved) && saved.version === 1 ? saved : {}
    // The same id each time: scripts belong to a chart, and this one isn't stored before its first change.
    const scene = readScene(value.scene) ?? {
      grid: '1' as const, charts: [{ id: 'first', ...first }], links: { symbol: false, timeframe: false, crosshair: true },
    }
    const layouts = (Array.isArray(value.layouts) ? value.layouts : []).flatMap((l): Layout[] => {
      const own = isRecord(l) ? readScene(l.scene) : null
      return own && isRecord(l) && typeof l.id === 'string' && typeof l.name === 'string' ? [{ id: l.id, name: l.name, scene: own }] : []
    })
    this.desk = {
      scene, active: scene.charts[0]!.id, home: scene.charts[0]!.id, layouts, panels: readPanels(value.panels), planning: readPlanning(value.planning), times: readTimes(value.times),
      alarms: readAlarms(value.alarms, timeframes.map((x) => x.name)), notify: readNotify(value.notify), placed: readPlaced(value.placed), installed: readInstalled(value.installed), shortcuts: readShortcuts(value.shortcuts), warned: value.warned === true, screen: readScreen(value.screen), news: readNews(value.news, bare), paper: value.paper,
      templates: readTemplates(value.templates) ?? (bare ? [] : null), bare, unsaved: false,
    }
    this.tools = new Tools(new DrawingStore(value.drawings, () => this.save()))
    // Nothing else tells the next start that this user never had more.
    if (bare && !isRecord(saved)) this.save()
  }

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  snapshot = () => this.desk

  /** The ids of all charts, also of those in saved layouts. */
  charts = () => [this.desk.scene, ...this.desk.layouts.map((l) => l.scene)].flatMap((s) => s.charts.map((c) => c.id))

  activate = (active: string) => {
    if (active !== this.desk.active) this.publish({ active })
  }

  /** Changes the active chart, and with links all that show. */
  show(part: Partial<Omit<Spec, 'id'>>) {
    const { scene, active } = this.desk
    const charts = scene.charts.map((c) => {
      if (c.id === active) return { ...c, ...part }
      return {
        ...c,
        ...(scene.links.symbol && part.symbol && { symbol: part.symbol }),
        ...(scene.links.timeframe && part.timeframe && { timeframe: part.timeframe }),
      }
    })
    this.change({ scene: { ...scene, charts } })
  }

  /** Changes how the active chart, or another one, draws its prices. */
  dress(part: Partial<Look>, id = this.desk.active) {
    const { scene } = this.desk
    this.change({ scene: { ...scene, charts: scene.charts.map((c) => (c.id === id ? { ...c, look: { ...lookOf(c), ...part } } : c)) } })
  }

  /** Shows other symbols in the active chart, or in another one. The first one brings the scale in percent, the last one takes it away. */
  compare(symbols: string[], id = this.desk.active) {
    const { scene } = this.desk
    const charts = scene.charts.map((c) => {
      if (c.id !== id) return c
      const [before, next] = [comparedOf(c), readCompared(symbols)]
      const look = lookOf(c)
      const scale = !before.length && next.length && look.scale === 'linear' ? 'percent' : before.length && !next.length && look.scale === 'percent' ? 'linear' : look.scale
      return { ...c, compare: next, ...(scale !== look.scale && { look: { ...look, scale } }) }
    })
    this.change({ scene: { ...scene, charts } })
  }

  arrange(part: Partial<Panels>) {
    this.change({ panels: { ...this.desk.panels, ...part } })
  }

  prefer(part: Partial<Planning>) {
    this.change({ planning: { ...this.desk.planning, ...part } })
  }

  time(part: Partial<Times>) {
    this.change({ times: { ...this.desk.times, ...part } })
  }

  /** What the accounts in this window have to keep. */
  setPaper = (paper: unknown, atOnce: boolean) => {
    this.change({ paper })
    return atOnce ? this.write() : Promise.resolve(true)
  }

  setAlarms = (alarms: Alarm[]) => this.change({ alarms })

  setPlaced = (placed: Placed[]) => this.change({ placed })

  setInstalled = (id: string, what: Installed[string]) => this.change({ installed: { ...this.desk.installed, [id]: what } })

  setShortcuts = (shortcuts: Shortcuts) => this.change({ shortcuts })

  /** Only from a click of the user. */
  setWarned = () => this.change({ warned: true })

  setNotify = (notify: Notify) => this.change({ notify })

  setTemplates = (templates: Template[]) => this.change({ templates })

  setScreen = (part: Partial<Screen>) => this.change({ screen: { ...this.desk.screen, ...part } })

  setNews = (part: Partial<News>) => this.change({ news: { ...this.desk.news, ...part } })

  /** Without `window` in that of the program. */
  setGrid(grid: Grid, window?: string) {
    const { scene, active } = this.desk
    const count = cellsOf(grid).length
    const charts = scene.charts.filter((c) => c.window === window)
    // The chart in use stays in sight.
    const at = charts.findIndex((c) => c.id === active)
    if (at >= count) [charts[count - 1], charts[at]] = [charts[at]!, charts[count - 1]!]
    const next = { ...scene, charts: [...charts, ...scene.charts.filter((c) => c.window !== window)] }
    if (window === undefined) next.grid = grid
    else next.windows = windowsOf(scene).map((w) => (w.id === window ? { ...w, grid } : w))
    this.change({ scene: filled(next) })
  }

  /** Opens a window that begins with the chart in use. */
  addWindow() {
    const { scene, active } = this.desk
    if (windowsOf(scene).length >= mostWindows) return
    const [id, chart] = [newId(), newId()]
    const own = { ...scene.charts.find((c) => c.id === active)!, id: chart, window: id }
    this.change({ scene: { ...scene, charts: [...scene.charts, own], windows: [...windowsOf(scene), { id, grid: '1' }] }, active: chart })
  }

  /** Its charts are gone with it. */
  closeWindow(id: string) {
    const { scene, active } = this.desk
    if (!windowsOf(scene).some((w) => w.id === id)) return
    const charts = scene.charts.filter((c) => c.window !== id)
    const { windows, ...rest } = { ...scene, charts, windows: windowsOf(scene).filter((w) => w.id !== id) }
    this.change({ scene: windows.length ? { ...rest, windows } : rest, active: charts.some((c) => c.id === active) ? active : charts[0]!.id })
  }

  placeWindow(id: string, bounds: Bounds) {
    const { scene } = this.desk
    const before = windowsOf(scene).find((w) => w.id === id)
    if (!before || JSON.stringify(before.bounds) === JSON.stringify(readBounds(bounds))) return
    this.change({ scene: { ...scene, windows: windowsOf(scene).map((w) => (w.id === id ? { ...w, bounds } : w)) } })
  }

  link(part: Partial<Links>) {
    const { scene, active } = this.desk
    const links = { ...scene.links, ...part }
    const own = scene.charts.find((c) => c.id === active)!
    const charts = scene.charts.map((c) => ({
      ...c, ...(part.symbol && { symbol: own.symbol }), ...(part.timeframe && { timeframe: own.timeframe }),
    }))
    this.change({ scene: { ...scene, charts, links } })
  }

  /** Saves the open charts. An equal name replaces that layout. */
  keep(name: string) {
    const { layouts, scene } = this.desk
    const old = layouts.find((l) => l.name.toLowerCase() === name.toLowerCase())
    const layout = { id: old?.id ?? newId(), name, scene: { ...scene, charts: shownOf(scene) } }
    this.change({ layouts: old ? layouts.map((l) => (l === old ? layout : l)) : [...layouts, layout] })
  }

  open(id: string) {
    const layout = this.desk.layouts.find((l) => l.id === id)
    if (layout) this.change({ scene: layout.scene, active: layout.scene.charts[0]!.id })
  }

  forget(id: string) {
    this.change({ layouts: this.desk.layouts.filter((l) => l.id !== id) })
  }

  /** Stores at once what still waits. */
  flush = () => {
    if (this.timer !== undefined) void this.write()
  }

  private publish(part: Partial<Desk>) {
    const next = { ...this.desk, ...part }
    const own = chartsIn(next.scene)
    const home = [next.active, next.home].find((id) => own.some((c) => c.id === id)) ?? own[0]!.id
    this.desk = { ...next, home }
    this.listeners.forEach((f) => f())
  }

  private change(part: Partial<Desk>) {
    this.publish(part)
    this.save()
  }

  private save() {
    clearTimeout(this.timer)
    this.timer = setTimeout(() => this.write(), this.delay)
  }

  /** Whether it worked. */
  private write(): Promise<boolean> {
    clearTimeout(this.timer)
    this.timer = undefined
    const { scene, layouts, panels, planning, times, alarms, notify, placed, installed, shortcuts, warned, screen, news, paper, templates, bare } = this.desk
    return this.store({ version: 1, scene, layouts, panels, planning, times, alarms, notify, placed, installed, shortcuts, warned, screen, news, paper, templates, ...(bare && { bare }), drawings: this.tools.store.toJSON() }).then(
      () => {
        if (this.desk.unsaved) this.publish({ unsaved: false })
        return true
      },
      () => {
        this.publish({ unsaved: true })
        // Unless a newer change already waits.
        if (this.timer === undefined) this.timer = setTimeout(() => this.write(), 10 * this.delay)
        return false
      },
    )
  }
}

let desk: DeskStore | null = null

/**
 * The one desk of this page. Signing in again keeps it: what the program
 * said at the start may be older.
 */
export function openDesk(saved: unknown, bare: boolean, first: Omit<Spec, 'id'>): DeskStore {
  if (!desk) {
    desk = new DeskStore(saved, first, api.setLayouts, undefined, bare)
    addEventListener('pagehide', desk.flush)
  }
  return desk
}

export const useDesk = (store: Pick<DeskStore, 'subscribe' | 'snapshot'>): Desk => useSyncExternalStore(store.subscribe, store.snapshot)
