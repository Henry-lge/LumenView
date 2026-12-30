import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { PineClient, type WorkerLike } from './client'
import { PineHost } from './host'
import { library } from './library'
import { choose, forEngine, propertySpecs } from './properties'
import type { PackedBars, Request, Result, Summary, Value } from './protocol'
import { combinations, countOf, type Run, scoreOf, Search, valuesOf } from './search'

const module = new WebAssembly.Module(readFileSync('src/pine/generated/pine.wasm'))
const host = new PineHost(module)
const hour = 3_600_000
const start = Date.UTC(2026, 2, 2)
const strategy = (body: string, head = '') => `//@version=6\nstrategy("t", overlay = true, initial_capital = 10000${head})\n${body}\n`
const pack = (rows: number[][]): PackedBars => Float64Array.from(rows.flatMap((r, i) => [start + i * hour, ...r, 1]))
const run = (source: string, bars: PackedBars, properties: Record<string, Value> = {}): Run => ({
  kind: 'run', source, inputs: {}, properties, now: 0, bars, series: [], market: { symbol: 'X', description: '', mintick: 0.01, timeframe: '60' },
})
function tested(...args: Parameters<typeof run>) {
  const outcome = host.answer(run(...args))
  assert.equal(outcome.kind, 'result', JSON.stringify(outcome).slice(0, 200))
  return (outcome as { result: Result }).result.tested!
}
const about = (a: number, b: number) => assert.ok(Math.abs(a - b) < 1e-6, `${a} instead of ${b}`)
const flat = (n: number) => Array.from({ length: n }, () => [100, 100.2, 99.8, 100])

test('who buys pays the spread, at the way in or out', () => {
  for (const side of ['long', 'short']) {
    const source = strategy(`if bar_index == 1\n    strategy.entry("E", strategy.${side}, qty = 10)\nif bar_index == 4\n    strategy.close("E")`)
    const [none, some] = [tested(source, pack(flat(10))), tested(source, pack(flat(10)), { spread: 0.5 })]
    about(none.summary.netProfit, 0)
    about(some.summary.netProfit, -5)
    const [trade] = some.trades
    assert.deepEqual([trade!.entryPrice, trade!.exit!.price], side === 'long' ? [100.5, 100] : [100, 100.5])
  }
})

test('stops and targets of a sale look at the ask, those of a purchase at the bid', () => {
  const at = (side: string, levels: string, last: number[]) => tested(strategy(`if bar_index == 1
    strategy.entry("E", strategy.${side}, qty = 1)
strategy.exit("X", "E", ${levels})`), pack([...flat(4), last, ...flat(1)]), { spread: 0.5 }).trades[0]!.exit?.price
  // The bid stays below 101, the ask does not.
  about(at('short', 'stop = 101', [100, 100.6, 100, 100])!, 101)
  assert.equal(at('short', 'stop = 101', [100, 100.4, 100, 100]), undefined)
  // The bid gets to 99, the ask not.
  assert.equal(at('short', 'limit = 99', [100, 100, 98.8, 100]), undefined)
  about(at('short', 'limit = 99', [100, 100, 98.4, 100])!, 99)
  about(at('long', 'stop = 99', [100, 100, 98.9, 100])!, 99)
  about(at('long', 'limit = 101', [100, 101.1, 100, 100])!, 101)
  assert.equal(at('long', 'limit = 101', [100, 100.9, 100, 100]), undefined)
})

test('entries with a price wait for the ask when they buy', () => {
  const at = (side: string, price: string, last: number[]) => tested(strategy(`if bar_index == 1
    strategy.entry("E", strategy.${side}, qty = 1, ${price})`), pack([...flat(4), last, ...flat(1)]), { spread: 0.5 }).trades[0]?.entryPrice
  assert.equal(at('long', 'limit = 99', [100, 100, 98.7, 100]), undefined)
  about(at('long', 'limit = 99', [100, 100, 98.4, 100])!, 99)
  about(at('long', 'stop = 101', [100, 100.6, 100, 100])!, 101)
  assert.equal(at('short', 'stop = 99.5', [100, 100, 99.6, 100]), undefined)
  // Beyond the price right at the open.
  about(at('long', 'limit = 99', [98, 98, 98, 98])!, 98.5)
})

test('an open sale is worth what buying it back costs', () => {
  const got = tested(strategy('if bar_index == 1\n    strategy.entry("E", strategy.short, qty = 10)'), pack(flat(6)), { spread: 0.5 })
  about(got.summary.openProfit, -5)
  about(got.trades[0]!.profit, -5)
  about(got.equity.at(-1)!, 9995)
})

