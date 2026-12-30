import assert from 'node:assert/strict'
import { test } from 'node:test'
import { Beginnings, readSpans } from '../analysis/windows'
import type { Quote } from '../api'
import type { Release } from '../calendar/news'
import { timesOver } from './SpreadPast'
import { Cell } from '../live'
import { type Alarm, Alarms, type Fired, type IndicatorAlarm, type LineAlarm, mostAlarms, mostMarkets, readAlarms, type SetupNow } from './store'
import type { Bar } from '../api'
import { BarStore } from '../chart/bars'
import { type Drawing, DrawingStore, plainStyle } from '../chart/drawings'
import { Markets } from './market'
import { type Computed, linesOf } from './script'
import { edgesOf, pricesOf } from './shape'
import { crossed, type SpreadNow, type MarketNow, type StructureNow, type TradesNow, type ZoneNow } from './store'
import { bidShare, type Depth } from './depth'
import { nameOf, noticeOf } from './words'

const frames = ['M15', 'H1', 'MN1']

function bench(saved: Alarm[] = []) {
  const desk = new Cell(saved)
  const quotes = new Map<string, Cell<Quote | null>>()
  const quote = (s: string) => quotes.get(s) ?? quotes.set(s, new Cell<Quote | null>(null)).get(s)!
  const setups = new Map<string, (now: SetupNow) => void>()
  const [fired, watched]: [Fired[], string[][]] = [[], []]
  const clock = { at: 0, fresh: true }
  const zones = new Map<string, (zones: ZoneNow[]) => void>()
  const spreads = new Map<string, (now: SpreadNow) => void>()
  const structures = new Map<string, (now: StructureNow) => void>()
  const markets = new Map<string, (now: MarketNow) => void>()
  const windows = new Map<string, (all: string[], begun: string[]) => void>()
  const trades = new Map<string, (now: TradesNow[]) => void>()
  const news = new Map<string, (now: Release[] | null) => void>()
  const depths = new Map<string, (now: Depth | null | 'unknown') => void>()
  const drawings = new DrawingStore({}, () => {})
  const bars = new BarStore()
  const scripts = new Map<string, Parameters<ConstructorParameters<typeof Alarms>[0]['compute']>[1]>()
  const alarms = new Alarms({
    list: desk.get, save: (a) => desk.set(a), subscribe: desk.subscribe, quote, fresh: () => clock.fresh,
    setup: (symbol, timeframe, got) => {
      setups.set(`${symbol} ${timeframe}`, got)
      return () => void setups.delete(`${symbol} ${timeframe}`)
    },
    zones: (symbol, _, got) => {
      zones.set(symbol, got)
      return () => void zones.delete(symbol)
    },
    spread: (symbol, _, got) => {
      spreads.set(symbol, got)
      return () => void spreads.delete(symbol)
    },
    structure: (symbol, _, got) => {
      structures.set(symbol, got)
      return () => void structures.delete(symbol)
    },
    windows: (symbol, got) => { windows.set(symbol, got); return () => void windows.delete(symbol) },
    market: (symbol, _, got) => { markets.set(symbol, got); return () => void markets.delete(symbol) },
    trades: (symbol, got) => { trades.set(symbol, got); return () => void trades.delete(symbol) },
    news: (symbol, _, got) => { news.set(symbol, got); return () => void news.delete(symbol) },
    depth: (symbol, got) => {
      depths.set(symbol, got)
      got(null)
      return () => void depths.delete(symbol)
    },
    candles: () => ({ bars, end() {} }), drawings,
    compute: (a, on) => {
      scripts.set(a.script, on)
      return () => void scripts.delete(a.script)
    },
    watch: (s) => watched.push(s), tell: (f) => fired.push(f), now: () => clock.at,
  })
  const bid = (symbol: string, price: number) => quote(symbol).set({ symbol, bid: price, ask: price, digits: 2, serverTime: 0, received: 0 })
  const setup = (active: boolean, side: 'buy' | 'sell' | null = 'buy') => setups.get('X H1')!({ active, side, score: 9, price: 1.5, digits: 2 })
  return { markets, windows, trades, news, spreads, structures, depths, zones, drawings, bars, scripts, desk, alarms, fired, watched, clock, bid, setup, setups }
}
const price = { kind: 'price', symbol: 'X', price: 10, digits: 2, rises: null } as const
const setupAlarm = { kind: 'setup', symbol: 'X', timeframe: 'H1' } as const

