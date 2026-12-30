import { call } from '../api'
import { Cell, live } from '../live'
import type { Chart, Study, StudyContent, StudyOptions } from '../chart/api'
import type { Timeframe } from '../core/feed'
import { isOwn, serverFrame, stepOf } from '../core/frames'
import { theme, themed } from '../chart/view'
import type { Value } from '../pine/protocol'
import { type Cot, cotOf, type Followed, type Group, type Source, type Yields, yields } from '../markets/figures'
import { cotPane, marketOf, yieldPane } from '../markets/panes'
import { contracts, contractsShort, w as markets, yieldText } from '../markets/words'
import { readWalls, type WallRule } from '../depth/book'
import { depth } from '../depth/source'
import { withPercent } from '../format'
import { sizeText, w as depthWords } from '../depth/words'
import { bookPane, content, divergedDelta, heatContent, oteOf, type OteZone, questions, studiedContent, together } from './draw'
import { Free, framesOf, fromShown, inputsOf, isBook, isPane, isStudied, own, type Own, type OwnId, paneIds, type PaneId, readOwn, studied, type StudiedId, type Shown, standard, toShown } from './own'
import { type Lead, readLead } from './lead'
import { readLimits, type TagLimits, usualLimits } from '../journal/limits'
import { type Hours, readHours, sameHours, usualHours } from './hours'
import { begun, clockText, isBuiltIn, type Span, spansOf, zoned } from './windows'
import type { Analysis, Check, Overlays, SetupKind } from './types'
import type { BarrierRule, CumulativeDelta, Studied, Study as Question } from './studies'
import { readViews, type Views } from './views'
import { ownWords, spanNames } from './words'

export interface Limit { value: number; percent: boolean }

/** Only for what this page shows. Nothing is set until the user does it. */
export interface RiskRules {
  percent: number | null
  daily: Limit | null
  max: Limit | null
  startBalance: number | null
  /** The spread in percent of the ATR from which on it is too high, 30 if not set. */
  spreadLimit: number | null
}

export interface SentimentLook {
  /** Without the watchlist. */
  only: boolean
  /** The share of one side from which on it stands out, in percent. */
  from: number
}
/** More than half, and not more than all. */
export const isOneSided = (x: unknown): x is number => typeof x === 'number' && x > 50 && x <= 100

export interface Settings {
  /** Whether the page is open. */
  open: boolean
  /** In two columns. */
  wide: boolean
  /** What a card compares a symbol with, by card and symbol. */
  partners: Record<string, string>
  /** The card with the sentiment. */
  sentiment: SentimentLook
  /** Which cards the page shows. */
  views: Views
  /** Whether the latest events are listed below the first view and the watchlist. */
  log: boolean
  /** Began with an empty program, see `bare.ts`. */
  bare: boolean
  /** The program's own indicators on each chart. One that is missing here has those of `begin`. */
  charts: Record<string, Own[]>
  /** What a new chart begins with: as the user left the last one. */
  begin: Own[]
  risk: RiskRules
  /** Target, stop and time of the triple barrier, in the cards and the charts. */
  barrier: BarrierRule
  /** From when on the market pulse is orange. */
  pulse: PulseLevels
  /** What counts as a wall in the order book. */
  walls: WallRule
  /** How the setup is judged, here and in the program. */
  setup: SetupRules
  /** What counts as a swing, a zone and so on, here and in the program. */
  reading: Reading
  /** When the sessions begin and end, here and in the program. */
  hours: Hours
  /** Which timeframes decide on the bias, here and in the program. */
  lead: Lead
  /** From when on trades in the journal get automatic tags. */
  tags: TagLimits
  /** How the simulation of the account goes on. */
  simulation: Simulated
  /** Whose settings are open. */
  editing: { chart: string; id: OwnId; /** The whole window, if there is a small panel as well. */ full?: true } | null
  /** The OTE zone that was clicked, and where. */
  asked: { chart: string; x: number; y: number } | null
  /** The chart in which the next click tells where the anchored average begins. */
  placing: string | null
  unsaved: boolean
}

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const positive = (x: unknown) => (typeof x === 'number' && Number.isFinite(x) && x > 0 ? x : null)
const limit = (x: unknown): Limit | null => {
  const value = isRecord(x) ? positive(x.value) : null
  return value === null ? null : { value, percent: (x as Record<string, unknown>).percent === true }
}

/**
 * Takes what it understands, the standard for everything else. Before each
 * chart had its own indicators there was one choice for all, `shown`. It is
 * still written, so that an older version finds the risk rules and shows
 * about the same. After one of those only `shown` is there, and counts.
 * `bare`: what is not known is off, instead of what was on before the program began empty.
 */
export function readSettings(saved: unknown, bare = false): Settings {
  const value = isRecord(saved) && saved.version === 1 ? saved : {}
  const old = isRecord(value.shown) ? value.shown : {}
  const risk = isRecord(value.risk) ? value.risk : {}
  const shown = Object.fromEntries(Object.entries(standard).map(([k, on]) => [k, typeof old[k] === 'boolean' ? old[k] : on])) as unknown as Shown
  const begin = readOwn(value.begin)
  return {
    open: value.open === true,
    wide: value.wide === true,
    views: readViews(value.views, bare),
    log: typeof value.log === 'boolean' ? value.log : !bare,
    bare,
    partners: Object.fromEntries(Object.entries(isRecord(value.partners) ? value.partners : {}).filter((e): e is [string, string] => typeof e[1] === 'string')),
    sentiment: { only: isRecord(value.sentiment) && value.sentiment.only === true, from: isRecord(value.sentiment) && isOneSided(value.sentiment.from) ? value.sentiment.from : 75 },
    begin: begin ?? (bare ? [] : fromShown(shown, value.blocks === 3 || value.blocks === 4 ? value.blocks : 5)),
    charts: Object.fromEntries(Object.entries(begin && isRecord(value.charts) ? value.charts : {}).flatMap(([id, x]) => {
      const list = readOwn(x)
      return list ? [[id, list]] : []
    })),
    barrier: readRule(value.barrier),
    pulse: readPulse(value.pulse),
    walls: readWalls(value.walls),
    setup: readSetup(value.setup),
    reading: readReading(value.reading),
    hours: readHours(value.hours),
    lead: readLead(value.lead),
    tags: readLimits(value.tags),
    simulation: readSimulated(value.simulation),
    risk: { percent: positive(risk.percent), daily: limit(risk.daily), max: limit(risk.max), startBalance: positive(risk.startBalance), spreadLimit: positive(risk.spreadLimit) },
    editing: null, asked: null, placing: null, unsaved: false,
  }
}

