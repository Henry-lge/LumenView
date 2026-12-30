import type { Quote } from '../api'
import type { Bars } from '../chart/api'
import { type Drawing, type Kind, kinds } from '../chart/drawings'
import type { Timeframe } from '../core/feed'
import { stepOf } from '../core/frames'
import { titleNow } from '../pine/library'
import type { Value } from '../pine/protocol'
import type { Computed } from './script'
import { bidShare, type Depth } from './depth'
import type { LevelKind } from '../analysis/types'
import type { Release } from '../calendar/news'
import { type Ways, ways } from '../notify/settings'
import { edgesOf, isLine, isNote, isZone, pricesOf } from './shape'

interface Common {
  id: string
  symbol: string
  on: boolean
  /** When it goes off by itself, in Unix milliseconds. Never without one. */
  until?: number
  /** Why the user wants to know. Comes with what the alarm tells. */
  note?: string
  /** How it tells, if not like the others. */
  by?: Partial<Ways>
  /** Missing: every time, or once for a price. */
  often?: Often
  /** It keeps silent until then. */
  mute?: number
}
export const oftens = ['once', 'candle'] as const
export type Often = (typeof oftens)[number]
/** Tells once when the price gets there, then it is off. */
export interface PriceAlarm extends Common {
  kind: 'price'
  price: number
  digits: number
  /** From which side the price comes. null until the first quote tells it. */
  rises: boolean | null
}
/** Tells every time a setup becomes active. */
export interface SetupAlarm extends Common { kind: 'setup'; timeframe: Timeframe }
/** Tells once when the price reaches a drawn line, then it is off. It moves with the line. */
export interface LineAlarm extends Common {
  kind: 'line'
  timeframe: Timeframe
  drawing: string
  what: Kind
  digits: number
  /** As with a price, for each line of a channel or pitchfork. */
  rises: boolean[] | null
}
/** Tells every time the price comes into a drawn zone. */
export interface ZoneAlarm extends Common { kind: 'zone'; drawing: string; what: Kind; digits: number }
/** The same for the order blocks and fair value gaps of the analysis. */
export interface ZonesAlarm extends Common { kind: 'zones'; timeframe: Timeframe; digits: number }
/** Tells once when the price reaches a note in the chart, then it is off. It moves with the note. */
export interface NoteAlarm extends Common { kind: 'note'; drawing: string; what: Kind; digits: number; /** As with a price. */ rises: boolean | null }
/** Tells every time the spread is this many times the usual one. */
export interface SpreadAlarm extends Common { kind: 'spread'; times: number; /** It has to stay so wide for so long. */ seconds?: number }
export const structures = ['sweep', 'choch', 'bos'] as const
export type Structure = (typeof structures)[number]
/** Tells every time the analysis finds a new one of these. */
export interface StructureAlarm extends Common { kind: 'structure'; timeframe: Timeframe; what: Structure; /** Only breaks in this direction, or what should rise or fall after a sweep. */ way?: 'up' | 'down' }
export const depthSides = ['bid', 'ask', 'both'] as const
export type DepthSide = (typeof depthSides)[number]
/** Tells every time one side of the order book holds at least this share of it, in percent. Needs market depth from the broker. */
export interface ImbalanceAlarm extends Common { kind: 'imbalance'; side: DepthSide; percent: number; /** One side has to stay so strong for so long. */ seconds?: number }
export const sessionNames = ['asia', 'london', 'newYork'] as const
export type SessionName = (typeof sessionNames)[number]
/** Tells every time a session begins. */
export interface SessionAlarm extends Common { kind: 'session'; session: SessionName }
/** Tells every time one of the time windows begins that the user set for the indicator Sessions. */
export interface KillzoneAlarm extends Common { kind: 'killzone'; /** Its name there. */ window: string }
/** Tells every time many ticks come at one price within a few seconds. Nobody knows how much was really traded. */
export interface TradesAlarm extends Common { kind: 'trades'; ticks: number }
/** Tells every time price and momentum begin to disagree. */
export interface DivergenceAlarm extends Common { kind: 'divergence'; timeframe: Timeframe }
export const newsImpacts = ['medium', 'high'] as const
/** Tells before each release that matters for the symbol. */
export interface NewsAlarm extends Common { kind: 'news'; minutes: number; impact: (typeof newsImpacts)[number] }
/** Tells when so much of the daily or the whole loss that the user allows is used up, in percent. */
export interface RuleAlarm extends Common { kind: 'rule'; percent: number }
/** Stands for the closing price beside the lines of a script. */
export const closing = '$close'
export const crossings = ['above', 'below', 'cross'] as const
export type Crossing = (typeof crossings)[number]
/** Tells every time a line of a script crosses something, once the candle is complete. */
export interface IndicatorAlarm extends Common {
  kind: 'indicator'
  timeframe: Timeframe
  script: string
  /** Of the script when the alarm was made. */
  name: string
  inputs: Record<string, Value>
  /** The title of the line, or `closing`. */
  plot: string
  when: Crossing
  /** A number, or another line. */
  than: number | string
  digits: number
}
export type Alarm = PriceAlarm | SetupAlarm | LineAlarm | ZoneAlarm | ZonesAlarm | IndicatorAlarm | NoteAlarm | SpreadAlarm | StructureAlarm | ImbalanceAlarm | SessionAlarm | KillzoneAlarm | TradesAlarm | DivergenceAlarm | NewsAlarm | RuleAlarm