test('saved alarms keep only what is understood', () => {
  const good = { id: 'a', symbol: 'X', on: true, kind: 'price', price: 1.5, digits: 2, rises: true }
  assert.deepEqual(readAlarms([
    good, good, null, { ...good, id: 'b', price: -1 }, { ...good, id: 'c', price: '1' }, { id: 'd', symbol: 'X', kind: 'setup', timeframe: 'M2' },
    { id: 'e', symbol: 'X', on: 'yes', kind: 'setup', timeframe: 'H1' }, { ...good, id: 'f', digits: 99, rises: 1 },
  ], frames), [good, { id: 'e', symbol: 'X', on: false, kind: 'setup', timeframe: 'H1' }, { ...good, id: 'f', digits: 5, rises: null }])
  assert.deepEqual(readAlarms({}, frames), [])
})

test('a price alarm waits for the other side, tells once and is off', () => {
  const b = bench()
  const stop = b.alarms.start(() => true)
  b.bid('X', 9)
  b.alarms.add(price)
  assert.equal((b.desk.value[0] as { rises: boolean }).rises, true)
  assert.deepEqual(b.watched.at(-1), ['X'])
  b.bid('X', 9.99)
  assert.equal(b.fired.length, 0)
  b.bid('X', 10.02)
  b.bid('X', 9)
  b.bid('X', 11)
  assert.deepEqual(b.fired.map((f) => f.kind === 'price' && f.price), [10.02])
  assert.equal(b.desk.value[0]!.on, false)
  assert.deepEqual(b.watched.at(-1), [], 'its quotes are not needed any more')
  // On again it waits for the way down.
  b.alarms.turn(b.desk.value[0]!.id, true)
  assert.equal((b.desk.value[0] as { rises: boolean }).rises, false)
  b.bid('X', 10)
  assert.equal(b.fired.length, 2)
  stop()
})

test('without a fresh quote nothing is decided', () => {
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add(price)
  b.clock.fresh = false
  b.bid('X', 12)
  assert.equal((b.desk.value[0] as { rises: null }).rises, null)
  b.clock.fresh = true
  b.bid('X', 12)
  assert.equal((b.desk.value[0] as { rises: boolean }).rises, false)
  b.clock.fresh = false
  b.bid('X', 9)
  b.bid('X', 0)
  assert.equal(b.fired.length, 0)
  b.clock.fresh = true
  b.bid('X', 9)
  assert.equal(b.fired.length, 1)
})

test('what happened while the program was closed is told at the start, unknown symbols wait', () => {
  const saved = (symbol: string): Alarm => ({ ...price, symbol, id: symbol, on: true, rises: true })
  const b = bench([saved('X'), saved('Y')])
  b.bid('X', 11)
  b.bid('Y', 11)
  const stop = b.alarms.start((s) => s === 'X')
  assert.deepEqual(b.fired.map((f) => f.alarm.symbol), ['X'])
  stop()
  b.alarms.add({ ...price, symbol: 'Z' })
  b.bid('Z', 9)
  b.bid('Z', 11)
  assert.equal(b.fired.length, 1, 'nobody is signed in')
})

test('a setup is told when it begins, not when it flickers or was there before', () => {
  const b = bench()
  const stop = b.alarms.start(() => true)
  b.alarms.add(setupAlarm)
  b.setup(true)
  assert.equal(b.fired.length, 0, 'it was there before')
  b.setup(false)
  b.clock.at = 60_000
  b.setup(true)
  assert.equal(b.fired.length, 0, 'only a flicker')
  b.setup(false)
  b.clock.at = 400_000
  b.setup(true)
  assert.equal(b.fired.length, 1)
  b.setup(true)
  b.setup(true, 'sell')
  assert.equal(b.fired.length, 2, 'the other side is another setup')
  stop()
  assert.equal(b.setups.size, 0)
})

test('the same alarm is not there twice, and there is an end', () => {
  const b = bench()
  b.alarms.start(() => true)
  assert.ok(b.alarms.add(price))
  b.alarms.turn(b.desk.value[0]!.id, false)
  assert.ok(b.alarms.add(price))
  assert.deepEqual([b.desk.value.length, b.desk.value[0]!.on], [1, true])
  for (let i = 0; i < mostMarkets; i++) assert.ok(b.alarms.add({ ...setupAlarm, symbol: `S${i}` }))
  assert.equal(b.alarms.add(setupAlarm), false)
  for (let i = b.desk.value.length; i < mostAlarms; i++) assert.ok(b.alarms.add({ ...price, price: i + 100 }))
  assert.equal(b.alarms.add({ ...price, price: 5 }), false)
  b.alarms.remove(b.desk.value[0]!.id)
  assert.ok(b.alarms.add({ ...price, price: 5 }))
})

