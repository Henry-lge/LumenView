import { api } from '../api'
import type { Chart } from '../chart/api'
import type { DeskStore } from '../desk'
import { journal } from '../journal/store'
import type { Placed } from './placed'
import { PluginStudy, type State } from './run'
import type { CardContent, Manifest, Plugin, Right, Sandbox, View, Work } from './types'
import { explain } from './words'

export interface Shown {
  /** null: not read yet. */
  sandbox: Sandbox | null
  folder: string | null
  plugins: Plugin[]
  /** Of what is in a chart, by the id of `Placed`. */
  states: Record<string, State>
  /** What those tell that have a card, with the symbol it is about. */
  cards: Record<string, { symbol: string; content: CardContent }>
  /** Why the list could not be read. */
  problem: string | null
}

export interface Calls {
  view: () => Promise<View>
  read: (id: string) => Promise<string>
  add: (source: string) => Promise<Plugin>
  allow: (id: string, hash: string, rights: Right[]) => Promise<Plugin>
  stop: (id: string) => Promise<void>
  remove: (id: string) => Promise<void>
  run: (id: string, work: Work) => ReturnType<typeof api.runPlugin>
  trades: (symbol: string) => object[]
}

/** What is told to a plugin about a trade, without the notes and the account. */
const tradesFor = (symbol: string) =>
  (journal.trades.value ?? []).filter((x) => x.symbol === symbol && !x.open).slice(0, 5000)
    .map(({ side, volume, openTime, openPrice, closeTime, closePrice, profit }) => ({ side, volume, openTime, openPrice, closeTime, closePrice, profit }))

const byProgram: Calls = {
  view: api.plugins, read: api.pluginSource, add: api.addPlugin, allow: api.allowPlugin, stop: api.stopPlugin, remove: api.removePlugin, run: api.runPlugin, trades: tradesFor,
}

type DeskPart = Pick<DeskStore, 'snapshot' | 'setPlaced' | 'subscribe'>

export const defaultsOf = (m: Manifest): Work['inputs'] => Object.fromEntries(m.inputs.map((f) => [f.key, f.default]))

const without = <T,>(all: Record<string, T>, id: string) => Object.fromEntries(Object.entries(all).filter(([k]) => k !== id))

/** The plugins on this computer, and which of them are in which chart. */
export class PluginStore {
  private view: Shown = { sandbox: null, folder: null, plugins: [], states: {}, cards: {}, problem: null }
  private listeners = new Set<() => void>()
  private charts = new Map<string, Chart>()
  private running = new Map<string, { study: PluginStudy; hash: string; inputs: Placed['inputs'] }>()

  constructor(readonly desk: DeskPart, private calls: Calls = byProgram) {
    desk.subscribe(() => this.fit())
  }

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  snapshot = () => this.view
  get placed() {
    return this.desk.snapshot().placed
  }

  private publish(part: Partial<Shown>) {
    this.view = { ...this.view, ...part }
    this.listeners.forEach((f) => f())
  }

  /** Reads the list. Files can change while the program runs. */
  load = async () => {
    try {
      const { sandbox, plugins, folder } = await this.calls.view()
      this.publish({ sandbox, plugins, folder, problem: null })
      this.fit()
    } catch (err) {
      this.publish({ problem: explain(err) })
    }
  }

  attach = (chart: Chart | null, id: string) => {
    for (const p of this.placed) if (p.chart === id) this.end(p.id)
    if (chart) this.charts.set(id, chart)
    else this.charts.delete(id)
    // Without plugins nobody has to look whether they can run.
    if (chart && this.view.sandbox === null && this.placed.length > 0) void this.load()
    else this.fit()
  }

  private end(id: string) {
    this.running.get(id)?.study.stop()
    this.running.delete(id)
    if (this.view.states[id] || this.view.cards[id]) this.publish({ states: without(this.view.states, id), cards: without(this.view.cards, id) })
  }

