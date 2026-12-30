import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import type { Dataset } from '../analysis/studies'
import type { Bar } from '../api'
import type { Job } from '../pine/protocol'
import { PineHost } from '../pine/host'
import { type Indicator, knownBy, type Load, pineIndicator, pluginIndicator, withOwn } from './own'

const engine = new PineHost(new WebAssembly.Module(readFileSync('src/pine/generated/pine.wasm')))
const hour = 3600
const start = Date.UTC(2026, 2, 2) / 1000
let seed = 7
const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647
const bars: Bar[] = []
for (let i = 0, close = 100; i < 900; i++) {
  const open = close
  close += random() - 0.5
  bars.push({ time: start + i * hour, open, close, high: Math.max(open, close) + random() / 5, low: Math.min(open, close) - random() / 5, volume: 1 + Math.floor(random() * 50) })
}
/** The rows of the newest candles. */
const table = (n: number) => ({ columns: ['atr'], rows: bars.slice(-n).map((b) => ({ time: b.time * 1000, values: [1], label: null })) }) as unknown as Dataset
const daily = (all: Bar[]) => [...new Set(all.map((b) => Math.floor(b.time / 86_400) * 86_400))].map((time) => ({ time, of: all.filter((b) => b.time >= time && b.time < time + 86_400) })).map(({ time, of }): Bar => ({
  time, open: of[0]!.open, high: Math.max(...of.map((b) => b.high)), low: Math.min(...of.map((b) => b.low)), close: of.at(-1)!.close, volume: 1,
}))
const load: Load = async (_, frame) => (frame === 'D1' ? daily(bars) : bars)
const { signal } = new AbortController()
const client = { request: async (job: Job) => engine.answer(job) }
const pine = (body: string, name = 'My lines', inputs = {}) =>
  pineIndicator(client, load, { symbol: 'EURUSD', timeframe: 'H1', digits: 5 }, { name, column: 'pine_my', source: `//@version=6\nindicator("t")\n${body}\n`, inputs })
const tried = async (x: Indicator, rows = 3) => withOwn(table(rows), [x], bars, signal)

test('the lines of a script come as columns, each value at its candle', async () => {
  const { data, left, used } = await tried(pine('plot(close, "Größe oben")\nplot(ta.sma(close, 3), "Größe oben")\nplotshape(close > open)'))
  assert.deepEqual([left, data.columns], [[], ['atr', 'pine_my_gro_e_oben', 'pine_my_gro_e_oben_2']])
  assert.deepEqual(data.rows.map((r) => r.values[1]), bars.slice(-3).map((b) => b.close))
  assert.ok(Math.abs(data.rows[2]!.values[2]! - bars.slice(-3).reduce((sum, b) => sum + b.close, 0) / 3) < 1e-9)
  assert.deepEqual(used, [{ name: 'My lines', inputs: {}, columns: data.columns.slice(1) }])
})

test('what is not known yet stays empty', async () => {
  assert.deepEqual((await tried(pine('plot(ta.sma(close, 2000), "a")'))).data.rows.map((r) => r.values[1]), [null, null, null])
})

test('all candles count as over', async () => {
  assert.deepEqual((await tried(pine('plot(barstate.isconfirmed ? 1 : 0, "a")'))).data.rows.map((r) => r.values[1]), [1, 1, 1])
})

test('a longer timeframe may only tell what was over', async () => {
  const day = (rest: string) => pine(`plot(request.security(syminfo.tickerid, "1D", ${rest}), "a")`)
  for (const fine of ['close', 'close[1], lookahead = barmerge.lookahead_on', 'open, lookahead = barmerge.lookahead_on']) assert.deepEqual((await tried(day(fine))).left, [], fine)
  // Of the chart's own symbol the engine only shows the day as far as it went, of another one all of it.
  const other = (x: string) => pine(`plot(request.security("GBPUSD", "1D", ${x}), "a")`)
  assert.deepEqual((await tried(other('close'))).left, [])
  for (const x of ['close', 'high']) assert.deepEqual((await tried(other(`${x}, lookahead = barmerge.lookahead_on`))).left, [{ name: 'My lines', why: 'ahead' }], x)
  const running = (await tried(day('close, lookahead = barmerge.lookahead_on'))).data.rows
  assert.deepEqual(running.map((r) => r.values[1]), bars.slice(-3).map((b) => b.close))
})

test('a script that knows where the candles end stays out, and so does one with a mistake', async () => {
  assert.deepEqual((await tried(pine('plot(last_bar_index - bar_index, "a")'))).left, [{ name: 'My lines', why: 'ahead' }])
  const broken = await tried(pine('plot(nothing)'))
  assert.deepEqual([broken.left, broken.data.columns, broken.data.rows[0]!.values], [[{ name: 'My lines', why: 'failed' }], ['atr'], [1]])
})

