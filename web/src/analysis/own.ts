import type { InputSpec, Value } from '../pine/protocol'
import type { Script } from '../pine/library'
import { groups } from '../markets/figures'
import { w as markets } from '../markets/words'
import { zones as clocks } from '../chart/zone'
import type { Timeframe } from '../core/feed'
import { usualSteps } from '../alarms/depth'
import type { HeatFilter } from '../depth/book'
import { filterText, rangeText, w as depth } from '../depth/words'
import type { Anchor } from './studies'
import { inputsFor, isBuiltIn, readSpans, spansOf, usualText } from './windows'
import { number, ownWords as w, spanNames } from './words'

// The indicators that the program itself draws: what they are called, what can
// be set, and which of them a chart has. Everything else is Pine Script.

export const ownIds = ['structure', 'levels', 'sessions', 'orderBlocks', 'gaps', 'ote', 'ema', 'vwap', 'profile', 'atrBands', 'volume', 'delta', 'dots', 'absorption', 'sweeps', 'anchored', 'us10y', 'cot', 'divergences', 'barriers', 'heatmap', 'tracker', 'imbalance'] as const
export type OwnId = (typeof ownIds)[number]

/** Those with an area of their own below the candles. They need no analysis. */
export const paneIds = ['us10y', 'cot', 'tracker', 'imbalance'] as const satisfies OwnId[]
export type PaneId = (typeof paneIds)[number]
export const isPane = (id: OwnId): id is PaneId => (paneIds as readonly OwnId[]).includes(id)

/** Those that show the order book. They ask no analysis, and the replay has no book. */
export const bookIds = ['heatmap', 'tracker', 'imbalance'] as const satisfies OwnId[]
export type BookId = (typeof bookIds)[number]
export const isBook = (id: OwnId): id is BookId => (bookIds as readonly OwnId[]).includes(id)
/** Those that show what an authority publishes. They know nothing of the future, so the replay has them too. */
export const isPublished = (id: OwnId) => isPane(id) && !isBook(id)

/** One of them on a chart. Only what differs from the standard is kept. */
export interface Own { id: OwnId; hidden?: true; inputs?: Record<string, Value> }

/** How the window shows one that is no plain field. Everywhere else it is what its type tells. */
export interface OwnSpec extends InputSpec { look?: 'frames' | 'sides' | 'slider' | 'anchor' | 'bands' | 'none'; unit?: string }

/** Those whose zones can be drawn in any chart. */
export const zoneFrames = ['M5', 'M15', 'H1', 'H4', 'D1'] as const satisfies Timeframe[]
/** What is stored as one text, in the usual order. Empty: that of the chart. */
export const framesOf = (value: unknown): (typeof zoneFrames)[number][] => {
  const names = String(value ?? '').split(',').map((x) => x.trim())
  return zoneFrames.filter((f) => names.includes(f))
}

const toggle = (key: string, title: string, defval = true): InputSpec => ({ key, title, type: 'bool', defval })
const whole = (key: string, title: string, defval: number, min: number, max: number): InputSpec => ({ key, title, type: 'int', defval, min, max })
const part = (key: string, title: string, defval: number): InputSpec => ({ key, title, type: 'float', defval, min: 1, max: 99, step: 0.5 })
const zones: OwnSpec[] = [
  { key: 'frames', title: w.frames, type: 'string', defval: '', look: 'frames', tooltip: w.framesHint }, whole('most', w.mostEach, 5, 1, 5), { ...whole('strength', w.strength, 1, 1, 10), unit: w.ofTen },
  toggle('untouched', w.untouched, false), toggle('labels', w.labelsStrength),
]

/** By what is shown and stored, the same in all languages. */
export const anchors: Record<string, Anchor> = {
  'Swing Low': { at: 'swingLow' }, 'Swing High': { at: 'swingHigh' }, Asia: { at: 'session', session: 'asia' }, London: { at: 'session', session: 'london' }, 'New York': { at: 'session', session: 'newYork' },
}
/** Those that need a time: of the last important release, and of a candle that the user clicked. */
export const News = 'News'
export const Free = 'Free'