/** More would ask the server for too many quotes and candles. */
export const mostAlarms = 50
/** Pairs of symbol and timeframe that need candles all the time. */
export const mostMarkets = 10
/** How many times the usual spread, and the share of the order book in percent. */
export const limits = { times: [1.5, 20], percent: [55, 95], seconds: [0, 600], ticks: [5, 1000], minutes: [1, 120], used: [10, 100] } as const
export const longestNote = 500
/** The analysis tells some things of a symbol whatever the timeframe. This one it needs anyway. */
const anyFrame: Timeframe = 'M15'
/** What only flickers is no news. */
const quiet = 5 * 60_000
/** A drawing in the user's hand is not looked at. */
const settling = 1500
const expiryEvery = 15_000

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const isText = (x: unknown): x is string => typeof x === 'string' && x !== ''
const isNumber = (x: unknown): x is number => typeof x === 'number' && Number.isFinite(x)
const within = (x: unknown, [least, most]: readonly [number, number]): x is number => isNumber(x) && x >= least && x <= most
/** What the user can add to every alarm. */
function readExtras(a: Record<string, unknown>): Pick<Common, 'until' | 'note' | 'by' | 'often' | 'mute'> {
  const by = isRecord(a.by) ? Object.fromEntries(ways.flatMap((x) => (typeof (a.by as Ways)[x] === 'boolean' ? [[x, (a.by as Ways)[x]]] : []))) : {}
  const often = oftens.find((x) => x === a.often)
  return {
    ...(isNumber(a.until) && { until: a.until }), ...(isText(a.note) && { note: a.note.slice(0, longestNote) }),
    ...(Object.keys(by).length > 0 && { by }), ...(often && { often }), ...(isNumber(a.mute) && { mute: a.mute }),
  }
}
const isValue = (x: unknown): x is Value => typeof x === 'boolean' || typeof x === 'string' || isNumber(x)

/** Takes what it understands: the file may come from another version. */
export function readAlarms(saved: unknown, timeframes: readonly string[]): Alarm[] {
  const seen = new Set<string>()
  return (Array.isArray(saved) ? saved : []).flatMap((a): Alarm[] => {
    if (!isRecord(a) || typeof a.id !== 'string' || seen.has(a.id) || !isText(a.symbol)) return []
    const own = { id: a.id, symbol: a.symbol, on: a.on === true, ...readExtras(a) }
    seen.add(a.id)
    const digits = isNumber(a.digits) && Number.isInteger(a.digits) && a.digits >= 0 && a.digits <= 10 ? a.digits : 5
    const timeframe = timeframes.includes(a.timeframe as string) ? (a.timeframe as Timeframe) : null
    const what = kinds.find((k) => k === a.what)
    switch (a.kind) {
      case 'price':
        return isNumber(a.price) && a.price > 0 ? [{ ...own, kind: 'price', price: a.price, digits, rises: typeof a.rises === 'boolean' ? a.rises : null }] : []
      case 'setup': return timeframe ? [{ ...own, kind: 'setup', timeframe }] : []
      case 'zones': return timeframe ? [{ ...own, kind: 'zones', timeframe, digits }] : []
      case 'line': {
        const rises = Array.isArray(a.rises) && a.rises.every((r) => typeof r === 'boolean') ? (a.rises as boolean[]) : null
        return timeframe && isText(a.drawing) && what && isLine(what) ? [{ ...own, kind: 'line', timeframe, drawing: a.drawing, what, digits, rises }] : []
      }
      case 'zone': return isText(a.drawing) && what && isZone(what) ? [{ ...own, kind: 'zone', drawing: a.drawing, what, digits }] : []
      case 'note': return isText(a.drawing) && what && isNote(what) ? [{ ...own, kind: 'note', drawing: a.drawing, what, digits, rises: typeof a.rises === 'boolean' ? a.rises : null }] : []
      case 'spread': return within(a.times, limits.times) ? [{ ...own, kind: 'spread', times: a.times, ...(within(a.seconds, limits.seconds) && a.seconds > 0 && { seconds: a.seconds }) }] : []
      case 'structure': {
        const found = structures.find((s) => s === a.what)
        return timeframe && found ? [{ ...own, kind: 'structure', timeframe, what: found, ...((a.way === 'up' || a.way === 'down') && { way: a.way }) }] : []
      }
      case 'session': {
        const session = sessionNames.find((s) => s === a.session)
        return session ? [{ ...own, kind: 'session', session }] : []
      }
      case 'killzone': return isText(a.window) ? [{ ...own, kind: 'killzone', window: a.window.slice(0, 24) }] : []
      case 'trades': return within(a.ticks, limits.ticks) ? [{ ...own, kind: 'trades', ticks: a.ticks }] : []
      case 'divergence': return timeframe ? [{ ...own, kind: 'divergence', timeframe }] : []
      case 'news': {
        const impact = newsImpacts.find((i) => i === a.impact)
        return impact && within(a.minutes, limits.minutes) ? [{ ...own, kind: 'news', minutes: a.minutes, impact }] : []
      }
      case 'rule': return within(a.percent, limits.used) ? [{ ...own, kind: 'rule', percent: a.percent }] : []
      case 'imbalance': {
        const side = depthSides.find((s) => s === a.side)
        return side && within(a.percent, limits.percent) ? [{ ...own, kind: 'imbalance', side, percent: a.percent, ...(within(a.seconds, limits.seconds) && a.seconds > 0 && { seconds: a.seconds }) }] : []
      }
      case 'indicator': {
        const when = crossings.find((c) => c === a.when)
        if (!timeframe || !isText(a.script) || !isText(a.plot) || !when || !(isNumber(a.than) || isText(a.than))) return []
        const inputs = Object.fromEntries(Object.entries(isRecord(a.inputs) ? a.inputs : {}).filter((x): x is [string, Value] => isValue(x[1])))
        return [{ ...own, kind: 'indicator', timeframe, script: a.script, name: isText(a.name) ? a.name : '', inputs, plot: a.plot, when, than: a.than, digits }]
      }
      default: return []
    }
  }).slice(0, mostAlarms)
}