type Work = Parameters<Parameters<typeof pluginIndicator>[0]['run']>[0]
const plugin = (values: (close: number[], work: Work) => (number | null)[], trades: ((symbol: string) => object[]) | null = null) => pluginIndicator({
  title: 'Mine', id: 'my-plugin', inputs: { length: 2 }, trades,
  run: async (work) => ({ kind: 'drawn', notes: '', drawn: { levels: [], plots: [{ title: 'Line', style: 'line', color: null, values: values(work.bars.close, work) }] } }),
}, { symbol: 'EURUSD', timeframe: 'H1', digits: 5 })

test('a plugin that reads later candles stays out', async () => {
  const fine = await tried(plugin((c) => c.map((x, i) => (i ? x - c[i - 1]! : null))))
  assert.deepEqual([fine.left, fine.data.columns[1]], [[], 'plugin_my_plugin_line'])
  const next = (c: number[]) => c.map((_, i) => c[i + 1] ?? null)
  const share = (c: number[]) => c.map((x) => x / Math.max(...c))
  // A turn that is drawn where it was, but only certain two candles later.
  const turns = (c: number[]) => c.map((x, i) => (i > 1 && i < c.length - 2 && x > Math.max(c[i - 2]!, c[i - 1]!, c[i + 1]!, c[i + 2]!) ? x : null))
  for (const f of [next, share, turns]) assert.deepEqual((await tried(plugin(f))).left, [{ name: 'Mine', why: 'ahead' }], f.name)
})

test('a plugin sees a trade once it is over', async () => {
  const trades = () => [{ closeTime: bars[850]!.time * 1000 + 1, profit: 5 }]
  const from = (known: boolean) => plugin((c, w) => c.map((_, i) => (w.trades as ReturnType<typeof trades>).filter((x) => !known || x.closeTime <= w.bars.time[i]! + hour * 1000).length), trades)
  assert.deepEqual([(await tried(from(true))).left.length, (await tried(from(false))).left.length], [0, 1])
})

const long = (count: number) => {
  let close = 100
  return Array.from({ length: count }, (_, i): Bar => ({ time: start + i * hour, open: close, close: (close += random() - 0.5), high: close + 1, low: close - 1, volume: 1 }))
}

test('marks that are rare are looked at from right after them', async () => {
  // The highest of 200 candles, drawn at its candle but only certain two candles later.
  const peaks = (later: number) => (c: number[]) => c.map((x, i) => (i > 200 && i < c.length - later && x > Math.max(...c.slice(i - 200, i), ...c.slice(i + 1, i + 1 + later)) ? x : null))
  for (let run = 0; run < 12; run++) {
    const all = long(5500)
    for (const [later, left] of [[2, 1], [1, 1], [0, 0]] as const) assert.equal((await withOwn(table(3), [plugin(peaks(later))], all, signal)).left.length, left, `run ${run}, ${later} later`)
  }
})

test('rows before a trade ended may not know of it', async () => {
  const all = long(6000)
  const trades = () => [300, 700, 1500].map((i, k) => ({ closeTime: all[i]!.time * 1000 + 60_000, profit: k === 1 ? -5 : 5 }))
  const share = (known: (closeTime: number, time: number) => boolean) => plugin((c, w) => c.map((_, i) => {
    const over = (w.trades as ReturnType<typeof trades>).filter((x) => known(x.closeTime, w.bars.time[i]! + hour * 1000))
    return over.length ? over.filter((x) => x.profit > 0).length / over.length : null
  }), trades)
  const left = async (x: Indicator) => (await withOwn(table(3), [x], all, signal)).left.length
  assert.deepEqual([await left(share(() => true)), await left(share((closed, at) => closed <= at))], [1, 0])
})

test('very small values count too', async () => {
  const tiny = plugin((c) => c.map((_, i) => (c[i + 1] ?? 0) * 1e-12))
  assert.equal((await tried(tiny)).left.length, 1)
})

test('more candles than an indicator takes stay empty in front', async () => {
  const x = { ...plugin((c) => c), most: 2 }
  assert.deepEqual((await tried(x)).data.rows.map((r) => r.values[1]), [null, ...bars.slice(-2).map((b) => b.close)])
})

test('of a running day only its open was certain', () => {
  const days = daily(bars).slice(0, 3)
  const known = knownBy(days, 'D1', (days[1]!.time + 5 * hour) * 1000)
  assert.deepEqual(known, [days[0], { time: days[1]!.time, open: days[1]!.open, high: days[1]!.open, low: days[1]!.open, close: days[1]!.open, volume: 0 }])
})

test('stopping ends it and is no failure of an indicator', async () => {
  const stop = new AbortController()
  stop.abort()
  await assert.rejects(withOwn(table(3), [plugin((c) => c)], bars, stop.signal))
})