  /** Runs exactly what is placed, allowed and visible. */
  private fit() {
    const wanted = new Map(this.placed.filter((p) => !p.hidden && this.charts.has(p.chart)).map((p) => [p.id, p]))
    for (const id of [...this.running.keys()]) {
      const p = wanted.get(id)
      if (!p || this.on(p.plugin)?.hash !== this.running.get(id)!.hash) this.end(id)
    }
    for (const p of wanted.values()) {
      const plugin = this.on(p.plugin)
      if (!plugin?.manifest || !plugin.hash) continue
      const now = this.running.get(p.id)
      if (now) {
        if (now.inputs !== p.inputs) {
          now.inputs = p.inputs
          now.study.change({ ...defaultsOf(plugin.manifest), ...p.inputs })
        }
        continue
      }
      // What it may not see it does not ask for.
      const manifest = { ...plugin.manifest, rights: plugin.allowed }
      const chart = this.charts.get(p.chart)!
      const study = new PluginStudy(p.id, manifest, { ...defaultsOf(manifest), ...p.inputs }, chart, {
        run: (_, work) => this.calls.run(p.plugin, work),
        explain,
        trades: this.calls.trades,
        onRemove: () => this.take(p.id),
        onCard: (content) => this.publish({ cards: content ? { ...this.view.cards, [p.id]: { symbol: chart.market.symbol, content } } : without(this.view.cards, p.id) }),
        onState: (state) => this.publish({ states: { ...this.view.states, [p.id]: state } }),
      })
      this.running.set(p.id, { study, hash: plugin.hash, inputs: p.inputs })
    }
  }

  /** What draws lines in a chart, to run it on other candles too. */
  drawing = (chart: string) => this.placed.filter((p) => p.chart === chart && !p.hidden).flatMap((p) => {
    const plugin = this.on(p.plugin)
    if (!plugin?.manifest?.draws) return []
    return [{
      id: p.plugin, title: plugin.manifest.title, inputs: { ...defaultsOf(plugin.manifest), ...p.inputs },
      trades: plugin.allowed.includes('trades') ? this.calls.trades : null, run: (work: Work) => this.calls.run(p.plugin, work),
    }]
  })

  find = (id: string) => this.view.plugins.find((p) => p.id === id)
  private on = (id: string) => this.view.plugins.find((p) => p.id === id && p.state === 'on')
  /** The state of a plugin in the charts, an error first. */
  stateOf = (id: string): State | null => {
    const all = this.placed.filter((p) => p.plugin === id).flatMap((p) => this.view.states[p.id] ?? [])
    return all.find((s) => s.kind === 'error') ?? all.find((s) => s.kind === 'ready') ?? all[0] ?? null
  }

  source = (id: string) => this.calls.read(id)

  /** It is off afterwards. */
  add = async (source: string): Promise<Plugin> => {
    const plugin = await this.calls.add(source)
    await this.load()
    return plugin
  }

  /** Only from a click of the user on what they saw. Goes into the active chart if it is in none. */
  allow = async (id: string, hash: string, rights: Right[]) => {
    await this.calls.allow(id, hash, rights)
    if (!this.placed.some((p) => p.plugin === id)) this.place(id, this.desk.snapshot().active)
    await this.load()
  }

  turnOff = async (id: string) => {
    await this.calls.stop(id)
    await this.load()
  }

  remove = async (id: string) => {
    await this.calls.remove(id)
    this.desk.setPlaced(this.placed.filter((p) => p.plugin !== id))
    await this.load()
  }

  restart = (id: string) => {
    for (const p of this.placed) if (p.plugin === id) this.end(p.id)
    this.fit()
  }

  place(plugin: string, chart: string) {
    if (!this.placed.some((p) => p.plugin === plugin && p.chart === chart)) this.desk.setPlaced([...this.placed, { id: crypto.randomUUID(), plugin, chart, inputs: {} }])
  }
  /** In a chart, also if it was only hidden there. */
  show(plugin: string, chart: string) {
    const old = this.placed.find((p) => p.plugin === plugin && p.chart === chart)
    if (old) this.configure(old.id, { hidden: false })
    else this.place(plugin, chart)
  }
  /** Out of a chart. */
  take = (id: string) => this.desk.setPlaced(this.placed.filter((p) => p.id !== id))
  configure = (id: string, part: Partial<Pick<Placed, 'inputs' | 'hidden'>>) => this.desk.setPlaced(this.placed.map((p) => (p.id === id ? { ...p, ...part } : p)))
}

let store: PluginStore | null = null
export const openPlugins = (desk: DeskStore) => (store ??= new PluginStore(desk))