test('alarms have names', () => {
  const a = { ...price, id: 'a', on: true }
  assert.deepEqual([true, false, null].map((rises) => nameOf({ ...a, rises })), ['Kurs steigt über 10,00', 'Kurs fällt unter 10,00', 'Kurs erreicht 10,00'])
  assert.equal(nameOf({ id: 'b', on: true, ...setupAlarm }), 'Setup aktiv H1')
  const { text, detail, timeframe } = noticeOf({ kind: 'setup', alarm: { id: 'b', on: true, ...setupAlarm }, setup: { active: true, side: 'buy', score: 9.25, price: 1.5, digits: 2 } })
  assert.deepEqual([text, detail, timeframe], ['Setup aktiv H1, long', '1,50 · 9,25 von 10', 'H1'])
})

const hour = 3_600_000
const bar = (i: number, close = 1): Bar => ({ time: i * 3600, open: 1, high: 2, low: 0, close, volume: 1 })
const line = (kind: Drawing['kind'], ...points: [number, number][]): Drawing =>
  ({ ...plainStyle, id: 'd', kind, points: points.map(([i, price]) => ({ time: i * hour, price })), text: '', locked: false })
const lineAlarm = { kind: 'line', symbol: 'X', timeframe: 'H1', drawing: 'd', what: 'trend', digits: 2, rises: null } as const

test('a line goes on over candles, not over time', () => {
  const bars = new BarStore()
  // A weekend lies between the second and the third candle.
  bars.merge([bar(0), bar(1), bar(50), bar(51)])
  assert.deepEqual(pricesOf(line('trend', [0, 10], [1, 11]), bars, 'H1'), [13])
  assert.deepEqual(pricesOf(line('channel', [0, 10], [1, 11], [50, 14]), bars, 'H1'), [13, 15])
  assert.equal(pricesOf(line('trend', [60, 10], [61, 11]), bars, 'H1'), null, 'it begins later')
  assert.equal(pricesOf(line('trend', [1, 10], [1, 11]), bars, 'H1'), null)
  assert.equal(pricesOf(line('horizontal', [1, 10]), bars, 'H1'), null)
  assert.deepEqual([pricesOf(line('horizontalRay', [1, 10]), bars, 'H1'), pricesOf(line('horizontalRay', [60, 10]), bars, 'H1')], [[10], null])
  // The middle of the last two points lies two candles and 4 after the first.
  assert.deepEqual(pricesOf(line('pitchfork', [0, 10], [50, 16], [50, 12]), bars, 'H1'), [16, 18, 14])
  assert.equal(pricesOf(line('pitchfork', [1, 10], [1, 16], [1, 12]), bars, 'H1'), null)
  assert.deepEqual(edgesOf(line('triangle', [3, 10], [1, 16], [2, 12])), { top: 16, bottom: 10, from: hour })
})

test('an alarm on a line moves with it, waits for the hand and tells once', (c) => {
  c.mock.timers.enable({ apis: ['setTimeout', 'setInterval'] })
  const b = bench()
  b.drawings.commit('X', [line('trend', [0, 10], [1, 11])])
  b.alarms.start(() => true)
  b.alarms.add(lineAlarm)
  const now = () => b.desk.value[0] as LineAlarm
  b.bid('X', 12)
  assert.equal(now().rises, null, 'no candles yet')
  b.bars.merge([bar(0), bar(1), bar(2), bar(3)])
  b.bid('X', 12)
  assert.deepEqual(now().rises, [true])
  // Dragged across the price: nothing until it rests, then it waits from the other side.
  b.drawings.preview('X', [line('trend', [0, 5], [1, 5])])
  b.bid('X', 12)
  assert.equal(b.fired.length, 0)
  c.mock.timers.tick(1500)
  b.bid('X', 12.5)
  assert.deepEqual([b.fired.length, now().rises], [0, [false]])
  b.bid('X', 4.9)
  b.bid('X', 4)
  assert.deepEqual(b.fired.map((f) => f.kind === 'line' && [f.price, f.line]), [[4.9, 5]])
  assert.equal(now().on, false)
  b.alarms.turn(now().id, true)
  b.drawings.clear('X')
  assert.deepEqual(b.alarms.trouble(now().id), { kind: 'gone' })
  b.drawings.undo()
  assert.equal(b.alarms.trouble(now().id), null)
})