/** null for what is not known. */
export interface Detail { delta: number | null; dot: { ticks: number; up: number } | null }

export const usualRule: BarrierRule = { profit: 2, stop: 1, candles: 12 }

/** What the program accepts, otherwise the usual one. */
export function readRule(value: unknown): BarrierRule {
  const x = isRecord(value) ? value : {}
  const far = (v: unknown, usual: number) => (typeof v === 'number' && v > 0 && v <= 100 ? v : usual)
  return { profit: far(x.profit, usualRule.profit), stop: far(x.stop, usualRule.stop), candles: Number.isInteger(x.candles) && (x.candles as number) >= 1 && (x.candles as number) <= 1000 ? (x.candles as number) : usualRule.candles }
}

/** Percent of the ticks one way, average ranges from the usual price, times the usual speed, sweeps in 15 minutes. */
export interface PulseLevels { pressure: number; deviation: number; speed: number; sweeps: number }
export const usualPulse: PulseLevels = { pressure: 75, deviation: 1, speed: 2, sweeps: 3 }
export const pulseRange: Record<keyof PulseLevels, [number, number]> = { pressure: [51, 100], deviation: [0.1, 10], speed: [1.1, 20], sweeps: [1, 50] }
export function readPulse(value: unknown): PulseLevels {
  const x = isRecord(value) ? value : {}
  const read = (k: keyof PulseLevels) => (typeof x[k] === 'number' && x[k] >= pulseRange[k][0] && x[k] <= pulseRange[k][1] ? x[k] : usualPulse[k])
  return { pressure: read('pressure'), deviation: read('deviation'), speed: read('speed'), sweeps: read('sweeps') }
}

/** The same as `SetupRules` in the program: weights from 0 to 10, distances in average true ranges, targets in times the risk. */
export interface SetupRules {
  weights: Record<Check, number>
  kinds: Record<SetupKind, boolean>
  watch: number
  active: number
  recent: number
  near: number
  leastStop: number
  reward: number
  rangeReward: number
  /** A range is played from this part of it at each side, in percent. */
  edge: number
  volume: number
  sessions: { asia: boolean; london: boolean; newYork: boolean }
}
export const usualSetup: SetupRules = {
  weights: { htfBias: 2.5, sweep: 2, choch: 2, zone: 2, volume: 0.75, session: 0.75 },
  kinds: { sweepChochOrderBlock: true, fvgRetest: true, rangePlay: true },
  watch: 4, active: 7, recent: 60, near: 1, leastStop: 1, reward: 1.5, rangeReward: 1, edge: 25, volume: 1.2,
  sessions: { asia: false, london: true, newYork: true },
}
export const weightRange = [0, 10] as const
export const setupRange = {
  watch: [1, 10], active: [1, 10], recent: [5, 500], near: [0, 20], leastStop: [0, 20], reward: [0.1, 50], rangeReward: [0.1, 50], edge: [1, 50], volume: [0.1, 20],
} as const

export function goodSetup(x: SetupRules): boolean {
  const within = (n: unknown, [least, most]: readonly [number, number]) => typeof n === 'number' && n >= least && n <= most
  const weights = Object.values(x.weights)
  return weights.every((n) => within(n, weightRange)) && weights.some((n) => n > 0)
    && (Object.keys(setupRange) as (keyof typeof setupRange)[]).every((k) => within(x[k], setupRange[k]))
    && [x.watch, x.active, x.recent].every(Number.isInteger) && x.active >= x.watch
    && [...Object.values(x.kinds), ...Object.values(x.sessions)].every((on) => typeof on === 'boolean')
}

/** All or nothing, as the program reads it: half of the rules would be other rules. */
export function readSetup(value: unknown): SetupRules {
  if (!isRecord(value) || ['weights', 'kinds', 'sessions'].some((k) => k in value && !isRecord(value[k]))) return usualSetup
  const x = value
  const known = <T extends object>(usual: T, own: unknown) => Object.fromEntries(Object.entries(usual).map(([k, v]) => [k, isRecord(own) && k in own ? own[k] : v])) as T
  const read = { ...known(usualSetup, x), weights: known(usualSetup.weights, x.weights), kinds: known(usualSetup.kinds, x.kinds), sessions: known(usualSetup.sessions, x.sessions) }
  return goodSetup(read) ? read : usualSetup
}