/** What an alarm on setups has to know of an analysis. */
export interface SetupNow { active: boolean; side: 'buy' | 'sell' | null; score: number; price: number | null; digits: number }
/** What an alarm on the spread has to know. `ratio` is against the usual one, null while that is not known. */
export interface SpreadNow { spread: number | null; ratio: number | null; unit: 'pips' | 'points'; /** The market is open and its quotes come. */ live: boolean }
/** Highs and lows of the analysis, and its last breaks. Times are on the server's clock. */
export interface StructureNow {
  digits: number
  levels: { name: LevelKind; high: boolean; price: number; swept: boolean }[]
  choch: BreakNow | null
  bos: BreakNow | null
}
/** The rest of what an analysis tells an alarm. */
export interface MarketNow {
  /** Those that are open. */
  sessions: SessionName[]
  divergence: 'up' | 'down' | null
  /** Shares of the two losses that are used up, in percent. null: the user set no such limit. */
  used: { day: number | null; whole: number | null }
}
/** Many ticks at one price. Times are on the server's clock. */
export interface TradesNow { time: number; price: number; ticks: number; up: number }
export interface BreakNow { up: boolean; price: number; time: number }
/** A zone of the analysis. */
export interface ZoneNow { kind: 'orderBlock' | 'fairValueGap'; direction: 'up' | 'flat' | 'down'; top: number; bottom: number; time: number }

export type Fired =
  | { kind: 'price'; alarm: PriceAlarm; price: number }
  | { kind: 'line'; alarm: LineAlarm; price: number; line: number }
  | { kind: 'zone'; alarm: ZoneAlarm; price: number; top: number; bottom: number }
  | { kind: 'zones'; alarm: ZonesAlarm; price: number; zone: ZoneNow }
  | { kind: 'indicator'; alarm: IndicatorAlarm; value: number; than: number }
  | { kind: 'setup'; alarm: SetupAlarm; setup: SetupNow }
  | { kind: 'note'; alarm: NoteAlarm; price: number; text: string }
  | { kind: 'spread'; alarm: SpreadAlarm; spread: number; ratio: number; unit: SpreadNow['unit']; /** So long it was already. */ seconds: number }
  | { kind: 'structure'; alarm: StructureAlarm; price: number; up: boolean; digits: number; /** Only for a sweep. */ level: LevelKind | null }
  | { kind: 'imbalance'; alarm: ImbalanceAlarm; bids: number }
  | { kind: 'session'; alarm: SessionAlarm }
  | { kind: 'killzone'; alarm: KillzoneAlarm }
  | { kind: 'trades'; alarm: TradesAlarm; found: TradesNow }
  | { kind: 'divergence'; alarm: DivergenceAlarm; up: boolean }
  | { kind: 'news'; alarm: NewsAlarm; title: string; currency: string; minutes: number }
  | { kind: 'rule'; alarm: RuleAlarm; which: 'day' | 'whole'; percent: number }

export interface Tools {
  /** The alarms live with the charts and layouts. */
  list: () => Alarm[]
  save: (alarms: Alarm[]) => void
  subscribe: (changed: () => void) => () => void
  quote: (symbol: string) => { get: () => Quote | null; subscribe: (changed: () => void) => () => void }
  /** Whether the quote shows the market, not last Friday. */
  fresh: (q: Quote) => boolean
  /** The setup of one chart, also while nobody sees the window, until the returned function runs. */
  setup: (symbol: string, timeframe: Timeframe, got: (now: SetupNow) => void) => () => void
  /** The same for its zones. */
  zones: (symbol: string, timeframe: Timeframe, got: (zones: ZoneNow[]) => void) => () => void
  /** The same for the spread of a symbol. */
  spread: (symbol: string, timeframe: Timeframe, got: (now: SpreadNow) => void) => () => void
  /** The same for highs, lows and breaks. */
  structure: (symbol: string, timeframe: Timeframe, got: (now: StructureNow) => void) => () => void
  /** The same for sessions, divergence and the limits of the user. */
  market: (symbol: string, timeframe: Timeframe, got: (now: MarketNow) => void) => () => void
  /** All time windows that there are for a symbol, now and then, and those that began since the last time. */
  windows: (symbol: string, got: (all: string[], begun: string[]) => void) => () => void
  /** The same for large trades of the last minutes. */
  trades: (symbol: string, got: (now: TradesNow[]) => void) => () => void
  /** The releases that matter for a symbol, now and then. null: the calendar is off. */
  news: (symbol: string, impact: NewsAlarm['impact'], got: (releases: Release[] | null) => void) => () => void
  /** The same for the order book. null: none comes. 'unknown': it is on its way again, which takes a moment. */
  depth: (symbol: string, got: (now: Depth | null | 'unknown') => void) => () => void
  /** The same for candles, from this time on. */
  candles: (symbol: string, timeframe: Timeframe, from: number) => { bars: Bars; end: () => void }
  /** The same for a script, also when the user changes it. `gone`: there is no such script any more. */
  compute: (alarm: IndicatorAlarm, on: { got: (c: Computed) => void; failed: (message: string) => void; gone: () => void }) => () => void
  drawings: { of: (symbol: string) => readonly Drawing[]; subscribe: (changed: () => void) => () => void }
  /** Keeps the quotes of these symbols coming. */
  watch: (symbols: string[]) => void
  tell: (fired: Fired) => void
  now: () => number
}

