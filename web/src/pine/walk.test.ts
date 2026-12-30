import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { PineClient, type WorkerLike } from './client'
import { PineHost } from './host'
import { library } from './library'
import type { PackedBars, Request, Result } from './protocol'
import type { Run } from './search'
import { mostWindows, verdict, Walk, type Window, windowsOf } from './walk'

const module = new WebAssembly.Module(readFileSync('src/pine/generated/pine.wasm'))
const hour = 3_600_000
const week = 168 * hour
const start = Date.UTC(2026, 2, 2)
const about = (a: number, b: number) => assert.ok(Math.abs(a - b) < 1e-9, `${a} instead of ${b}`)
/** Hours without the weekends. `bend` changes what comes from an hour on. */
const candles = (weeks: number, bend = Infinity): PackedBars => {
  const at = (n: number) => 100 + 5 * Math.sin(n / 9) + Math.sin(n * 1.7) + (n > bend ? (n - bend) * 0.05 : 0)
  return Float64Array.from(Array.from({ length: weeks * 168 }, (_, i) => i).filter((i) => i % 168 < 120).flatMap((i) => {
    const [open, close] = [at(i), at(i + 1)]
    return [start + i * hour, open, Math.max(open, close) + 0.2, Math.min(open, close) - 0.2, close, 1]
  }))
}
function client(asked: Run[]) {
  return new PineClient(() => {
    const host = new PineHost(module)
    const worker: WorkerLike = {
      onmessage: null, onerror: null, terminate() {},
      postMessage(message) {
        const { id, job } = message as Request
        asked.push(job as Run)
        const outcome = host.answer(job)
        setTimeout(() => worker.onmessage?.({ data: { id, outcome } } as MessageEvent))
      },
    }
    return worker
  })
}
const source = library.find((s) => s.id === 'builtin:cross')!.source
const host = new PineHost(module)
const prepared = host.answer({ kind: 'prepare', source, market: null })
assert.ok(prepared.kind === 'prepared')
const [fast, slow] = prepared.prepared.inputs.map((s) => s.key) as [string, string]
const run = (bars: PackedBars): Run => ({
  kind: 'run', source, inputs: { [fast]: 10, [slow]: 30 }, properties: {}, now: 0, bars, series: [], market: { symbol: 'X', description: '', mintick: 0.01, timeframe: '60' },
})
const setup = { axes: [{ key: fast, from: 2, to: 8, step: 2 }, { key: slow, from: 10, to: 30, step: 10 }], goal: 'netProfit' as const, minTrades: 2, search: 3, test: 1 }
async function walked(bars: PackedBars, own = setup) {
  const asked: Run[] = []
  const walk = new Walk(run(bars), own, [client(asked), client(asked)])
  await walk.start()
  return { walk, asked, state: walk.state }
}

test('windows follow each other without a gap, only whole ones', () => {
  const windows = windowsOf(candles(7), setup)
  assert.deepEqual(windows.map((w) => [w.from, w.split, w.to].map((x) => (x - start) / week)), [[0, 3, 4], [1, 4, 5], [2, 5, 6]])
  assert.deepEqual(windowsOf(candles(3), setup), [])
  assert.deepEqual(windowsOf(new Float64Array(), setup), [])
  assert.deepEqual(windowsOf(candles(7), { search: 0, test: 1 }), [])
  const many = windowsOf(candles(40), { search: 1, test: 1 })
  assert.deepEqual([many.length, (many.at(-1)!.to - start) / week], [mostWindows, 39])
})

test('the search of a window knows nothing of its test', async () => {
  const bars = candles(7)
  const { asked, state } = await walked(bars)
  assert.deepEqual([state.phase, state.error, state.done, state.total], ['done', null, 36, 36])
  const searches = asked.filter((j) => j.brief)
  assert.equal(searches.length, 36)
  for (const j of searches) assert.equal(state.windows.some((w) => w.split === j.now && j.bars[0] === w.from && j.bars.at(-6)! < w.split && j.bars.length === 360 * 6), true)
  // Another future changes neither what was found nor how earlier tests went.
  const bent = await walked(candles(7, 5 * 168))
  assert.deepEqual(bent.state.windows.slice(0, 2), state.windows.slice(0, 2))
  assert.deepEqual(bent.state.windows[2]!.inputs, state.windows[2]!.inputs)
  assert.notEqual(bent.state.windows[2]!.tested, state.windows[2]!.tested)
})

test('a test has the numbers of a run by itself', async () => {
  const bars = candles(7)
  const { state } = await walked(bars)
  const w = state.windows[1]!
  const own = bars.slice(120 * 6, 600 * 6)
  const { equity, summary } = (host.answer({ ...run(own), inputs: w.inputs! }) as { result: Result }).result.tested!
  about(w.searched!, equity[359]! / summary.initialCapital - 1)
  about(w.tested!, equity[479]! / equity[359]! - 1)
  assert.equal(w.curve.length, 120)
  assert.ok(w.trades > 0)
})

test('other series end where the search does', async () => {
  const days = Float64Array.from(Array.from({ length: 60 }, (_, i) => [start + (i - 10) * 24 * hour + 12 * hour, 1, 1, 1, 1, 1]).flat())
  const asked: Run[] = []
  const walk = new Walk({ ...run(candles(5)), series: [{ key: { symbol: 'X', timeframe: '1D' }, bars: days }] }, setup, [client(asked)])
  await walk.start()
  const [w] = walk.state.windows
  // The day that began at noon before the border is still open there.
  for (const j of asked.filter((x) => x.brief && x.now === w!.split)) assert.equal(j.series[0]!.bars.at(-6), w!.split - 36 * hour)
})

const window = (searched: number | null, tested: number | null, curve: number[] = []): Window => ({ from: 0, split: 0, to: 0, inputs: null, searched, tested, trades: 0, curve })

test('what is left compares weeks with weeks', () => {
  const v = verdict([window(0.06, 0.01, [0.02, 0.01]), window(0.06, -0.02, [-0.03, -0.02]), window(null, null)], { search: 12, test: 4 })
  assert.deepEqual([v.count, v.positive], [2, 1])
  about(v.together, -0.01)
  about(v.kept!, -0.01 / 8 / (0.12 / 24))
  // From 1.02 down to 0.98, across the border between two tests.
  about(v.drawdown, 0.04 / 1.02)
  assert.equal(verdict([window(-0.01, 0.02)], { search: 12, test: 4 }).kept, null)
  assert.deepEqual(verdict([], { search: 12, test: 4 }), { count: 0, positive: 0, together: 0, drawdown: 0, kept: null })
})

test('too few trades leave a window empty, a mistake is told', async () => {
  const { state } = await walked(candles(5), { ...setup, minTrades: 1000 })
  assert.deepEqual([state.phase, state.error, state.windows[0]!.inputs, verdict(state.windows, setup).count], ['done', null, null, 0])
  const walk = new Walk({ ...run(candles(5)), source: '//@version=6\nstrategy("t")\nfoo()' }, setup, [client([])])
  await walk.start()
  assert.ok(walk.state.error)
  const stopped = new Walk(run(candles(5)), setup, [client([])])
  const going = stopped.start()
  stopped.stop()
  await going
  assert.equal(stopped.state.phase, 'stopped')
})