test('a zone is told when the price comes in or jumps across, not when it was there', () => {
  const b = bench()
  b.drawings.commit('X', [line('rectangle', [0, 10], [5, 20])])
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'zone', symbol: 'X', drawing: 'd', what: 'rectangle', digits: 2 })
  b.bid('X', 15)
  b.bid('X', 25)
  assert.equal(b.fired.length, 0)
  b.clock.at = 400_000
  b.bid('X', 19)
  assert.equal(b.fired.length, 1)
  b.bid('X', 21)
  b.bid('X', 19)
  assert.equal(b.fired.length, 1, 'only a flicker')
  b.bid('X', 21)
  b.clock.at = 800_000
  b.bid('X', 9)
  assert.equal(b.fired.length, 2, 'it jumped across')
})

test('zones of the analysis are known again, a new one around the price is no news', () => {
  const b = bench()
  const zone = (time: number, bottom: number, top: number): ZoneNow => ({ kind: 'orderBlock', direction: 'up', time, bottom, top })
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'zones', symbol: 'X', timeframe: 'H1', digits: 2 })
  b.bid('X', 30)
  b.zones.get('X')!([zone(1, 10, 20)])
  b.zones.get('X')!([zone(1, 10, 19), zone(2, 25, 35)])
  assert.equal(b.fired.length, 0)
  b.bid('X', 18)
  assert.deepEqual(b.fired.map((f) => f.kind === 'zones' && f.zone.time), [1])
  assert.equal(noticeOf(b.fired[0]!).detail, '18,00 · Order Block 10,00 bis 19,00')
})

test('an indicator is told once per complete candle', () => {
  const b = bench()
  const a: Omit<IndicatorAlarm, 'id' | 'on'> = { kind: 'indicator', symbol: 'X', timeframe: 'H1', script: 's', name: 'RSI', inputs: {}, plot: 'RSI', when: 'above', than: 70, digits: 2 }
  b.alarms.start(() => true)
  b.alarms.add(a)
  const run = (...values: (number | null)[]) => b.scripts.get('s')!.got({ times: values.map((_, i) => i), close: values.map(() => 1), plots: [{ title: 'RSI', values }] } satisfies Computed)
  run(60, 80, 60, 60)
  assert.equal(b.fired.length, 0, 'that was before')
  run(60, 80, 60, 60, 75)
  assert.equal(b.fired.length, 0, 'the candle still runs')
  run(60, 80, 60, 60, 75, 76)
  run(60, 80, 60, 60, 75, 76)
  assert.deepEqual(b.fired.map((f) => f.kind === 'indicator' && f.value), [75])
  assert.equal(noticeOf(b.fired[0]!).text, 'RSI H1 steigt über 70')
  b.scripts.get('s')!.gone()
  assert.deepEqual(b.alarms.trouble(b.desk.value[0]!.id), { kind: 'gone' })
  b.scripts.get('s')!.failed('x')
  assert.deepEqual(b.alarms.trouble(b.desk.value[0]!.id), { kind: 'error', message: 'x' })
})

test('lines cross only where both have a value', () => {
  const times = [0, 1, 2, 3]
  assert.equal(crossed([null, 5, 1, 9], 3, times, 'cross', -1), 2)
  assert.equal(crossed([null, 5, 1, 9], 3, times, 'above', -1), null)
  assert.equal(crossed([1, 2, 5, 5], [2, 2, 2, 2], times, 'above', 0), 2)
  assert.equal(crossed([1, 2, 5, 5], [2, 2, 2, 2], times, 'above', 2), null)
})

test('an alarm ends by itself, and comes back without that end', (c) => {
  c.mock.timers.enable({ apis: ['setTimeout', 'setInterval'] })
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add({ ...price, until: 1000 })
  b.bid('X', 9)
  b.clock.at = 1000
  b.bid('X', 11)
  assert.equal(b.fired.length, 0)
  b.alarms.add({ ...price, price: 50, until: 2000 })
  b.clock.at = 2000
  c.mock.timers.tick(15_000)
  assert.deepEqual(b.desk.value.map((a) => a.on), [false, false])
  b.alarms.turn(b.desk.value[1]!.id, true)
  assert.deepEqual([b.desk.value[1]!.on, b.desk.value[1]!.until], [true, undefined])
})