/** Why an alarm waits: what it was made for is gone, the broker does not give what it needs, or a script fails. */
export type Trouble = { kind: 'gone' } | { kind: 'unavailable' } | { kind: 'noCalendar' } | { kind: 'noLimit' } | { kind: 'error'; message: string }

type Plain<T> = T extends Alarm ? Omit<T, 'id' | 'on'> : never
export type NewAlarm = Plain<Alarm>

/** What makes two alarms the same. */
function identity(a: NewAlarm): string {
  switch (a.kind) {
    case 'price': return JSON.stringify([a.symbol, a.kind, a.price])
    case 'line': return JSON.stringify([a.symbol, a.kind, a.drawing, a.timeframe])
    case 'zone':
    case 'note': return JSON.stringify([a.symbol, a.kind, a.drawing])
    case 'spread': return JSON.stringify([a.symbol, a.kind, a.times])
    case 'structure': return JSON.stringify([a.symbol, a.kind, a.timeframe, a.what, a.way])
    case 'session': return JSON.stringify([a.symbol, a.kind, a.session])
    case 'killzone': return JSON.stringify([a.symbol, a.kind, a.window])
    case 'trades': return JSON.stringify([a.symbol, a.kind, a.ticks])
    case 'news': return JSON.stringify([a.symbol, a.kind, a.minutes, a.impact])
    // The account is the same whatever the symbol.
    case 'rule': return JSON.stringify([a.kind, a.percent])
    case 'imbalance': return JSON.stringify([a.symbol, a.kind, a.side, a.percent, a.seconds ?? 0])
    case 'indicator': return JSON.stringify([a.symbol, a.kind, a.timeframe, a.script, Object.entries(a.inputs).sort(), a.plot, a.when, a.than])
    default: return JSON.stringify([a.symbol, a.kind, a.timeframe])
  }
}
/** The timeframe whose candles an alarm needs all the time. */
export const frameOf = (a: NewAlarm): Timeframe | undefined => ('timeframe' in a ? a.timeframe : ['spread', 'session', 'rule'].includes(a.kind) ? anyFrame : undefined)
const marketOf = (a: NewAlarm) => {
  const timeframe = frameOf(a)
  return timeframe ? `${a.symbol}|${timeframe}` : null
}
const needsQuotes = (a: Alarm) => ['price', 'line', 'zone', 'zones', 'note'].includes(a.kind)

const side = (price: number, top: number, bottom: number) => (price > top ? 1 : price < bottom ? -1 : 0)

/** The alarm that fits a drawing. A horizontal line is a price. null if nothing fits. */
export function alarmOn({ id, kind, points }: Drawing, symbol: string, timeframe: Timeframe, digits: number): NewAlarm | null {
  if (kind === 'horizontal') return { kind: 'price', symbol, digits, price: Number(points[0]!.price.toFixed(digits)), rises: null }
  if (isLine(kind)) return { kind: 'line', symbol, timeframe, digits, drawing: id, what: kind, rises: null }
  if (isNote(kind)) return { kind: 'note', symbol, digits, drawing: id, what: kind, rises: null }
  return isZone(kind) ? { kind: 'zone', symbol, digits, drawing: id, what: kind } : null
}

/** Where a line last crossed another on a complete candle after `last`. */
export function crossed(a: ArrayLike<number | null>, b: ArrayLike<number | null> | number, times: ArrayLike<number>, when: Crossing, last: number): number | null {
  let found: number | null = null
  const than = (i: number) => (typeof b === 'number' ? b : (b[i] ?? NaN))
  // The last candle is still running.
  for (let i = times.length - 2; i > 0 && times[i]! > last; i--) {
    const [a0, a1, b0, b1] = [a[i - 1] ?? NaN, a[i] ?? NaN, than(i - 1), than(i)]
    const up = a0 <= b0 && a1 > b1
    const down = a0 >= b0 && a1 < b1
    if ((up && when !== 'below') || (down && when !== 'above')) {
      found = i
      break
    }
  }
  return found
}

/** What these look for depends on how the user lets the program read the candles. */
const byReading: ReadonlySet<Alarm['kind']> = new Set(['setup', 'zones', 'structure', 'divergence', 'session', 'trades'])

/** Checks the alarms while somebody is signed in. */
export class Alarms {
  private running = new Map<string, { alarm: Alarm; end: () => void }>()
  private known: ((symbol: string) => boolean) | null = null
  private watched = ''
  private troubles = new Map<string, Trouble>()
  private listeners = new Set<() => void>()
  private version = 0
  private held = 0
  /** The candle in which an alarm told something last. */
  private candles = new Map<string, number>()

  constructor(private tools: Tools) {}

  /** Tells when `trouble` changed. */
  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  snapshot = () => this.version
  trouble = (id: string): Trouble | null => this.troubles.get(id) ?? null