/** The same as `Reading` in the program: distances in average true ranges, `middle` and `area` in percent, `spike` in times the usual volume. */
export interface Reading {
  wing: number
  quiet: number
  middle: number
  zones: number
  gap: number
  equal: number
  back: number
  swings: number
  area: number
  rows: number
  spike: number
  /** Candles of the average that tells the trend, and how far it has to move in ten candles. */
  average: number
  steep: number
  /** Candles of the long average and of the RSI. */
  slow: number
  rsi: number
  /** The zone of the optimal trade entry for the AI, in percent of the move. The one in the chart has inputs of its own. */
  oteFrom: number
  oteMiddle: number
  oteTo: number
  /** Absorption: times the usual ticks, and the range at most. */
  effort: number
  result: number
  /** The busiest places count as bubbles, in percent of all. */
  busy: number
  /** Divergences: volume at most, in percent of the one before, and points of the RSI at least. */
  fade: number
  points: number
  /** Valleys of a volume profile: below this much of the lower peak beside them, in percent. */
  valley: number
  /** Imbalance in a footprint: times the other side, and ticks at least. */
  outweigh: number
  outweighFrom: number
}
export const usualReading: Reading = { wing: 3, quiet: 30, middle: 10, zones: 5, gap: 0.15, equal: 0.1, back: 3, swings: 4, area: 70, rows: 60, spike: 2.5, average: 50, steep: 0.25, slow: 200, rsi: 14,
  oteFrom: 62, oteMiddle: 70.5, oteTo: 79, effort: 2, result: 0.8, busy: 10, fade: 80, points: 2,
  valley: 40, outweigh: 3, outweighFrom: 10,
}
/** The last one says whether only whole numbers count. */
export const readingRange: Record<keyof Reading, readonly [least: number, most: number, whole: boolean]> = {
  wing: [1, 50, true], quiet: [5, 500, true], middle: [0, 90, false], zones: [1, 50, true], gap: [0, 10, false], equal: [0, 5, false],
  back: [1, 50, true], swings: [0, 50, true], area: [10, 99, false], rows: [10, 300, true], spike: [1, 50, false],
  average: [5, 200, true], steep: [0, 5, false], slow: [10, 250, true], rsi: [2, 100, true],
  oteFrom: [1, 99, false], oteMiddle: [1, 99, false], oteTo: [1, 99, false], effort: [1, 50, false], result: [0.1, 10, false], busy: [1, 100, false], fade: [1, 100, false], points: [0, 50, false],
  valley: [1, 100, false], outweigh: [1, 50, false], outweighFrom: [1, 10_000, true],
}
export const readingNames = Object.keys(usualReading) as (keyof Reading)[]
export function goodReading(k: keyof Reading, n: unknown): n is number {
  const [least, most, whole] = readingRange[k]
  return typeof n === 'number' && n >= least && n <= most && (!whole || Number.isInteger(n))
}
/** All of them, and the zone in its order. */
export const goodReadings = (x: Reading) => readingNames.every((k) => goodReading(k, x[k])) && x.oteFrom < x.oteMiddle && x.oteMiddle < x.oteTo
/** All or nothing, like the setup. */
export function readReading(value: unknown): Reading {
  const read = Object.fromEntries(readingNames.map((k) => [k, isRecord(value) && k in value ? value[k] : usualReading[k]])) as unknown as Reading
  return goodReadings(read) ? read : usualReading
}

/** Whose trades count. */
export type Origin = 'broker' | 'paper' | 'replay'
/** null: as many trades and as much risk as there really were. */
export interface Simulated { trades: Origin; perDay: number | null; risk: number | null; days: number }
export const usualSimulated: Simulated = { trades: 'broker', perDay: null, risk: null, days: 20 }
const whole = (v: unknown, most: number): v is number => Number.isInteger(v) && (v as number) >= 1 && (v as number) <= most
export const goodSimulated = {
  perDay: (v: unknown): v is number => whole(v, 100),
  risk: (v: unknown): v is number => typeof v === 'number' && v > 0 && v <= 100,
  days: (v: unknown): v is number => whole(v, 250),
}
export function readSimulated(value: unknown): Simulated {
  const x = isRecord(value) ? value : {}
  return {
    trades: x.trades === 'paper' || x.trades === 'replay' ? x.trades : 'broker',
    perDay: goodSimulated.perDay(x.perDay) ? x.perDay : null, risk: goodSimulated.risk(x.risk) ? x.risk : null, days: goodSimulated.days(x.days) ? x.days : usualSimulated.days,
  }
}

export interface Tools {
  analysis: (symbol: string, timeframe: Timeframe, revision: string) => Promise<Analysis | null>
  overlays: (symbol: string, timeframe: Timeframe, revision: string) => Promise<Overlays | null>
  study: (question: Question) => Promise<Studied>
  save: (value: unknown) => Promise<void>
  /** Whether anybody can see the page. */
  visible: () => boolean
  every: number
  /** When the last important release for a symbol was, on the broker's clock. */
  news?: (symbol: string) => number | null
  /** The ids of all charts, also of those in saved layouts. */
  charts: () => string[]
  /** How far the server is ahead of UTC, in seconds. null while it is not known. */
  offset?: () => number | null
}

/** The chart, and how much of its height shows the volume. */
export type Drawable = Chart & { setVolume(share: number): void }

/**
 * Asks again and again, one question at a time. `null` as an answer means that
 * nothing changed. Returns how to ask at once, and how to end.
 */
export function follow<T extends { revision: string }>(
  ask: (revision: string) => Promise<T | null>, got: (answer: T | null, failed: boolean) => void, visible: () => boolean, every: number,
): { now: () => void; end: () => void } {
  let revision = ''
  let ended = false
  let busy = false
  let again = false
  let timer: ReturnType<typeof setTimeout> | undefined
  async function run() {
    clearTimeout(timer)
    if (busy) return void (again = true)
    busy = true
    again = false
    let pause = every
    if (visible()) {
      try {
        const answer = await ask(revision)
        if (ended) return
        if (answer) revision = answer.revision
        got(answer, false)
      } catch {
        if (ended) return
        got(null, true)
        pause = 3 * every
      }
    }
    busy = false
    if (again) void run()
    else timer = setTimeout(run, pause)
  }
  void run()
  return {
    now: () => void run(),
    end() {
      ended = true
      clearTimeout(timer)
    },
  }
}