test('alarms share the candles of a market, back to the oldest point', async () => {
  let [follows, ends, asked] = [0, 0, 0]
  const all = Array.from({ length: 12_000 }, (_, i) => bar(i))
  const markets = new Markets({
    history: async (_s, _t, before, count) => {
      asked++
      return all.filter((x) => !before || x.time < before).slice(-count)
    },
    follow: () => {
      follows++
      return () => void ends++
    },
  })
  const one = markets.follow('X', 'H1', 11_000 * hour, () => {})
  const two = markets.follow('X', 'H1', 3000 * hour, () => {})
  await new Promise((r) => setTimeout(r, 20))
  assert.deepEqual([follows, asked, one.bars === two.bars, one.bars.time(0)], [1, 2, true, 2000 * hour])
  one.end()
  one.end()
  assert.equal(ends, 0)
  two.end()
  assert.equal(ends, 1)
})

test('lines of the same name are told apart', () => {
  const plot = (title: string) => ({ kind: 'line', title, values: [1] })
  assert.deepEqual(linesOf({ plots: [plot('A'), plot(''), plot('A'), { kind: 'shape', title: 'x' }] } as never).map((l) => l.title), ['A', 'Plot 2', 'A (2)'])
})

test('new kinds are read back, and what does not fit is left out', () => {
  const own = { symbol: 'X', on: true }
  const good = [
    { ...own, id: 'a', kind: 'note', drawing: 'd', what: 'text', digits: 2, rises: true }, { ...own, id: 'b', kind: 'spread', times: 2 },
    { ...own, id: 'c', kind: 'structure', timeframe: 'H1', what: 'sweep' }, { ...own, id: 'd', kind: 'imbalance', side: 'bid', percent: 70 },
  ]
  const bad = [
    { ...own, id: 'e', kind: 'note', drawing: 'd', what: 'trend' }, { ...own, id: 'f', kind: 'spread', times: 0 }, { ...own, id: 'g', kind: 'spread', times: 1000 },
    { ...own, id: 'h', kind: 'structure', timeframe: 'H1', what: 'x' }, { ...own, id: 'i', kind: 'imbalance', side: 'x', percent: 70 }, { ...own, id: 'j', kind: 'imbalance', side: 'bid', percent: 5 },
  ]
  assert.deepEqual(readAlarms([...good, ...bad], frames), good)
})

test('a note is told once with its text, wherever the user moves it', (c) => {
  c.mock.timers.enable({ apis: ['setTimeout', 'setInterval'] })
  const b = bench()
  const note = (price: number, text = ' Hier\n verkaufen ') => ({ ...line('text', [0, price]), text })
  b.drawings.commit('X', [note(10)])
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'note', symbol: 'X', drawing: 'd', what: 'text', digits: 2, rises: null })
  b.bid('X', 9)
  b.drawings.commit('X', [note(8)])
  b.bid('X', 7)
  c.mock.timers.tick(1500)
  b.bid('X', 7.5)
  assert.equal(b.fired.length, 0)
  b.bid('X', 8.1)
  b.bid('X', 7)
  assert.deepEqual(b.fired.map(noticeOf).map((n) => [n.text, n.detail]), [['Notiz erreicht: Hier verkaufen', '8,10']])
  assert.equal(b.desk.value[0]!.on, false)
})

test('a wide spread is told once until it was normal again', () => {
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'spread', symbol: 'X', times: 2 })
  const now = (ratio: number | null, live = true) => b.spreads.get('X')!({ spread: ratio, ratio, unit: 'pips', live })
  now(null)
  now(5, false)
  now(1)
  assert.equal(b.fired.length, 0)
  now(2)
  now(3)
  now(1.6)
  now(2.5)
  assert.equal(b.fired.length, 1, 'it was never normal')
  assert.equal(noticeOf(b.fired[0]!).detail, '2 Pips, 2× üblich')
  now(1)
  now(4)
  assert.equal(b.fired.length, 1, 'only a flicker')
  now(1)
  b.clock.at = 400_000
  now(4)
  assert.equal(b.fired.length, 2)
  assert.deepEqual(b.watched.flat(), [], 'the analysis brings its own quotes')
})