/** What can be set. The keys are stored, so they stay as they are. */
export const specs: Record<OwnId, OwnSpec[]> = {
  structure: [toggle('swings', 'Swings'), toggle('breaks', 'BOS / CHoCH'), toggle('premium', 'Premium / Discount', false)],
  levels: [toggle('day', w.day), toggle('week', w.week), toggle('equal', 'Equal Highs / Lows')],
  sessions: [
    toggle('asia', 'Asia'), toggle('london', 'London'), toggle('newYork', 'New York'),
    { key: 'windows', title: w.windows, tooltip: w.windowsHint, type: 'string', defval: usualText },
    { key: 'zone', title: w.zone, type: 'string', defval: 'America/New_York', options: clocks.filter((z) => z !== 'server' && z !== 'local') },
    toggle('extend', w.extend), toggle('recent', w.recent), toggle('notify', w.notify, false),
  ],
  orderBlocks: zones,
  gaps: zones,
  ote: [part('from', w.oteFrom, 62), part('middle', w.oteMiddle, 70.5), part('to', w.oteTo, 79), toggle('half', w.oteHalf), toggle('move', w.oteMove)],
  ema: [toggle('ema50', w.shortAverage), toggle('ema200', w.longAverage)],
  vwap: [],
  profile: [toggle('day', w.today), toggle('session', 'Session', false)],
  atrBands: [],
  volume: [whole('height', w.height, 16, 5, 50)],
  delta: [],
  dots: [{ ...toggle('split', w.split, false), look: 'sides' }, { ...whole('from', w.fromTicks, 1, 1, 100_000), unit: 'Ticks' }, { ...whole('seconds', w.gather, 0, 0, 3600), tooltip: w.gatherHint, unit: w.seconds }, { ...whole('size', w.size, 100, 50, 200), look: 'slider', unit: '%' }, toggle('largest', w.largest, false), toggle('numbers', w.numbers, false)],
  absorption: [whole('most', w.most, 10, 1, 50), toggle('labels', w.labels)],
  anchored: [{ key: 'anchor', title: w.anchor, type: 'string', defval: 'Swing Low', options: [...Object.keys(anchors), News, Free], look: 'anchor' }, { ...whole('time', '', 0, 0, Number.MAX_SAFE_INTEGER), look: 'none' }, { ...toggle('one', w.band(1)), look: 'bands' }, { ...toggle('two', w.band(2)), look: 'none' }],
  sweeps: [whole('most', w.most, 10, 1, 50), toggle('labels', w.labels)],
  us10y: [toggle('steps', markets.pane.steps, false)],
  cot: [
    { key: 'group', title: markets.pane.group, type: 'string', defval: 'speculators', options: [...groups], names: markets.cot.groups },
    { key: 'side', title: markets.pane.side, type: 'string', defval: 'first', options: ['first', 'second'], names: markets.pane.sides },
  ],
  divergences: [toggle('delta', 'Delta'), toggle('volume', w.names.volume), toggle('rsi', 'RSI', false), whole('most', w.most, 3, 1, 50), toggle('labels', w.labels)],
  heatmap: [
    { ...whole('only', depth.filter.only, 100, 1, 100), unit: '%', tooltip: depth.filter.onlyHint }, { ...whole('minutes', depth.filter.minutes, 0, 0, 60), unit: depth.filter.unit, tooltip: depth.filter.minutesHint },
    { ...toggle('gone', depth.filter.gone), tooltip: depth.filter.goneHint }, { ...toggle('contrast', depth.filter.contrast), tooltip: depth.filter.contrastHint }, toggle('walls', depth.walls.show),
  ],
  tracker: [
    { key: 'from', title: depth.tracker.from, type: 'float', defval: 0, min: 0, max: 1e12, tooltip: depth.tracker.hint }, { key: 'to', title: depth.tracker.to, type: 'float', defval: 0, min: 0, max: 1e12, tooltip: depth.tracker.hint },
  ],
  imbalance: [{ ...whole('steps', depth.imbalance.steps, usualSteps, 1, 50), tooltip: depth.imbalance.hint }],
  barriers: [whole('most', w.most, 4, 1, 50), toggle('apart', w.apart), toggle('labels', w.labels)],
}

/** Those that ask for a study of their own, and how often. */
export const studied = { delta: 5000, dots: 5000, absorption: 30_000, sweeps: 30_000, anchored: 30_000, divergences: 30_000, barriers: 30_000 } as const satisfies Partial<Record<OwnId, number>>
export type StudiedId = keyof typeof studied
export const isStudied = (id: OwnId): id is StudiedId => id in studied
/** What they show is guessed from ticks and candles, as no broker tells who bought and who sold. */
export const isGuessed = ({ id, hidden }: Own) => !hidden && (id === 'delta' || id === 'dots' || id === 'absorption')