/** The volume of the candles in the words of a study. */
const volumes = ({ bars }: Chart): StudyContent => ({
  start: bars.time(0),
  plots: [{
    kind: 'columns', title: ownWords.names.volume, values: Array.from({ length: bars.length }, (_, i) => bars.volume(i)), color: '', width: 1, offset: 0, pane: true,
    priceScale: false, legend: false, overlay: true, bridged: false, colors: null, dash: 'solid', base: 0,
  }],
})

interface Attached {
  id: string
  chart: Drawable
  study: Study
  last: Overlays | null
  loop: { now: () => void; end: () => void } | null
  /** The same of other timeframes, for zones. */
  others: Map<Timeframe, { last: Overlays | null; end: () => void }>
  /** Those that have a study of their own, with the last answer. */
  studies: Map<StudiedId, { asks: string; last: Studied | null; end: () => void }>
  /** For the values beside the pointer, while it moves over the chart. */
  detail?: { key: string; last: CumulativeDelta | null; timer?: ReturnType<typeof setTimeout>; end: () => void }
  /** The area below the candles for the delta. */
  below: Study | null
  panes: Map<PaneId, { study: Study; off: () => void }>
  /** While one of them looks at the market depth. */
  book: (() => void) | null
  off: (() => void)[]
}

const paneLooks: Record<PaneId, Pick<StudyOptions, 'weight' | 'note' | 'format'>> = {
  us10y: { weight: 0.24, note: markets.pane.yield, format: yieldText },
  cot: { weight: 0.26, note: markets.pane.cot, format: (v, axis) => (axis ? contractsShort(v) : contracts(v)) },
  tracker: { weight: 0.28, note: '', format: sizeText },
  imbalance: { weight: 0.23, note: '', format: (v) => withPercent(String(Math.round(v))) },
}

/** What the user wants to see, and the overlays in all open charts. */
export class AnalysisStore {
  private settings: Settings
  private listeners = new Set<() => void>()
  private charts = new Map<string, Attached>()
  private timer: ReturnType<typeof setTimeout> | undefined

  constructor(saved: unknown, private tools: Tools, private delay = 500, bare = false) {
    this.settings = readSettings(saved, bare)
    this.known = JSON.stringify([this.settings.reading, this.settings.hours, this.settings.lead])
    themed.add(() => this.charts.forEach((a) => { this.draw(a); this.drawPanes(a) }))
  }

  /** In the replay nothing is drawn: the program only knows the analysis of now. */
  setPast(past: boolean) {
    if (past === this.past) return
    this.past = past
    for (const a of this.charts.values()) this.update(a)
  }
  private past = false

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  snapshot = () => this.settings

  /** Stores at once what still waits. */
  flush = () => {
    if (this.timer !== undefined) this.write()
  }

  change(part: Partial<Pick<Settings, 'open' | 'wide' | 'log' | 'risk' | 'barrier' | 'pulse' | 'walls' | 'setup' | 'reading' | 'hours' | 'lead' | 'tags' | 'simulation' | 'partners' | 'sentiment'>>) {
    return this.keep(part)
  }

  /** Changes when the same questions have other answers. */
  private round = 0
  /** The reading, the hours and the leading timeframes that the program has. */
  private known: string
  private holders = new Set<() => () => void>()

  /** `hold` runs before the program reads candles in another way, and what it returns once it does. */
  onReading(hold: () => () => void) {
    this.holders.add(hold)
    return () => void this.holders.delete(hold)
  }

  /** Changes the views of the page, or the cards in one. */
  arrange(what: (views: Views) => Views) {
    void this.keep({ views: what(this.settings.views) })
  }

  // The program's own indicators

  of = (chart: string): Own[] => this.settings.charts[chart] ?? this.settings.begin

  /** Sets those of one chart, and what new ones begin with. */
  set(chart: string, list: Own[]) {
    // Those that followed the beginning so far must not change with it.
    const charts = Object.fromEntries([...this.tools.charts(), ...this.charts.keys()].map((id) => [id, this.of(id)]))
    void this.keep({ charts: { ...charts, [chart]: list }, begin: list })
  }

  /** One that is there already is only shown again. */
  add(chart: string, id: OwnId) {
    const list = this.of(chart)
    if (list.some((x) => x.id === id)) return this.setVisible(chart, id, true)
    this.set(chart, [...list, own(id)])
  }

  remove(chart: string, id: OwnId) {
    if (this.settings.editing?.chart === chart && this.settings.editing.id === id) this.edit(null)
    this.set(chart, this.of(chart).filter((x) => x.id !== id))
  }

  configure(chart: string, id: OwnId, inputs: Record<string, Value>) {
    this.set(chart, this.of(chart).map((x) => (x.id === id ? own(id, inputs, x.hidden) : x)))
  }

  /** Shows or hides one, or all without `id`. */
  setVisible(chart: string, id: OwnId | null, visible: boolean) {
    this.set(chart, this.of(chart).map((x) => (id === null || x.id === id ? own(x.id, x.inputs, !visible) : x)))
  }

  edit(editing: Settings['editing']) {
    this.settings = { ...this.settings, editing }
    this.publish()
  }

  /** Opens what there is to know about the OTE zone, or closes it. */
  inquire(asked: Settings['asked']) {
    this.settings = { ...this.settings, asked }
    this.publish()
  }

  /** The zone a chart shows, with its market. */
  oteOf(chart: string): { zone: OteZone; symbol: string; digits: number } | null {
    const a = this.charts.get(chart)
    const found = this.of(chart).find((x) => x.id === 'ote' && !x.hidden)
    const zone = a?.last && found && !this.past ? oteOf(a.last, inputsOf(found)) : null
    return zone && { zone, symbol: a!.chart.market.symbol, digits: a!.chart.market.digits }
  }