  /** `known` tells which symbols this broker has. Others wait for theirs. */
  start(known: (symbol: string) => boolean): () => void {
    this.known = known
    this.watched = ''
    const off = this.tools.subscribe(this.sync)
    // Quotes may never come, so it does not wait for them.
    const timer = setInterval(this.expire, expiryEvery)
    this.expire()
    this.sync()
    return () => {
      off()
      clearInterval(timer)
      this.known = null
      for (const r of this.running.values()) r.end()
      this.running.clear()
    }
  }

  /**
   * Leaves out the alarms on what the analysis finds until the returned function
   * runs. Then they begin anew: what a different reading of the same candles
   * finds is not news.
   */
  hold = () => {
    this.held++
    if (this.known) this.sync()
    return () => {
      this.held--
      if (this.known) this.sync()
    }
  }

  /** Asks for the quotes once more, for a new connection. */
  renew = () => {
    this.watched = ''
    if (this.known) this.sync()
  }

  /** Whether there is room for it. */
  room = (symbol = '', timeframe?: Timeframe) => {
    const all = this.tools.list()
    if (all.length >= mostAlarms) return false
    const market = timeframe ? `${symbol}|${timeframe}` : null
    if (market === null) return true
    const markets = new Set(all.map(marketOf).filter((m) => m !== null))
    return markets.has(market) || markets.size < mostMarkets
  }

  /** Whether it was added, or was there already and is on now. */
  add(alarm: NewAlarm): boolean {
    const same = this.tools.list().find((a) => identity(a) === identity(alarm))
    if (same) {
      this.replace(same.id, (a) => this.aimed({ ...withoutEnd(a), ...alarm, id: a.id, on: true } as Alarm))
      return true
    }
    if (!this.room(alarm.symbol, frameOf(alarm))) return false
    this.tools.save([...this.tools.list(), this.aimed({ ...alarm, id: crypto.randomUUID(), on: true } as Alarm)])
    return true
  }

  remove(id: string) {
    this.tools.save(this.tools.list().filter((a) => a.id !== id))
  }

  /** An end that is over does not come back with it. */
  turn(id: string, on: boolean) {
    this.replace(id, (a) => (on ? this.aimed({ ...(this.over(a) ? withoutEnd(a) : a), on }) : { ...a, on }))
  }

  /** null: it never ends. */
  setEnd(id: string, until: number | null) {
    this.replace(id, (a) => ({ ...withoutEnd(a), ...(until !== null && { until }) }))
  }

  /** Changes what the user adds to an alarm. `undefined` removes it. */
  adjust(id: string, part: { note?: string | undefined; by?: Partial<Ways> | undefined; often?: Often | undefined; mute?: number | undefined }) {
    this.replace(id, (a) => Object.fromEntries(Object.entries({ ...a, ...part, ...('note' in part && { note: part.note?.trim().slice(0, longestNote) || undefined }) }).filter(([, v]) => v !== undefined)) as unknown as Alarm)
  }

  over = (a: Alarm) => a.until !== undefined && a.until <= this.tools.now()

  private replace(id: string, change: (a: Alarm) => Alarm) {
    this.tools.save(this.tools.list().map((a) => (a.id === id ? change(a) : a)))
  }

  private expire = () => {
    const list = this.tools.list()
    if (list.some((a) => a.on && this.over(a))) this.tools.save(list.map((a) => (a.on && this.over(a) ? { ...a, on: false } : a)))
  }

  private report(id: string, trouble: Trouble | null) {
    const before = this.trouble(id)
    if (JSON.stringify(before) === JSON.stringify(trouble)) return
    if (trouble) this.troubles.set(id, trouble)
    else this.troubles.delete(id)
    this.version++
    this.listeners.forEach((f) => f())
  }

  private tell(fired: Fired) {
    const { alarm } = fired
    if (this.over(alarm)) return this.expire()
    if (alarm.mute !== undefined && alarm.mute > this.tools.now()) return
    if (alarm.often === 'candle') {
      const candle = Math.floor(this.tools.now() / stepOf(frameOf(alarm) ?? anyFrame))
      if (this.candles.get(alarm.id) === candle) return
      this.candles.set(alarm.id, candle)
    }
    if (alarm.often === 'once') this.replace(alarm.id, (a) => ({ ...a, on: false }))
    this.tools.tell(fired)
  }

  /** An alarm waits for the price from the side where it is now. */
  private aimed(a: Alarm): Alarm {
    if (a.kind === 'line' || a.kind === 'note') return { ...a, rises: null }
    if (a.kind !== 'price') return a
    const q = this.tools.quote(a.symbol).get()
    return { ...a, rises: q && q.bid > 0 && this.tools.fresh(q) ? q.bid < a.price : null }
  }

  private sync = () => {
    const all = this.tools.list()
    const wanted = new Map(all.filter((a) => a.on && this.known?.(a.symbol) && !(this.held && byReading.has(a.kind))).map((a) => [a.id, a]))
    for (const [id, r] of this.running) {
      const next = wanted.get(id)
      if (next === r.alarm) continue
      r.end()
      this.running.delete(id)
    }
    for (const id of this.troubles.keys()) if (!wanted.has(id)) this.report(id, null)
    const symbols = [...new Set([...wanted.values()].filter(needsQuotes).map((a) => a.symbol))].sort()
    if (symbols.join() !== this.watched) {
      this.watched = symbols.join()
      this.tools.watch(symbols)
    }
    for (const [id, alarm] of wanted) {
      if (this.running.has(id)) continue
      const own = { alarm, end: () => {} }
      this.running.set(id, own)
      own.end = this.follow(alarm)
      // It can be over with the very first quote.
      if (this.running.get(id) !== own) own.end()
    }
  }