test('a sweep is told when a known level is swept, a break when it is newer', () => {
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'structure', symbol: 'X', timeframe: 'H1', what: 'sweep' })
  const low = (price: number, swept: boolean) => ({ name: 'asia', high: false, price, swept }) as const
  const now = (part: Partial<StructureNow>) => b.structures.get('X')!({ digits: 2, levels: [], choch: null, bos: null, ...part })
  now({ levels: [low(1, true), low(2, false)] })
  now({ levels: [low(1, true), low(2, false), low(3, true)] })
  assert.equal(b.fired.length, 0, 'those were swept before')
  now({ levels: [low(2, true)] })
  now({ levels: [low(2, true)] })
  assert.deepEqual(b.fired.map(noticeOf).map((n) => [n.text, n.detail]), [['Sweep unter Asian Low', '2,00']])
  b.alarms.remove(b.desk.value[0]!.id)
  b.alarms.add({ kind: 'structure', symbol: 'X', timeframe: 'H1', what: 'choch' })
  now({})
  now({ choch: { up: false, price: 5, time: 10 }, bos: { up: true, price: 5, time: 99 } })
  now({ choch: { up: true, price: 5, time: 9 } })
  now({ choch: { up: false, price: 5, time: 10 } })
  assert.deepEqual(b.fired.slice(1).map((f) => noticeOf(f).text), ['CHoCH nach unten'])
})

test('what a different reading of the same candles finds is not told', () => {
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'structure', symbol: 'X', timeframe: 'H1', what: 'bos' })
  const now = (time: number) => b.structures.get('X')!({ digits: 2, levels: [], choch: null, bos: { up: true, price: 5, time } })
  now(10)
  const release = b.alarms.hold()
  assert.equal(b.structures.has('X'), false, 'an answer that is on its way counts no more')
  b.desk.set([...b.desk.value])
  assert.equal(b.structures.has('X'), false, 'also if the list changes meanwhile')
  release()
  now(20)
  assert.equal(b.fired.length, 0)
  now(30)
  assert.equal(b.fired.length, 1)
})

test('without market depth an alarm on it says so, with it the stronger side counts', () => {
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'imbalance', symbol: 'X', side: 'both', percent: 55 })
  const { id } = b.desk.value[0]!
  assert.deepEqual(b.alarms.trouble(id), { kind: 'unavailable' })
  const now = (buy: number, sell: number) => b.depths.get('X')!({ bids: [{ price: 1, volume: buy }], asks: [{ price: 2, volume: sell }] })
  now(1, 1)
  assert.equal(b.alarms.trouble(id), null)
  now(2, 0)
  assert.equal(b.fired.length, 0)
  now(1, 3)
  assert.equal(noticeOf(b.fired[0]!).detail, 'Käufer 25 %, Verkäufer 75 %')
  now(1, 1)
  b.clock.at = 400_000
  now(3, 1)
  assert.equal(b.fired.length, 2)
  assert.equal(bidShare({ bids: Array.from({ length: 20 }, () => ({ price: 1, volume: 1 })), asks: [{ price: 2, volume: 10 }] }), 50)
})

test('a book that tips back and forth is no news, one that stays is', () => {
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'imbalance', symbol: 'X', side: 'both', percent: 65, seconds: 10 })
  const at = (second: number, buy: number, sell: number) => {
    b.clock.at = second * 1000
    b.depths.get('X')!({ bids: [{ price: 1, volume: buy }], asks: [{ price: 2, volume: sell }] })
  }
  // From one side to the other without a rest between.
  for (let s = 1000; s < 1030; s += 4) at(s, s % 8 ? 2 : 1, s % 8 ? 1 : 2)
  assert.equal(b.fired.length, 0)
  at(1032, 1, 1)
  at(1040, 3, 1)
  at(1045, 3, 1)
  // What happened meanwhile is not known.
  b.depths.get('X')!('unknown')
  assert.equal(b.alarms.trouble(b.desk.value[0]!.id), null)
  at(1051, 3, 1)
  assert.equal(b.fired.length, 0)
  at(1061, 3, 1)
  assert.equal(b.fired.length, 1)
  b.alarms.remove(b.desk.value[0]!.id)
})