  /** The time windows as the user set them, from a chart of this symbol if there is one that has them. */
  windowsFor(symbol: string): { spans: Span[]; zone: string } {
    const own = [...this.charts.values()].flatMap((a) => this.of(a.id).filter((x) => x.id === 'sessions').map((x) => ({ x, rank: (a.chart.market.symbol === symbol ? 2 : 0) + (x.hidden ? 0 : 1) })))
    const inputs = inputsOf(own.sort((a, b) => b.rank - a.rank)[0]?.x ?? { id: 'sessions' })
    return { spans: spansOf(inputs), zone: String(inputs.zone) }
  }

  /** Tells when a time window begins on one of the open charts, until the returned function runs. */
  announce(tell: (notice: { text: string; symbol: string; from: string; detail: string }) => void, every = 5000): () => void {
    let since: number | null = null
    const timer = setInterval(() => {
      const offset = this.tools.offset?.() ?? null
      if (offset === null || this.past) return void (since = null)
      const now = Date.now() + offset * 1000
      const from = since
      since = now
      // After a sleep nobody wants to hear of all that was.
      if (from === null || now - from > 120_000) return
      const told = new Set<string>()
      for (const a of this.charts.values()) {
        const inputs = this.of(a.id).filter((x) => x.id === 'sessions' && !x.hidden).map(inputsOf)[0]
        if (inputs?.notify !== true) continue
        for (const { span } of begun(spansOf(inputs), zoned(String(inputs.zone), offset), from, now)) {
          const name = isBuiltIn(span.name) ? spanNames[span.name] : span.name
          if (told.has(name)) continue
          told.add(name)
          tell({ text: ownWords.started(name, clockText(span.from), clockText(span.to)), symbol: a.chart.market.symbol, from: ownWords.detail, detail: ownWords.detail })
        }
      }
    }, every)
    return () => clearInterval(timer)
  }

  private unplace: (() => void) | null = null
  /** Waits for a click in a chart, or no longer. The anchored average then begins at that candle. */
  place(id: string | null) {
    this.unplace?.()
    this.unplace = null
    const a = id === null ? undefined : this.charts.get(id)
    this.settings = { ...this.settings, placing: a ? id : null }
    if (a) {
      this.unplace = a.chart.on('pick', ({ time }) => {
        this.place(null)
        const old = this.of(a.id).find((x) => x.id === 'anchored')
        if (old) this.configure(a.id, 'anchored', { ...inputsOf(old), anchor: Free, time })
      })
    }
    this.publish()
  }

  /** Where the anchored average really begins, null while nobody knows. */
  anchorOf(chart: string): number | null {
    const last = this.charts.get(chart)?.studies.get('anchored')?.last
    return last?.tool === 'anchoredVwap' ? last.result?.from ?? null : null
  }

  /** The user has moved the ring to another candle. From a swing it goes to a swing if one is near. */
  private moveAnchor(a: Attached, time: number) {
    const old = this.of(a.id).find((x) => x.id === 'anchored')
    if (!old) return
    const inputs = inputsOf(old)
    const { bars } = a.chart
    const at = bars.find(time)
    const swings = String(inputs.anchor).startsWith('Swing') ? (a.last?.swings ?? []).map((x) => x.time).filter((x) => Math.abs(bars.find(x) - at) <= 3) : []
    const near = swings.sort((x, y) => Math.abs(x - time) - Math.abs(y - time))[0]
    this.configure(a.id, 'anchored', { ...inputs, anchor: Free, time: near ?? time })
  }

  symbolOf = (chart: string) => this.charts.get(chart)?.chart.market.symbol ?? null

  /** What other parts of the program told may have changed. */
  renew = () => this.charts.forEach((a) => this.update(a))

  /** What one of them draws right now, for an AI. null while that is not known. */
  contentOf(chart: string, id: OwnId): StudyContent | null {
    const a = this.charts.get(chart)
    const found = this.of(chart).find((x) => x.id === id)
    if (!a || !found || a.chart.bars.length === 0) return null
    if (id === 'volume') return volumes(a.chart)
    if (isPane(id)) return this.paneContent(a, id)
    if (id === 'heatmap') return a.book && this.heatOf(a, found)
    if (isStudied(id)) {
      const last = a.studies.get(id)?.last
      return last ? studiedContent(own(id, found.inputs), last, a.chart) : null
    }
    return a.last && this.contentFor(a, a.last, [own(id, found.inputs)])
  }

  private keep(part: Partial<Omit<Settings, 'unsaved' | 'editing' | 'asked' | 'placing'>>) {
    this.settings = { ...this.settings, ...part }
    this.publish()
    if (part.charts || part.barrier || part.walls) for (const a of this.charts.values()) this.update(a)
    clearTimeout(this.timer)
    // New rules change the answers of the program, so they go there at once.
    if (part.risk || part.reading || part.hours || part.lead) return this.write()
    this.timer = setTimeout(() => this.write(), this.delay)
    return Promise.resolve()
  }

  /** The analysis of one chart until the returned function runs. */
  watch(symbol: string, timeframe: Timeframe, got: (a: Analysis | null, failed: boolean) => void, every = this.tools.every) {
    return follow((revision) => this.tools.analysis(symbol, timeframe, revision), got, this.tools.visible, every)
  }

  /** Asks once. */
  once = (question: Question): Promise<Studied> => this.tools.study(question)

  /** Asks for a study until the returned function runs. */
  study(question: Question, got: (answer: Studied | Error) => void, every: number): () => void {
    const ask = async () => ({ revision: '', is: await this.tools.study(question).catch((e: unknown) => (e instanceof Error ? e : new Error(String(e)))) })
    return follow(ask, (answer) => answer && got(answer.is), this.tools.visible, every).end
  }