  private follow(a: Alarm): () => void {
    switch (a.kind) {
      case 'price': return this.followPrice(a)
      case 'setup': return this.followSetup(a)
      case 'line': return this.followLine(a)
      case 'zone': return this.followZone(a)
      case 'zones': return this.followZones(a)
      case 'indicator': return this.followIndicator(a)
      case 'note': return this.followNote(a)
      case 'spread': return this.followSpread(a)
      case 'structure': return this.followStructure(a)
      case 'imbalance': return this.followImbalance(a)
      case 'session': return this.followSession(a)
      case 'killzone': return this.followKillzone(a)
      case 'trades': return this.followTrades(a)
      case 'divergence': return this.followDivergence(a)
      case 'news': return this.followNews(a)
      case 'rule': return this.followRule(a)
    }
  }

  /** Every quote that shows the market, beginning with the last one. */
  private quotes(symbol: string, got: (bid: number) => void): { check: () => void; end: () => void } {
    const cell = this.tools.quote(symbol)
    const check = () => {
      const q = cell.get()
      if (q && q.bid > 0 && this.tools.fresh(q)) got(q.bid)
    }
    return { check, end: cell.subscribe(check) }
  }

  private followPrice(alarm: PriceAlarm): () => void {
    const { check, end } = this.quotes(alarm.symbol, (bid) => {
      const change = (part: Partial<PriceAlarm>) => this.replace(alarm.id, () => ({ ...alarm, ...part }))
      if (alarm.rises === null) return change({ rises: bid < alarm.price })
      if (alarm.rises ? bid < alarm.price : bid > alarm.price) return
      change({ on: false })
      this.tell({ kind: 'price', alarm, price: bid })
    })
    check()
    return end
  }

  /** Follows a drawing. `moved` runs when it lies elsewhere and the user has let go of it. */
  private drawing(alarm: LineAlarm | ZoneAlarm | NoteAlarm, moved: () => void): { get: () => Drawing | null; end: () => void } {
    const { drawings } = this.tools
    const find = () => drawings.of(alarm.symbol).find((d) => d.id === alarm.drawing)
    const placeOf = (d: Drawing | undefined) => JSON.stringify(d?.points)
    let place = placeOf(find())
    let timer: ReturnType<typeof setTimeout> | undefined
    const look = () => {
      const d = find()
      this.report(alarm.id, d ? null : { kind: 'gone' })
      if (placeOf(d) === place) return
      place = placeOf(d)
      clearTimeout(timer)
      timer = setTimeout(() => {
        timer = undefined
        moved()
      }, settling)
    }
    look()
    const off = drawings.subscribe(look)
    return {
      get: () => (timer === undefined ? (find() ?? null) : null),
      end: () => {
        off()
        clearTimeout(timer)
      },
    }
  }

  private followLine(alarm: LineAlarm): () => void {
    const { drawings, candles } = this.tools
    const change = (part: Partial<LineAlarm>) => this.replace(alarm.id, () => ({ ...alarm, ...part }))
    const points = drawings.of(alarm.symbol).find((d) => d.id === alarm.drawing)?.points ?? []
    // A new place is a new alarm, which also loads the candles it needs.
    const drawing = this.drawing(alarm, () => change({ rises: null }))
    const market = candles(alarm.symbol, alarm.timeframe, Math.min(...points.map((p) => p.time)))
    const quotes = this.quotes(alarm.symbol, (bid) => {
      const d = drawing.get()
      const prices = d && pricesOf(d, market.bars, alarm.timeframe)
      if (!prices) return
      if (alarm.rises?.length !== prices.length) return change({ rises: prices.map((p) => bid < p) })
      const at = prices.findIndex((p, i) => (alarm.rises![i] ? bid >= p : bid <= p))
      if (at < 0) return
      change({ on: false })
      this.tell({ kind: 'line', alarm, price: bid, line: prices[at]! })
    })
    quotes.check()
    return () => {
      quotes.end()
      drawing.end()
      market.end()
    }
  }

  /** Returns what to call with each price. It tells when the price comes in, or jumps across. */
  private entering(enters: (bid: number) => void): { at: (bid: number, top: number, bottom: number) => void; forget: () => void } {
    let before: number | null = null
    let last = -Infinity
    return {
      at: (bid, top, bottom) => {
        const now = side(bid, top, bottom)
        const comes = before !== null && before !== 0 && now !== before
        before = now
        if (now === 0 || comes) {
          const news = comes && this.tools.now() - last >= quiet
          last = this.tools.now()
          if (news) enters(bid)
        }
      },
      forget: () => void (before = null),
    }
  }

  private followZone(alarm: ZoneAlarm): () => void {
    const zone = { top: 0, bottom: 0 }
    const entering = this.entering((price) => this.tell({ kind: 'zone', alarm, price, ...zone }))
    const drawing = this.drawing(alarm, entering.forget)
    const quotes = this.quotes(alarm.symbol, (bid) => {
      const d = drawing.get()
      const edges = d && edgesOf(d)
      if (!edges) return
      Object.assign(zone, { top: edges.top, bottom: edges.bottom })
      entering.at(bid, edges.top, edges.bottom)
    })
    quotes.check()
    return () => {
      quotes.end()
      drawing.end()
    }
  }