test('a book that goes straight from one side to the other is told for both', () => {
  const run = (side: 'bid' | 'both') => {
    const b = bench()
    b.alarms.start(() => true)
    b.alarms.add({ kind: 'imbalance', symbol: 'X', side, percent: 70, seconds: 10 })
    const at = (second: number, buy: number, sell: number) => {
      b.clock.at = second * 1000
      b.depths.get('X')!({ bids: [{ price: 1, volume: buy }], asks: [{ price: 2, volume: sell }] })
      return b.fired.length
    }
    const told = [at(1000, 4, 1), at(1010, 4, 1), at(1020, 1, 4), at(1029, 1, 4), at(1030, 1, 4), at(1090, 1, 4)]
    const details = b.fired.map((x) => noticeOf(x).detail)
    b.alarms.remove(b.desk.value[0]!.id)
    return { told, details }
  }
  assert.deepEqual(run('both'), { told: [0, 1, 1, 1, 2, 2], details: ['Käufer 80 %, Verkäufer 20 %', 'Käufer 20 %, Verkäufer 80 %'] })
  // The other side is no news to who asked for one.
  assert.deepEqual(run('bid').told, [0, 1, 1, 1, 1, 1])
})

const about = (over: Partial<MarketNow> = {}): MarketNow => ({ sessions: [], divergence: null, used: { day: null, whole: null }, ...over })

test('a session, a divergence and a used up limit are told when they begin', () => {
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'session', symbol: 'X', session: 'newYork' })
  b.markets.get('X')!(about({ sessions: ['london'] }))
  b.markets.get('X')!(about({ sessions: ['london', 'newYork'] }))
  b.markets.get('X')!(about({ sessions: ['newYork'] }))
  assert.deepEqual(b.fired.map((f) => f.kind), ['session'])
  b.alarms.add({ kind: 'divergence', symbol: 'Y', timeframe: 'H1' })
  b.markets.get('Y')!(about({ divergence: 'up' }))
  assert.equal(b.fired.length, 1, 'it was there before')
  b.markets.get('Y')!(about())
  b.markets.get('Y')!(about({ divergence: 'down' }))
  assert.equal(b.fired.length, 2)
  b.alarms.add({ kind: 'rule', symbol: 'Z', percent: 80 })
  const rule = b.desk.value.at(-1)!.id
  b.markets.get('Z')!(about())
  assert.deepEqual(b.alarms.trouble(rule), { kind: 'noLimit' })
  b.markets.get('Z')!(about({ used: { day: 79, whole: 10 } }))
  b.markets.get('Z')!(about({ used: { day: 81, whole: 10 } }))
  b.markets.get('Z')!(about({ used: { day: 90, whole: 10 } }))
  assert.deepEqual([b.fired.length, b.fired[2]!.kind === 'rule' && b.fired[2]!.which, b.alarms.trouble(rule)], [3, 'day', null])
})

test('large trades of before are no news, and one is told once', () => {
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'trades', symbol: 'X', ticks: 50 })
  const at = (time: number, ticks: number): TradesNow => ({ time, ticks, price: 1, up: 50 })
  b.trades.get('X')!([at(1, 80)])
  b.trades.get('X')!([at(1, 80), at(2, 49)])
  assert.equal(b.fired.length, 0)
  b.trades.get('X')!([at(3, 60), at(4, 70)])
  b.trades.get('X')!([at(5, 60)])
  assert.deepEqual(b.fired.map((f) => f.kind === 'trades' && f.found.ticks), [70])
})

test('a release is told once, and without the calendar the alarm says so', () => {
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'news', symbol: 'X', minutes: 15, impact: 'high' })
  const release = { at: b.clock.at + 14 * 60_000, title: 'NFP', currency: 'USD', impact: 'high', forecast: null, previous: null } as const
  b.news.get('X')!(null)
  assert.deepEqual(b.alarms.trouble(b.desk.value[0]!.id), { kind: 'noCalendar' })
  b.news.get('X')!([release, { ...release, at: b.clock.at - 1 }, { ...release, at: b.clock.at + 3_600_000 }])
  b.news.get('X')!([release])
  assert.deepEqual([b.fired.map((f) => f.kind === 'news' && f.minutes), b.alarms.trouble(b.desk.value[0]!.id)], [[14], null])
})