  /**
   * What is known of a candle beyond its prices. The first question about a
   * chart only begins to ask the program, which ends a while after the last.
   */
  detailAt(chart: string, time: number): Detail | null {
    const a = this.charts.get(chart)
    if (!a || this.past) return null
    const { symbol, timeframe } = a.chart.market
    const key = `${symbol} ${timeframe}`
    if (a.detail?.key !== key) {
      a.detail?.end()
      const detail: NonNullable<Attached['detail']> = { key, last: null, end: () => {} }
      const stop = this.study({ tool: 'cumulativeDelta', symbol, timeframe: serverFrame(timeframe), count: 500 }, (x) => {
        if (!(x instanceof Error) && x.tool === 'cumulativeDelta') detail.last = x.result
      }, studied.delta)
      detail.end = () => {
        stop()
        clearTimeout(detail.timer)
        if (a.detail === detail) a.detail = undefined
      }
      a.detail = detail
    }
    const { detail } = a
    clearTimeout(detail.timer)
    detail.timer = setTimeout(detail.end, 60_000)
    const bar = detail.last?.bars.find((b) => b.time === time)
    const dots = a.studies.get('dots')?.last
    const end = time + stepOf(timeframe)
    const inside = dots?.tool === 'bubbles' ? (dots.result?.bubbles ?? []).filter((b) => b.time >= time && b.time < end) : []
    return { delta: bar?.delta ?? null, dot: inside.reduce<Detail['dot']>((most, b) => (!most || b.ticks > most.ticks ? { ticks: b.ticks, up: b.up } : most), null) }
  }

  /** For alarms: goes on while nobody sees the page. */
  listen(symbol: string, timeframe: Timeframe, got: (a: Analysis) => void) {
    return follow((revision) => this.tools.analysis(symbol, timeframe, revision), (a) => a && got(a), () => true, 5000).end
  }

  /** The same for what is drawn. */
  listenOverlays(symbol: string, timeframe: Timeframe, got: (o: Overlays) => void) {
    return follow((revision) => this.tools.overlays(symbol, timeframe, revision), (o) => o && got(o), () => true, 5000).end
  }

  /** A chart opened, or closed with null. */
  attach = (chart: Drawable | null, id: string) => {
    if (this.settings.placing === id) this.place(null)
    const old = this.charts.get(id)
    old?.loop?.end()
    old?.studies.forEach((x) => x.end())
    old?.detail?.end()
    old?.others.forEach((x) => x.end())
    old?.off.forEach((f) => f())
    old?.panes.forEach((p) => p.off())
    old?.book?.()
    this.charts.delete(id)
    if (this.settings.asked?.chart === id) this.inquire(null)
    if (!chart) return
    const study = chart.addStudy({ id: 'analysis', title: '', area: 'price' })
    const own: Attached = { id, chart, study, last: null, loop: null, others: new Map(), studies: new Map(), below: null, panes: new Map(), book: null, off: [] }
    own.off = [
      chart.on('market', () => {
        own.loop?.end()
        own.loop = own.last = null
        if (this.settings.asked?.chart === id) this.inquire(null)
        own.studies.forEach((x) => x.end())
        own.studies.clear()
        own.others.forEach((x) => x.end())
        own.others.clear()
        own.panes.forEach((p) => p.off())
        own.panes.forEach((p) => p.study.remove())
        own.panes.clear()
        own.book?.()
        own.book = null
        this.update(own)
      }),
      chart.on('area', ({ study, id: what, x, y }) => study === 'analysis' && what === 'ote' && this.inquire({ chart: id, x, y })),
      // Older candles move the begin, and the first ones come after the market.
      chart.on('ring', ({ study, time }) => study === 'analysis' && this.moveAnchor(own, time)),
      chart.on('bars', (what) => {
        if (what !== 'live') this.draw(own)
        // A new candle can be the first that knows a new figure.
        this.drawPanes(own)
      }),
    ]
    this.charts.set(id, own)
    this.update(own)
  }

  private update(a: Attached) {
    const seen = this.of(a.id).filter((x) => !x.hidden)
    const volume = seen.find((x) => x.id === 'volume')
    a.chart.setVolume(volume ? Number(inputsOf(volume).height) / 100 : 0)
    // The volume comes with the candles.
    const wanted = !this.past && seen.some((x) => x.id !== 'volume' && !isStudied(x.id) && !isPane(x.id) && !isBook(x.id))
    if (!wanted) {
      a.loop?.end()
      a.loop = a.last = null
    } else if (!a.loop) {
      const { symbol } = a.chart.market
      const timeframe = serverFrame(a.chart.market.timeframe)
      a.loop = follow(
        (revision) => this.tools.overlays(symbol, timeframe, revision),
        (answer) => {
          if (!answer) return
          a.last = answer
          this.draw(a)
        },
        this.tools.visible, 2 * this.tools.every,
      )
    }
    this.lookUp(a, wanted ? seen.flatMap((x) => framesOf(inputsOf(x).frames)) : [])
    this.ask(a, this.past ? [] : seen.flatMap((x) => (isStudied(x.id) ? [x] : [])))
    this.lookAt(a, !this.past && seen.some((x) => isBook(x.id)))
    this.draw(a)
    this.updatePanes(a, seen)
  }

  /** The program records the market depth only while someone looks at it. */
  private lookAt(a: Attached, wanted: boolean) {
    if (!wanted) {
      a.book?.()
      a.book = null
    } else if (!a.book) {
      const { symbol } = a.chart.market
      const again = () => {
        this.draw(a)
        for (const id of a.panes.keys()) if (isBook(id)) this.drawPane(a, id)
      }
      const ends = [depth.follow(symbol, { history: true }), depth.history(symbol).subscribe(again), depth.state(symbol).subscribe(again)]
      a.book = () => ends.forEach((end) => end())
    }
  }