const mark = 'lumen:'
/** As the library lists them. They have no source. */
export const ownLibrary: Script[] = ownIds.map((id) => ({ id: mark + id, name: w.library[id] ?? w.names[id], hint: w.hints[id], source: '' }))
/** The one behind an id of the library. */
export const ownOf = (script: string): OwnId | null => (script.startsWith(mark) && ownIds.find((id) => mark + id === script)) || null
export const scriptOf = (id: OwnId) => mark + id

export const inputsOf = (x: Own): Record<string, Value> => Object.fromEntries(specs[x.id].map((s) => [s.key, x.inputs?.[s.key] ?? s.defval]))

/** What the heatmap leaves out. */
export const filterOf = (inputs: Record<string, Value>): HeatFilter => ({ only: Number(inputs.only), minutes: Number(inputs.minutes), gone: inputs.gone === true, contrast: inputs.contrast === true })

/** With what differs from the standard and nothing else. */
export function own(id: OwnId, inputs: Record<string, unknown> = {}, hidden = false): Own {
  const kept = specs[id].flatMap((s): [string, Value][] => {
    let value = inputs[s.key]
    if (s.options && !s.options.includes(value as string)) return []
    if (id === 'sessions' && s.key === 'windows' && typeof value === 'string') value = String(inputsFor(readSpans(value)).windows)
    if (typeof value !== typeof s.defval || value === s.defval) return []
    if (typeof value === 'number' && !((s.type === 'float' ? Number.isFinite(value) : Number.isInteger(value)) && value >= s.min! && value <= s.max!)) return []
    if (s.look === 'frames') return framesOf(value).length ? [[s.key, framesOf(value).join()]] : []
    return [[s.key, value as Value]]
  })
  return { id, ...(hidden && { hidden: true as const }), ...(kept.length > 0 && { inputs: Object.fromEntries(kept) }) }
}

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)

/** Takes what it understands, each only once. null if it is no list. */
export function readOwn(value: unknown): Own[] | null {
  if (!Array.isArray(value)) return null
  const found = new Map<OwnId, Own>()
  for (const x of value) {
    const id = isRecord(x) && ownIds.find((id) => id === x.id)
    if (id && !found.has(id)) found.set(id, own(id, isRecord(x.inputs) ? x.inputs : {}, x.hidden === true))
  }
  return [...found.values()]
}

/** What was shown in all charts alike until each got its own indicators. Files and AIs still use these names. */
export interface Shown {
  ema: boolean
  vwap: boolean
  previousDay: boolean
  asia: boolean
  sessions: boolean
  orderBlocks: boolean
  gaps: boolean
  pools: boolean
  swings: boolean
  breaks: boolean
  premium: boolean
  profile: boolean
  sessionProfile: boolean
  atrBands: boolean
}

export const standard: Shown = {
  ema: true, vwap: true, previousDay: true, asia: true, sessions: true, orderBlocks: true, gaps: true, pools: true,
  swings: true, breaks: true, premium: false, profile: true, sessionProfile: false, atrBands: false,
}

/** Which inputs each of the old names stands for. None: the indicator as a whole. */
const old: Record<keyof Shown, [OwnId, ...string[]]> = {
  ema: ['ema'], vwap: ['vwap'], previousDay: ['levels', 'day'], pools: ['levels', 'week', 'equal'], asia: ['sessions', 'asia'], sessions: ['sessions', 'london', 'newYork'],
  orderBlocks: ['orderBlocks'], gaps: ['gaps'], swings: ['structure', 'swings'], breaks: ['structure', 'breaks'], premium: ['structure', 'premium'],
  profile: ['profile', 'day'], sessionProfile: ['profile', 'session'], atrBands: ['atrBands'],
}
const oldNames = Object.keys(old) as (keyof Shown)[]

/** A list in the old names. What is hidden is not shown. */
export function toShown(list: readonly Own[]): { shown: Shown; blocks: number } {
  const seen = new Map(list.filter((x) => !x.hidden).map((x) => [x.id, inputsOf(x)]))
  const shown = Object.fromEntries(oldNames.map((name) => {
    const [id, ...keys] = old[name]
    const inputs = seen.get(id)
    return [name, inputs !== undefined && (keys.length === 0 || keys.some((k) => inputs[k] === true))]
  })) as unknown as Shown
  return { shown, blocks: Math.max(3, Number(seen.get('orderBlocks')?.most ?? 5)) }
}