test('a spread has to stay wide, and an alarm can be told once, once a candle or not for a while', (t) => {
  t.mock.timers.enable({ apis: ['setInterval'] })
  const b = bench()
  const stop = b.alarms.start(() => true)
  b.alarms.add({ kind: 'spread', symbol: 'X', times: 2, seconds: 5, often: 'candle' })
  const { id } = b.desk.value[0]!
  const now = (ratio: number) => b.spreads.get('X')!({ spread: ratio, ratio, unit: 'pips', live: true })
  const later = (ms: number) => { b.clock.at += ms; t.mock.timers.tick(1000) }
  const again = () => { now(1); later(6 * 60_000); now(3); later(5000) }
  b.clock.at = 900_000 * 1000
  now(3)
  later(4000)
  assert.equal(b.fired.length, 0)
  later(1000)
  assert.deepEqual(b.fired.map((f) => f.kind === 'spread' && f.seconds), [5])
  again()
  assert.equal(b.fired.length, 1, 'still the same candle')
  again()
  again()
  assert.equal(b.fired.length, 2)
  b.alarms.adjust(id, { mute: b.clock.at + 3_600_000, often: undefined, note: ' Warten ' })
  assert.equal(b.desk.value[0]!.note, 'Warten')
  now(1)
  again()
  assert.equal(b.fired.length, 2, 'silent')
  b.alarms.adjust(id, { mute: undefined, often: 'once' })
  now(1)
  again()
  assert.deepEqual([b.fired.length, b.desk.value[0]!.on], [3, false])
  stop()
})

test('a time window of the user is told when it begins, and the alarm says when it is gone', () => {
  const b = bench()
  b.alarms.start(() => true)
  b.alarms.add({ kind: 'killzone', symbol: 'X', window: 'Mittag' })
  const look = b.windows.get('X')!
  look(['asia', 'Mittag'], ['asia'])
  assert.equal(b.fired.length, 0)
  look(['asia', 'Mittag'], ['Mittag'])
  assert.equal(noticeOf(b.fired[0]!).text, 'Killzone Mittag beginnt')
  const { id } = b.desk.value[0]!
  assert.equal(b.alarms.trouble(id), null)
  look(['asia'], [])
  assert.deepEqual(b.alarms.trouble(id), { kind: 'gone' })
})

test('windows begin at the hours of the user, whether a chart draws them or not', () => {
  const spans = readSpans('london 03:30-05:00 off')
  const [beginnings, begin] = [new Beginnings(), Date.UTC(2026, 11, 29, 8, 30)]
  const at = (time: number, offset: number | null = 7200) => beginnings.next(spans, 'America/New_York', offset, time)
  assert.deepEqual(at(begin - 5000), [], 'the first look tells nothing')
  assert.deepEqual([at(begin), at(begin + 5000)], [['london'], []])
  at(begin - 5000)
  assert.deepEqual(at(begin + 200_000), [], 'the computer slept')
  assert.deepEqual([at(begin - 5000, null), at(begin)], [[], []])
})

test('what the user adds to an alarm is saved, and goes with what it tells', () => {
  const extras = { note: 'a', by: { voice: true }, often: 'once', mute: 5, until: 9 }
  const all = [
    { kind: 'session', session: 'asia' }, { kind: 'trades', ticks: 50 }, { kind: 'killzone', window: 'londonClose' }, { kind: 'divergence', timeframe: 'H1' }, { kind: 'news', minutes: 15, impact: 'high' }, { kind: 'rule', percent: 80 },
    { kind: 'spread', times: 3, seconds: 5 }, { kind: 'structure', timeframe: 'H1', what: 'bos', way: 'up' },
  ].map((a, i) => ({ id: String(i), symbol: 'X', on: true, ...extras, ...a }))
  assert.deepEqual(readAlarms(all, frames), all)
  assert.deepEqual(readAlarms([{ ...all[0], note: 'x'.repeat(600), by: { voice: 1 }, often: 'never', session: 'overlap' }, { ...all[1], note: 'x'.repeat(600), by: { voice: 1 }, often: 'never' }], frames).map((a) => [a.note?.length, a.by, a.often]), [[500, undefined, undefined]])
  const [first] = readAlarms(all, frames)
  const notice = noticeOf({ kind: 'session', alarm: first as never })
  assert.deepEqual([notice.note, notice.by, notice.alarm, notice.text], ['a', { voice: true }, '0', 'Asia beginnt'])
  assert.equal(timesOver([{ ratio: 3 }, { ratio: 4 }, { ratio: null }, { ratio: 1 }, { ratio: 3 }], 3), 2)
})