  private heatOf(a: Attached, x: Own): StudyContent {
    const { symbol } = a.chart.market
    return heatContent(x, depth.history(symbol).value, depth.state(symbol).value, a.chart, this.settings.walls)
  }

  /** Those with an area of their own come and go with it. */
  private updatePanes(a: Attached, seen: Own[]) {
    for (const id of paneIds) {
      const wanted = seen.some((x) => x.id === id) && !(this.past && isBook(id))
      const there = a.panes.get(id)
      if (there && !wanted) {
        there.off()
        there.study.remove()
        a.panes.delete(id)
      } else if (!there && wanted) {
        const study = a.chart.addStudy({
          id, title: ownWords.names[id], area: 'own', ...paneLooks[id], onSettings: () => this.edit({ chart: a.id, id }),
        })
        if (isBook(id)) {
          a.panes.set(id, { study, off: () => {} })
          continue
        }
        const source: Followed<unknown> = this.sourceOf(a, id)
        const [end, quiet] = [source.follow(), source.cell.subscribe(() => this.drawPane(a, id))]
        a.panes.set(id, { study, off: () => { end(); quiet() } })
      }
    }
    this.drawPanes(a)
  }

  private sourceOf = (a: Attached, id: PaneId) => (id === 'cot' ? cotOf(a.chart.market.symbol) : yields)
  private drawPanes(a: Attached) {
    for (const id of a.panes.keys()) this.drawPane(a, id)
  }

  private paneContent(a: Attached, id: PaneId): StudyContent | null {
    const x = this.of(a.id).find((x) => x.id === id) ?? own(id)
    if (isBook(id)) return bookPane(x, depth.history(a.chart.market.symbol).value, depth.state(a.chart.market.symbol).value, a.chart.bars)
    const inputs = inputsOf(x)
    if (id === 'us10y') return yields.cell.value ? yieldPane(yields.cell.value, a.chart.bars, (this.tools.offset?.() ?? 0) * 1000, inputs) : null
    const cot = cotOf(a.chart.market.symbol).cell.value
    return cot ? cotPane(cot, a.chart.bars, (this.tools.offset?.() ?? 0) * 1000, inputs) : null
  }

  private drawPane(a: Attached, id: PaneId) {
    const pane = a.panes.get(id)
    if (!pane) return
    const { study } = pane
    if (isBook(id)) {
      const { symbol } = a.chart.market
      const state = depth.state(symbol).value
      study.draw(this.paneContent(a, id) ?? { start: 0 })
      return study.setStatus(state !== 'live' ? { kind: 'missing', short: depthWords.states[state].short, message: depthWords.states[state].says, more: depthWords.states[state].more, onRemove: () => this.remove(a.id, id) } : { kind: depth.history(symbol).value ? 'ready' : 'computing' })
    }
    const answer = this.sourceOf(a, id).cell.value
    if (id === 'cot') {
      const inputs = inputsOf(this.of(a.id).find((x) => x.id === id) ?? own(id))
      const cot = cotOf(a.chart.market.symbol).cell.value
      const market = cot && cot.markets.length > 1 ? `${marketOf(cot, inputs)!.id} ` : ''
      study.setTitle(markets.pane.cotTitle(market + markets.cot.groups[inputs.group as Group]))
    }
    study.draw(this.paneContent(a, id) ?? { start: 0 })
    study.setStatus(answer === undefined ? { kind: 'computing' } : problemOf(id) ?? { kind: 'ready' })

    function problemOf(id: PaneId): { kind: 'error'; message: string } | null {
      const bad = (message: string) => ({ kind: 'error' as const, message })
      if (answer === null) return bad(markets.source.failed)
      const { source } = answer as { source: Source | null }
      if (source?.on === false) return bad(markets.source.off)
      if (id === 'cot' && (answer as Cot).markets.length === 0) return bad(markets.pane.noCot)
      const some = id === 'cot' ? (answer as Cot).markets.some((m) => m.reports.length) : (answer as Yields).values.length > 0
      return some ? null : bad(source?.failure ? markets.source[source.failure] : markets.source.failed)
    }
  }

  /** Follows these timeframes and no others. That of the chart is there anyway. */
  private lookUp(a: Attached, frames: Timeframe[]) {
    const { symbol, timeframe } = a.chart.market
    const wanted = new Set(frames.filter((f) => f !== serverFrame(timeframe)))
    for (const [frame, x] of a.others) {
      if (wanted.has(frame)) continue
      x.end()
      a.others.delete(frame)
    }
    for (const frame of wanted) {
      if (a.others.has(frame)) continue
      const entry: { last: Overlays | null; end: () => void } = { last: null, end: () => {} }
      a.others.set(frame, entry)
      entry.end = follow((revision) => this.tools.overlays(symbol, frame, revision), (answer) => {
        if (!answer) return
        entry.last = answer
        this.draw(a)
      }, this.tools.visible, 2 * this.tools.every).end
    }
  }

