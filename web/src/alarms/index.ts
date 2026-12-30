import { depth } from '../depth/source'
import type { Analysis, AnalysisStore } from '../analysis'
import { study } from './ask'
import { Beginnings } from '../analysis/windows'
import { newsFor } from '../calendar/news'
import type { CalendarStore } from '../calendar/store'
import type { DeskStore } from '../desk'
import { createSource } from '../feed'
import { isStale, live } from '../live'
import type { PineStore } from '../pine'
import { allowAlerts, soundFromFirstUse } from '../pine/ring'
import { Markets } from './market'
import { compute, probe, type Wanted } from './script'
import { Alarms, type BreakNow, type MarketNow, type SessionName, type StructureNow, type TradesNow } from './store'
import { venue } from '../practice/venue'
import { t } from '../strings'
import { watch } from '../watch'
import { noticeOf } from './words'

export { AlarmsPanel } from './Panel'
export { alarmOn, type Alarms } from './store'

let alarms: Alarms | null = null
/** The time windows as the user set them. */
export let windowsFor: AnalysisStore['windowsFor'] = () => ({ spans: [], zone: '' })
/** Their candles go on when a chart closes, and in the replay with those of now. */
const markets = new Markets(createSource(false, false))

const breakOf = (b: Analysis['structure']['choch']): BreakNow | null => b && { up: b.direction === 'up', price: b.price, time: b.time }

/** Every small swing would be too much, so its levels are those that the log of the analysis has too. */
export const structureOf = ({ digits, levels, structure }: Pick<Analysis, 'digits' | 'levels' | 'structure'>): StructureNow => ({
  digits,
  levels: levels.filter((l) => l.kind !== 'swing').map((l) => ({ name: l.kind, high: l.high, price: l.price, swept: l.state === 'swept' })),
  choch: breakOf(structure.choch),
  bos: breakOf(structure.bos),
})

const shareOf = (left: number | null, limit: number | null) => (left === null || !limit ? null : Math.max(0, Math.round(100 * (1 - left / limit))))
export const marketOf = ({ data, structure, tickVolume, risk }: Pick<Analysis, 'data' | 'structure' | 'tickVolume' | 'risk'>): MarketNow => {
  const divergence = tickVolume.divergence ?? structure.divergence
  return {
    sessions: data.open.filter((s): s is SessionName => s !== 'overlap'),
    divergence: divergence === 'flat' ? null : divergence,
    used: { day: shareOf(risk.dailyLeft, risk.dailyLimit), whole: shareOf(risk.maxLeft, risk.maxLimit) },
  }
}

/** Asks now and again until the returned function runs. */
function every<T>(ms: number, ask: () => Promise<T>, got: (x: T) => void): () => void {
  let on = true
  const next = () => void ask().then((x) => { if (on) got(x) }, () => {}).finally(() => { if (on) timer = setTimeout(next, ms) })
  let timer: ReturnType<typeof setTimeout> | undefined
  next()
  return () => {
    on = false
    clearTimeout(timer)
  }
}

/** The alarms of this page. They live in the desk and tell what they have to say like the scripts do. */
export function openAlarms(desk: DeskStore, pine: PineStore, analysis: AnalysisStore, calendar: CalendarStore): Alarms {
  if (alarms) return alarms
  windowsFor = (symbol) => analysis.windowsFor(symbol)
  alarms = new Alarms({
    list: () => desk.snapshot().alarms,
    save: desk.setAlarms,
    subscribe: desk.subscribe,
    quote: (symbol) => live.quote(symbol),
    fresh: (q) => live.state.value !== null && !isStale(q, live.state.value, Date.now()),
    setup: (symbol, timeframe, got) => analysis.listen(symbol, timeframe, ({ setup, price, digits }) =>
      got({ active: setup.state === 'active', side: setup.side, score: setup.score, price, digits })),
    zones: (symbol, timeframe, got) => analysis.listenOverlays(symbol, timeframe, (o) => got(o.zones)),
    spread: (symbol, timeframe, got) => analysis.listen(symbol, timeframe, ({ data, unit }) =>
      got({ spread: data.spread, ratio: data.spreadRatio, unit, live: data.quality === 'live' || data.quality === 'gaps' })),
    structure: (symbol, timeframe, got) => analysis.listen(symbol, timeframe, (a) => got(structureOf(a))),
    market: (symbol, timeframe, got) => analysis.listen(symbol, timeframe, (a) => got(marketOf(a))),
    windows: (symbol, got) => {
      const beginnings = new Beginnings()
      const look = () => {
        const { spans, zone } = analysis.windowsFor(symbol)
        got(spans.map((s) => s.name), beginnings.next(spans, zone, live.state.value?.clockOffset ?? null))
      }
      look()
      const timer = setInterval(look, 5000)
      return () => clearInterval(timer)
    },
    trades: (symbol, got) => every(10_000, async (): Promise<TradesNow[]> => (await study({ tool: 'bubbles', symbol, timeframe: 'M1', count: 5 }))?.bubbles ?? [], got),
    news: (symbol, impact, got) => {
      const look = () => {
        const { on, releases } = calendar.snapshot()
        got(on ? newsFor(symbol, releases, impact) : null)
      }
      look()
      const [timer, off] = [setInterval(look, 10_000), calendar.subscribe(look)]
      return () => {
        clearInterval(timer)
        off()
      }
    },
    depth: (symbol, got) => {
      const [book, state] = [depth.book(symbol), depth.state(symbol)]
      const volumes = (side: { price: number; size: number }[]) => side.map((x) => ({ price: x.price, volume: x.size }))
      // Steps count only while they are certain.
      const look = () => {
        if (state.value === 'unknown') return got('unknown')
        const now = state.value === 'live' ? book.value : null
        got(now?.state === 'live' ? { bids: volumes(now.bids), asks: volumes(now.asks) } : null)
      }
      const ends = [depth.follow(symbol), book.subscribe(look), state.subscribe(look)]
      look()
      return () => ends.forEach((end) => end())
    },
    candles: (symbol, timeframe, from) => markets.follow(symbol, timeframe, from, () => {}),
    compute(alarm, on) {
      let source: string | undefined
      let end = () => {}
      const begin = () => {
        const next = pine.find(alarm.script)?.source
        if (next === source && next !== undefined) return
        end()
        end = () => {}
        source = next
        if (source === undefined) on.gone()
        else end = compute(markets, pine.engine, { ...alarm, source }, on)
      }
      begin()
      const off = pine.subscribe(begin)
      return () => {
        off()
        end()
      }
    },
    drawings: desk.tools.store,
    watch: (symbols) => watch('alarms', symbols),
    tell: (fired) => {
      const notice = noticeOf(fired)
      // Alarms go on with the prices of now. In the replay nobody should take one for a part of the past.
      pine.announce(venue.mode.value === 'replay' ? { ...notice, text: t.practice.replay.liveAlarm(notice.text) } : notice)
    },
    now: Date.now,
  })
  analysis.onReading(alarms.hold)
  if (desk.snapshot().alarms.some((a) => a.on)) soundFromFirstUse()
  return alarms
}

/** Which lines and inputs a script has. */
export const look = (pine: PineStore, want: Wanted, signal?: AbortSignal) => probe(markets, pine.engine, want, signal)

/** Call it from a click: sound and messages need one. */
export const allow = allowAlerts