/** Changes a list by the old names. Those that are not named stay as they are. */
export function withShown(list: readonly Own[], shown: Partial<Shown>, blocks?: number): Own[] {
  let next = [...list]
  for (const id of ownIds) {
    const names = oldNames.filter((name) => old[name][0] === id && shown[name] !== undefined)
    if (names.length === 0) continue
    const at = next.find((x) => x.id === id)
    // One that is not there, or not to be seen, begins with nothing.
    const inputs: Record<string, Value> = at && !at.hidden ? inputsOf(at) : { ...(at && inputsOf(at)), ...Object.fromEntries(oldNames.filter((n) => old[n][0] === id).flatMap((n) => old[n].slice(1).map((k) => [k, false]))) }
    for (const name of names) for (const key of old[name].slice(1)) inputs[key] = shown[name]!
    const on = old[names[0]!].length === 1 ? shown[names[0]!]! : id === 'sessions' ? spansOf(inputs).some((s) => s.draw !== 'off') : oldNames.some((n) => old[n][0] === id && old[n].slice(1).some((key) => inputs[key] === true))
    if (!on) next = next.filter((x) => x.id !== id)
    else if (at) next = next.map((x) => (x === at ? own(id, inputs) : x))
    else next.push(own(id, inputs))
  }
  if (blocks !== undefined) next = next.map((x) => (x.id === 'orderBlocks' ? own(x.id, { ...x.inputs, most: blocks }, x.hidden) : x))
  return next
}

/** The indicators that every chart had before, with the volume that was always there. */
export const fromShown = (shown: Shown, blocks: number): Own[] => {
  const all = withShown([], shown, blocks)
  return [...ownIds.flatMap((id) => all.filter((x) => x.id === id)), own('volume')]
}

/** What is set, in a few words. `timeframe` is that of the analysis, if it matters. */
export function detailOf(x: Own, timeframe?: string): string {
  const inputs = inputsOf(x)
  const on = (...pairs: [string, string][]) => pairs.filter(([key]) => inputs[key] === true).map(([, name]) => name).join(', ') || w.nothing
  switch (x.id) {
    case 'structure': return on(['swings', 'Swings'], ['breaks', 'BOS, CHoCH'], ['premium', 'Premium/Discount'])
    case 'levels': return on(['day', w.day], ['week', w.week], ['equal', 'Equal'])
    case 'sessions': return spansOf(inputs).filter((s) => s.draw !== 'off').map((s) => (isBuiltIn(s.name) ? spanNames[s.name] : s.name)).join(', ') || w.nothing
    case 'orderBlocks': case 'gaps': return [framesOf(inputs.frames).join(', ') || timeframe, x.id === 'gaps' ? w.open : w.last(Number(inputs.most))].filter(Boolean).join(', ')
    case 'ote': return `${number(Number(inputs.from))} ${w.until} ${number(Number(inputs.to))} %`
    case 'ema': return on(['ema50', w.short], ['ema200', w.long])
    case 'vwap': return w.today
    case 'profile': return on(['day', w.today], ['session', 'Session'])
    case 'atrBands': return w.usualRange
    case 'volume': return w.ticks
    case 'divergences': return on(['delta', 'Delta'], ['volume', w.names.volume], ['rsi', 'RSI'])
    case 'barriers': return w.last(Number(inputs.most))
    case 'delta': return w.near
    case 'dots': return Number(inputs.from) > 1 ? `${w.near}, ${w.atLeast(Number(inputs.from))}` : w.near
    case 'anchored': return [w.anchorNames[String(inputs.anchor)] ?? String(inputs.anchor), inputs.one && '1 σ', inputs.two && '2 σ'].filter(Boolean).join(', ')
    case 'absorption': case 'sweeps': return [timeframe, w.last(Number(inputs.most))].filter(Boolean).join(', ')
    case 'heatmap': return filterText(filterOf(inputs)) ?? w.book
    case 'tracker': return rangeText(Number(inputs.from), Number(inputs.to))
    case 'imbalance': return depth.imbalance.upTo(Number(inputs.steps))
    case 'us10y': return w.daily
    case 'cot': return markets.cot.groups[inputs.group as (typeof groups)[number]]
  }
}