  private followNote(alarm: NoteAlarm): () => void {
    const change = (part: Partial<NoteAlarm>) => this.replace(alarm.id, () => ({ ...alarm, ...part }))
    const drawing = this.drawing(alarm, () => change({ rises: null }))
    const quotes = this.quotes(alarm.symbol, (bid) => {
      const d = drawing.get()
      if (!d) return
      // A speech bubble means the point that it shows at.
      const { price } = d.points[0]!
      if (alarm.rises === null) return change({ rises: bid < price })
      if (alarm.rises ? bid < price : bid > price) return
      change({ on: false })
      this.tell({ kind: 'note', alarm, price: bid, text: d.text })
    })
    quotes.check()
    return () => {
      quotes.end()
      drawing.end()
    }
  }

  /** Returns what to call with each value. It tells when one comes over its limit, and again only after it was below `rest`. */
  private exceeding(enough: number, rest: number, over: () => void): (value: number) => void {
    let is: boolean | null = null
    let last = -Infinity
    return (value) => {
      if (value < enough) return void (value < rest && (is = false))
      // What was there from the start is news too: nobody sees the spread of another symbol.
      if (is === true) return
      is = true
      if (this.tools.now() - last < quiet) return
      last = this.tools.now()
      over()
    }
  }

  private followSpread(alarm: SpreadAlarm): () => void {
    let now: SpreadNow
    let since: number | null = null
    const lasted = () => (since === null ? 0 : Math.round((this.tools.now() - since) / 1000))
    // The analysis notes a wide spread in the same way.
    const check = this.exceeding(alarm.times, 0.75 * alarm.times, () => this.tell({ kind: 'spread', alarm, spread: now.spread!, ratio: now.ratio!, unit: now.unit, seconds: lasted() }))
    const look = () => {
      if (!now?.live || now.spread === null || now.ratio === null) return
      const wide = now.ratio >= alarm.times
      since = wide ? (since ?? this.tools.now()) : null
      if (!wide || lasted() >= (alarm.seconds ?? 0)) check(now.ratio)
    }
    const end = this.tools.spread(alarm.symbol, anyFrame, (next) => {
      now = next
      look()
    })
    // While the answer stays the same, only the time goes on.
    const timer = alarm.seconds ? setInterval(look, 1000) : undefined
    return () => {
      clearInterval(timer)
      end()
    }
  }

  private followImbalance(alarm: ImbalanceAlarm): () => void {
    // Few steps tip back and forth all the time, so it counts only once a side stays strong.
    let bids: number
    // Each side has a limit of its own: from one straight to the other is what the user waits for.
    const sides = (alarm.side === 'both' ? (['bid', 'ask'] as const) : [alarm.side]).map((side) => ({
      side, since: null as number | null,
      check: this.exceeding(alarm.percent, (alarm.percent + 50) / 2, () => this.tell({ kind: 'imbalance', alarm, bids })),
    }))
    const look = () => {
      for (const x of sides) {
        const share = x.side === 'bid' ? bids : 100 - bids
        x.since = share < alarm.percent ? null : (x.since ?? this.tools.now())
        if (x.since === null || this.tools.now() - x.since >= (alarm.seconds ?? 0) * 1000) x.check(share)
      }
    }
    const end = this.tools.depth(alarm.symbol, (book) => {
      if (book !== 'unknown') this.report(alarm.id, book ? null : { kind: 'unavailable' })
      const share = book && book !== 'unknown' ? bidShare(book) : null
      if (share === null) {
        for (const x of sides) x.since = null
        return
      }
      bids = share
      look()
    })
    // While the book stays the same, only the time goes on.
    const timer = alarm.seconds ? setInterval(() => sides.some((x) => x.since !== null) && look(), 1000) : undefined
    return () => {
      clearInterval(timer)
      end()
    }
  }

  private followSession(alarm: SessionAlarm): () => void {
    let before: boolean | null = null
    return this.tools.market(alarm.symbol, anyFrame, ({ sessions }) => {
      const open = sessions.includes(alarm.session)
      if (open && before === false) this.tell({ kind: 'session', alarm })
      before = open
    })
  }

  private followKillzone(alarm: KillzoneAlarm): () => void {
    return this.tools.windows(alarm.symbol, (all, begun) => {
      this.report(alarm.id, all.includes(alarm.window) ? null : { kind: 'gone' })
      if (begun.includes(alarm.window)) this.tell({ kind: 'killzone', alarm })
    })
  }

  private followDivergence(alarm: DivergenceAlarm): () => void {
    let before: MarketNow['divergence'] | undefined
    let last = -Infinity
    return this.tools.market(alarm.symbol, alarm.timeframe, ({ divergence }) => {
      if (before !== undefined && divergence !== null && divergence !== before && this.tools.now() - last >= quiet) {
        last = this.tools.now()
        this.tell({ kind: 'divergence', alarm, up: divergence === 'up' })
      }
      before = divergence
    })
  }

  private followRule(alarm: RuleAlarm): () => void {
    let used: MarketNow['used']
    const check = (['day', 'whole'] as const).map((which) => ({ which, next: this.exceeding(alarm.percent, alarm.percent - 5, () => this.tell({ kind: 'rule', alarm, which, percent: used[which]! })) }))
    return this.tools.market(alarm.symbol, anyFrame, (now) => {
      used = now.used
      this.report(alarm.id, used.day === null && used.whole === null ? { kind: 'noLimit' } : null)
      for (const c of check) if (used[c.which] !== null) c.next(used[c.which]!)
    })
  }