  /** Asks for the studies of these and of no others. */
  private ask(a: Attached, wanted: Own[]) {
    const { symbol, timeframe } = a.chart.market
    const asked = new Map(wanted.flatMap((x) => {
      const question = isStudied(x.id) ? questions[x.id](symbol, serverFrame(timeframe), x, this.settings.barrier, this.tools.news?.(symbol) ?? null) : null
      return isStudied(x.id) && question ? [[x.id, question] as const] : []
    }))
    for (const [id, x] of a.studies) {
      if (asked.has(id)) continue
      x.end()
      a.studies.delete(id)
    }
    for (const [id, question] of asked) {
      const asks = `${this.round} ${JSON.stringify(question)}`
      const old = a.studies.get(id)
      if (old?.asks === asks) continue
      old?.end()
      // The same with other settings: what was there stays until the next answer.
      const entry: { asks: string; last: Studied | null; end: () => void } = { asks, last: old?.last ?? null, end: () => {} }
      a.studies.set(id, entry)
      entry.end = this.study(question, (answer) => {
        // What was there stays until the next answer.
        if (answer instanceof Error || a.studies.get(id) !== entry) return
        const before = this.anchorOf(a.id)
        entry.last = answer
        this.draw(a)
        // Its panel tells the time.
        if (id === 'anchored' && this.anchorOf(a.id) !== before) this.publish()
      }, studied[id])
    }
    if (!asked.has('delta')) {
      a.below?.remove()
      a.below = null
    } else {
      a.below ??= a.chart.addStudy({
        id: 'delta', title: ownWords.names.delta, area: 'own', precision: 0,
        onVisible: (visible) => this.setVisible(a.id, 'delta', visible), onRemove: () => this.remove(a.id, 'delta'),
      })
    }
  }

  private draw(a: Attached) {
    if (a.chart.bars.length === 0 && (a.last || [...a.studies.values()].some((x) => x.last))) return
    const list = this.of(a.id)
    const drawn = a.last && this.contentFor(a, a.last, list)
    a.study.setStatus({ kind: 'ready' })
    // The legend names the lines whose values it tells.
    const names = drawn?.plots?.length ? list.filter((x) => !x.hidden && (x.id === 'ema' || x.id === 'vwap')).map((x) => ownWords.names[x.id]) : []
    a.study.setTitle([...names, ...(names.length && isOwn(a.chart.market.timeframe) ? [serverFrame(a.chart.market.timeframe)] : [])].join(' '))
    const others = list.flatMap((x) => {
      if (x.id === 'heatmap') return a.book && a.chart.bars.length > 0 ? [this.heatOf(a, x)] : []
      const last = !x.hidden && isStudied(x.id) ? a.studies.get(x.id)?.last : null
      if (!last) return []
      const made = studiedContent(x, last, a.chart)
      if (x.id !== 'delta') return [made]
      a.below?.setStatus({ kind: 'ready' })
      const also = list.find((y) => y.id === 'divergences' && !y.hidden)
      const found = also && a.studies.get('divergences')?.last
      const compared = found?.tool === 'divergences' && found.result
      const remarks = compared ? [{ text: ownWords.divergence, color: theme.down }] : []
      a.below?.draw({ ...made, ...(compared && divergedDelta(also!, compared, a.chart.bars)), remarks })
      return []
    })
    a.study.draw(others.length ? together([...(drawn ? [drawn] : []), ...others]) : drawn ?? { start: 0 })
  }

  /** The averages belong to the candles of the server, all else to times and prices. */
  private contentFor = (a: Attached, o: Overlays, list: Own[]) => content(
    isOwn(a.chart.market.timeframe) ? { ...o, end: -1 } : o, a.chart, list, new Map([...a.others].flatMap(([frame, x]) => (x.last ? [[frame, x.last] as const] : []))),
    stepOf(a.chart.market.timeframe) <= 3_600_000 ? (this.tools.offset?.() ?? null) : null,
  )

  private publish() {
    this.listeners.forEach((f) => f())
  }

  private async write() {
    clearTimeout(this.timer)
    this.timer = undefined
    const { open, wide, log, bare, views, partners, sentiment, charts, begin, risk, barrier, pulse, walls, setup, reading, hours, lead, tags, simulation } = this.settings
    const known = new Set(this.tools.charts())
    const own = Object.fromEntries(Object.entries(charts).filter(([id]) => known.has(id)))
    const read = JSON.stringify([reading, hours, lead])
    const other = read !== this.known
    const held = other ? [...this.holders].map((hold) => hold()) : []
    let unsaved = false
    try {
      await this.tools.save({ version: 1, open, wide, log, ...(bare && { bare }), views, partners, sentiment, ...toShown(begin), begin, charts: own, risk, barrier, pulse, walls, setup, reading, hours, lead, tags, simulation })
      if (other) {
        this.known = read
        this.round++
        this.renew()
      }
    } catch {
      unsaved = true
      // Unless a newer change already waits.
      if (this.timer === undefined) this.timer = setTimeout(() => this.write(), 20 * this.delay)
    } finally {
      held.forEach((release) => release())
    }
    if (unsaved === this.settings.unsaved) return
    this.settings = { ...this.settings, unsaved }
    this.publish()
  }
}

let store: AnalysisStore | null = null
/** For the journal, which sorts trades by them. */
export const hoursInUse = new Cell<Hours>(usualHours)
export const tagsInUse = new Cell<TagLimits>(usualLimits)

/** The one store of this page. Signing in again keeps it. */
export function openAnalysis(saved: unknown, bare: boolean, charts: () => string[], news: Tools['news']): AnalysisStore {
  if (store) return store
  store = new AnalysisStore(saved, {
    analysis: (symbol, timeframe, revision) => call('analysis', { symbol, timeframe, revision }),
    overlays: (symbol, timeframe, revision) => call('analysis/overlays', { symbol, timeframe, revision }),
    study: (question) => call('analysis/study', question),
    save: (value) => call('settings/analysis', { value }),
    visible: () => !document.hidden,
    every: 1500,
    charts, news,
    offset: () => live.state.value?.clockOffset ?? null,
  }, undefined, bare)
  const follow = () => {
    const { hours, tags } = store!.snapshot()
    // The settings stay the same object until they change.
    if (tags !== tagsInUse.value) tagsInUse.set(tags)
    if (!sameHours(hours, hoursInUse.value)) hoursInUse.set(hours)
  }
  store.subscribe(follow)
  follow()
  addEventListener('pagehide', store.flush)
  return store
}