const terms = { contractSize: 100_000, unitValue: 90_000, leverage: 30 }
const declared = { default_qty_type: 'percent_of_equity', default_qty_value: 50, margin_long: 100, margin_short: 100, commission_type: 'percent', commission_value: 0 }

test('lots become units, points a price and the commission the money of the price', () => {
  assert.deepEqual(forEngine(declared, { default_qty_value: 10 }, 0.00001, null), { default_qty_value: 10 })
  const got = forEngine(declared, { default_qty_type: 'lots', default_qty_value: 0.2, commission_type: 'cash_per_lot', commission_value: 3, spread: 6 }, 0.00001, terms)!
  assert.deepEqual([got.default_qty_type, got.default_qty_value, got.commission_type], ['fixed', 20_000, 'cash_per_contract'])
  about(Number(got.spread), 0.00006)
  // 3 EUR per lot are 3.33 USD, and a lot has 100,000 units.
  about(Number(got.commission_value) * 100_000, 3 / 0.9)
  about(Number(got.margin_long), 3.3333)
  // Fifty percent do not turn into fifty lots.
  assert.equal(forEngine(declared, { default_qty_type: 'lots' }, 0.00001, terms)!.default_qty_value, 10_000)
  assert.equal(forEngine(declared, { default_qty_type: 'lots' }, 0.00001, null), null)
  assert.equal(forEngine(declared, { commission_type: 'cash_per_lot' }, 0.00001, { ...terms, unitValue: null }), null)
  assert.equal(propertySpecs(declared, { default_qty_type: 'lots' }, terms).find((s) => s.key === 'margin_long')!.defval, 3.3333)
})

test('a number does not outlive its kind', () => {
  const own = { default_qty_type: 'percent_of_equity', default_qty_value: 50, commission_value: 0.1 }
  assert.deepEqual(choose(own, { default_qty_type: 'lots' }), { default_qty_type: 'lots', commission_value: 0.1 })
  assert.deepEqual(choose(own, { default_qty_type: 'lots', default_qty_value: 2 }), { ...own, default_qty_type: 'lots', default_qty_value: 2 })
  assert.deepEqual(choose(own, { default_qty_value: 20 }), { ...own, default_qty_value: 20 })
  // 0.1 percent of the script do not become 0.1 per order.
  assert.equal(forEngine({ ...declared, commission_value: 0.1 }, { commission_type: 'cash_per_order' }, 0.01, null)!.commission_value, 0)
})

test('one lot on 10,000 trades with the leverage of the account', () => {
  const source = strategy('if bar_index == 1\n    strategy.entry("E", strategy.long)\nif bar_index == 4\n    strategy.close("E")')
  const bars = pack(Array.from({ length: 8 }, () => [1.1, 1.101, 1.099, 1.1]))
  const own = { default_qty_type: 'lots', default_qty_value: 1, commission_type: 'cash_per_lot', commission_value: 3 }
  const got = tested(source, bars, forEngine(declared, own, 0.00001, terms)!)
  assert.deepEqual([got.summary.trades, got.trades[0]!.qty], [1, 100_000])
  about(got.summary.netProfit, -2 * 3 / 0.9)
  // Without leverage the account cannot pay for it.
  assert.equal(tested(source, bars, forEngine(declared, { ...own, margin_long: 100 }, 0.00001, terms)!).summary.trades, 0)
})

test('values of an axis, and a fair choice if there are too many', () => {
  assert.deepEqual(valuesOf({ key: 'a', from: 0.1, to: 0.5, step: 0.1 }), [0.1, 0.2, 0.3, 0.4, 0.5])
  for (const bad of [{ from: 2, to: 1, step: 1 }, { from: 1, to: 2, step: 0 }, { from: NaN, to: 1, step: 1 }]) assert.deepEqual(valuesOf({ key: 'a', ...bad }), [])
  const axes = [{ key: 'a', from: 1, to: 3, step: 1 }, { key: 'b', from: 1, to: 2, step: 1 }]
  assert.equal(new Set(combinations(axes).map((x) => JSON.stringify(x))).size, 6)
  const many = [{ key: 'a', from: 1, to: 100, step: 1 }, { key: 'b', from: 1, to: 100, step: 1 }]
  const some = combinations(many, 200)
  assert.equal(countOf(many), 10_000)
  assert.equal(new Set(some.map((x) => JSON.stringify(x))).size, 200)
  assert.deepEqual(combinations(many, 200), some)
})