  private followTrades(alarm: TradesAlarm): () => void {
    /** What the first look finds happened before. */
    let last: number | null = null
    let told = -Infinity
    return this.tools.trades(alarm.symbol, (all) => {
      const from = last
      const large = all.filter((t) => t.ticks >= alarm.ticks)
      last = Math.max(last ?? 0, ...all.map((t) => t.time))
      const news = from === null ? undefined : large.filter((t) => t.time > from).sort((a, b) => b.ticks - a.ticks)[0]
      // Its ticks go on for a few seconds, and it should not tell of each one.
      if (!news || this.tools.now() - told < 15_000) return
      told = this.tools.now()
      this.tell({ kind: 'trades', alarm, found: news })
    })
  }

  private followNews(alarm: NewsAlarm): () => void {
    const told = new Set<string>()
    return this.tools.news(alarm.symbol, alarm.impact, (releases) => {
      this.report(alarm.id, releases ? null : { kind: 'noCalendar' })
      for (const r of releases ?? []) {
        const left = r.at - this.tools.now()
        const key = `${r.at} ${r.currency} ${r.title}`
        if (left <= 0 || left > alarm.minutes * 60_000 || told.has(key)) continue
        told.add(key)
        this.tell({ kind: 'news', alarm, title: r.title, currency: r.currency, minutes: Math.max(1, Math.round(left / 60_000)) })
      }
    })
  }

  private followStructure(alarm: StructureAlarm): () => void {
    const fits = (up: boolean) => alarm.way === undefined || (alarm.way === 'up') === up
    if (alarm.what !== 'sweep') {
      const { what } = alarm
      let last: number | null = null
      return this.tools.structure(alarm.symbol, alarm.timeframe, (now) => {
        const found = now[what]
        const news = last !== null && found !== null && found.time > last
        last = Math.max(last ?? 0, found?.time ?? 0)
        if (news && fits(found.up)) this.tell({ kind: 'structure', alarm, price: found.price, up: found.up, digits: now.digits, level: null })
      })
    }
    // Only a level that was seen before it was swept: others come and go with the candles.
    let whole = new Set<string>()
    return this.tools.structure(alarm.symbol, alarm.timeframe, ({ levels, digits }) => {
      const keyOf = (l: StructureNow['levels'][number]) => `${l.name}|${l.high}|${l.price}`
      const news = levels.filter((l) => l.swept && whole.has(keyOf(l)))
      whole = new Set(levels.filter((l) => !l.swept).map(keyOf))
      // Below a low it swept the stops of buyers, and then it should rise.
      for (const l of news) if (fits(!l.high)) this.tell({ kind: 'structure', alarm, price: l.price, up: !l.high, digits, level: l.name })
    })
  }

  private followZones(alarm: ZonesAlarm): () => void {
    let zones: { zone: ZoneNow; entering: ReturnType<Alarms['entering']> }[] = []
    const keyOf = (z: ZoneNow) => `${z.kind}|${z.direction}|${z.time}`
    const quotes = this.quotes(alarm.symbol, (bid) => zones.forEach((z) => z.entering.at(bid, z.zone.top, z.zone.bottom)))
    const end = this.tools.zones(alarm.symbol, alarm.timeframe, (now) => {
      const before = new Map(zones.map((z) => [keyOf(z.zone), z]))
      zones = now.map((zone) => {
        const old = before.get(keyOf(zone))
        // One that shrank because the price was in it stays the same.
        if (old) return Object.assign(old, { zone })
        const own = { zone, entering: this.entering((price) => this.tell({ kind: 'zones', alarm, price, zone: own.zone })) }
        return own
      })
      quotes.check()
    })
    return () => {
      quotes.end()
      end()
    }
  }

  private followIndicator(alarm: IndicatorAlarm): () => void {
    let last: number | null = null
    const gone = () => this.report(alarm.id, { kind: 'gone' })
    const failed = (message: string) => this.report(alarm.id, { kind: 'error', message })
    const got = ({ times, close, plots }: Computed) => {
      const line = (name: string) => (name === closing ? close : (plots.find((p) => p.title === name) ?? plots.find((p) => p.title === titleNow(alarm.script, name)))?.values)
      const [a, b] = [line(alarm.plot), typeof alarm.than === 'number' ? alarm.than : line(alarm.than)]
      if (a === undefined || b === undefined) return gone()
      this.report(alarm.id, null)
      if (times.length < 2) return
      // What the first run finds happened before.
      const at = last === null ? null : crossed(a, b, times, alarm.when, last)
      last = times[times.length - 2]!
      if (at !== null) this.tell({ kind: 'indicator', alarm, value: a[at]!, than: typeof b === 'number' ? b : b[at]! })
    }
    return this.tools.compute(alarm, { got, failed, gone })
  }

  private followSetup(alarm: SetupAlarm): () => void {
    let before: SetupNow | null = null
    let last: { side: SetupNow['side']; at: number } | null = null
    return this.tools.setup(alarm.symbol, alarm.timeframe, (setup) => {
      const at = this.tools.now()
      // What was there from the start is on the page already.
      const begins = before !== null && setup.active && (!before.active || before.side !== setup.side)
      if (begins && (!last || last.side !== setup.side || at - last.at >= quiet)) this.tell({ kind: 'setup', alarm, setup })
      if (setup.active) last = { side: setup.side, at }
      else if (before?.active) last = { side: before.side, at }
      before = setup
    })
  }
}

function withoutEnd(a: Alarm): Alarm {
  const { until: _, ...rest } = a
  return rest as Alarm
}