test('too few trades do not count, and no loss is the best factor', () => {
  const s = { trades: 5, netProfit: 10, profitFactor: null, maxDrawdown: 5, sharpe: 1 } as Summary
  assert.equal(scoreOf(s, 'netProfit', 6), null)
  assert.equal(scoreOf(s, 'calm', 5), 2)
  assert.ok(scoreOf(s, 'profitFactor', 5)! > 1e9)
  assert.equal(scoreOf({ ...s, trades: 0 }, 'netProfit', 0), null)
})

/** Runs the real engine, and notes what it was asked. */
function workers(asked: Run[]) {
  return () => {
    const own = new PineHost(module)
    const worker: WorkerLike = {
      onmessage: null, onerror: null, terminate() {},
      postMessage(message) {
        const { id, job } = message as Request
        asked.push(job as Run)
        const outcome = own.answer(job)
        setTimeout(() => worker.onmessage?.({ data: { id, outcome } } as MessageEvent))
      },
    }
    return worker
  }
}
const wave = pack(Array.from({ length: 1000 }, (_, i) => {
  const at = (n: number) => 100 + 5 * Math.sin(n / 9) + Math.sin(n * 1.7)
  const [open, close] = [at(i), at(i + 1)]
  return [open, Math.max(open, close) + 0.2, Math.min(open, close) - 0.2, close]
}))
const cross = library.find((s) => s.id === 'builtin:cross')!.source

test('finds the best values without a look at the rest, and tells how they did there', async () => {
  const asked: Run[] = []
  const days = Float64Array.from(Array.from({ length: 41 }, (_, i) => [start + i * 24 * hour, 1, 1, 1, 1, 1]).flat())
  const base: Run = { ...run(cross, wave), inputs: { fast: 10, slow: 30 }, series: [{ key: { symbol: 'X', timeframe: '1D' }, bars: days }] }
  const inputs = Object.keys(base.inputs)
  const prepared = host.answer({ kind: 'prepare', source: cross, market: null })
  assert.ok(prepared.kind === 'prepared')
  const keys = prepared.prepared.inputs.map((s) => s.key)
  assert.equal(keys.length, inputs.length)
  const search = new Search({ ...base, inputs: { [keys[0]!]: 10, [keys[1]!]: 30 } }, {
    axes: [{ key: keys[0]!, from: 2, to: 8, step: 2 }, { key: keys[1]!, from: 10, to: 30, step: 10 }], goal: 'netProfit', minTrades: 3,
  }, [new PineClient(workers(asked)), new PineClient(workers(asked))])
  await search.start()
  const { state } = search
  assert.deepEqual([state.phase, state.done, state.trials.length, state.error], ['done', 13, 12, null])
  const first = asked.filter((j) => j.brief)
  assert.equal(first.length, 13)
  assert.ok(first.every((j) => j.bars.length === 700 * 6 && j.now === state.split))
  // Hour 700 is within day 29, whose close is not known yet.
  assert.ok(first.every((j) => j.series[0]!.bars.length === 29 * 6))
  const scores = state.trials.map((x) => x.score ?? -Infinity)
  assert.deepEqual(scores, scores.toSorted((a, b) => b - a))
  const best = state.trials[0]!
  const whole = tested(cross, wave.slice(), {})
  assert.ok(whole.trades.length > 0)
  // The same numbers as a test of its own.
  const alone = (host.answer({ ...base, inputs: best.inputs, bars: wave.slice(0, 700 * 6) }) as { result: Result }).result.tested!
  about(best.summary!.netProfit, alone.summary.netProfit)
  const full = (host.answer({ ...base, inputs: best.inputs, bars: wave.slice() }) as { result: Result }).result.tested!
  about(best.later!.profit, full.equity.at(-1)! - full.equity[699]!)
  assert.ok(state.current!.summary)
})

test('can be stopped, and says why nothing works', async () => {
  const setup = { axes: [{ key: 'x', from: 1, to: 500, step: 1 }], goal: 'netProfit' as const, minTrades: 1 }
  const stopped = new Search(run(cross, wave), setup, [new PineClient(workers([]))])
  const going = stopped.start()
  stopped.stop()
  await going
  assert.equal(stopped.state.phase, 'stopped')
  const broken = new Search(run('//@version=6\nstrategy("t")\nfoo()', wave), { ...setup, axes: [{ key: 'x', from: 1, to: 3, step: 1 }] }, [new PineClient(workers([]))])
  await broken.start()
  assert.equal(broken.state.phase, 'done')
  assert.ok(broken.state.error)
})
