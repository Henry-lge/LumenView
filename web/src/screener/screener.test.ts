import assert from 'node:assert/strict'
import { test } from 'node:test'
import { type Finding, isEarly, matches, minutesLeft, noFilter, quietOnes, readScreen, resultsOf, type Scan, symbolsIn } from './filter'
import { ScanStore } from './store'
import { w } from './words'

const finding = (symbol: string, part: Partial<Finding> = {}): Finding => ({
  symbol, time: 0, at: 0, price: 1, change: null, rsi: 50, atr: null, volume: 1, trend: 'bullish', above: true, sweep: null, break: null, ...part,
})
const scan = (findings: Finding[], part: Partial<Scan> = {}): Scan => ({
  id: 1, state: 'done', timeframe: 'H1', began: 0, ended: 1, total: 9, done: 9, empty: 0, from: 0, findings, ...part,
})

test('filters mean what they say, and unknown values match none', () => {
  const f = finding('A', { rsi: 25, sweep: { kind: 'swing', up: true, price: 1, ago: 2 }, break: { kind: 'choch', up: false, price: 1, ago: 1 } })
  const ok = (part: object, of = f) => matches(of, { ...noFilter, ...part })
  assert.ok(ok({}) && ok({ rsiTo: 30 }) && ok({ rsiFrom: 25, rsiTo: 25 }) && !ok({ rsiFrom: 30 }))
  assert.ok(!ok({ rsiTo: 30 }, finding('B', { rsi: null })) && !ok({ average: 'below' }, finding('B', { above: null })) && !ok({ volumeFrom: 0 }, finding('B', { volume: null })))
  assert.ok(ok({ trend: 'bullish' }) && !ok({ trend: 'ranging' }) && ok({ average: 'above' }) && !ok({ average: 'below' }))
  assert.ok(ok({ signal: 'sweep' }) && ok({ signal: 'sweepUp' }) && !ok({ signal: 'sweepDown' }) && !ok({ signal: 'sweep', within: 1 }))
  assert.ok(ok({ signal: 'chochDown' }) && !ok({ signal: 'chochUp' }) && !ok({ signal: 'bos' }))
})

test('the time that is left follows the pace so far', () => {
  const s = scan([], { state: 'running', began: 1000, total: 1723, done: 308 })
  assert.equal(minutesLeft(s, 1000 + 495_000), 38)
  assert.deepEqual([minutesLeft({ ...s, done: 9 }, 60_000), minutesLeft({ ...s, state: 'waiting' }, 60_000), minutesLeft({ ...s, state: 'done' }, 60_000)], [null, null, null])
  assert.equal(minutesLeft({ ...s, done: 1722 }, 1000 + 495_000), 1)
  // The first half may hold the quick ones only.
  assert.deepEqual([isEarly(s), isEarly({ ...s, done: 862 })], [true, false])
  assert.deepEqual([w.left(32, true), w.left(65, false)], ['noch etwa 32 Min., kann länger werden', 'noch etwa 1 Std. 5 Min.'])
})

test('closed markets are left out, unknown values come last', () => {
  const hour = 3_600_000
  const all = [
    finding('A', { time: 100 * hour, at: 98 * hour, change: null }), finding('B', { time: 101 * hour, at: 98.5 * hour, change: 1 }),
    finding('C', { time: 60 * hour, at: 98.6 * hour, change: 3 }), finding('D', { time: 100 * hour, at: 98.7 * hour, change: 2 }),
  ]
  assert.deepEqual([...quietOnes(all, 'H1')], ['C'])
  const names = (part: object) => resultsOf(scan(all), { ...readScreen({ sort: 'change' }), ...part }).map((f) => f.symbol)
  assert.deepEqual(names({}), ['B', 'D', 'A'])
  assert.deepEqual(names({ down: true, quiet: true }), ['C', 'D', 'B', 'A'])
})

test('saved filters keep only what is understood', () => {
  assert.deepEqual(readScreen({ rsiFrom: 101, rsiTo: 30, signal: 'x', scope: { path: 'Forex' }, timeframe: 'M1', within: 500 }), {
    ...noFilter, rsiTo: 30, scope: { path: 'Forex' }, timeframe: 'H1', sort: 'symbol', down: false,
  })
  const all = [{ name: 'A', path: 'Forex\\Majors\\A' }, { name: 'B', path: null }]
  assert.deepEqual([symbolsIn('all', all, []), symbolsIn({ path: 'Forex' }, all, []), symbolsIn('watchlist', all, ['Z'])], [['A', 'B'], ['A'], ['Z']])
})

test('the page asks only for findings it does not have', async () => {
  const found = ['A', 'B', 'C'].map((s) => finding(s))
  let now = scan([], { id: 5, state: 'idle' })
  let known = 0
  const asked: number[][] = []
  const store = new ScanStore({
    startScreener: async () => { now = scan([], { id: now.id + 1, state: 'running' }); known = 1 },
    stopScreener: async () => void (now = { ...now, state: 'stopped' }),
    readScreener: async (id, from) => {
      asked.push([id, from])
      const at = id === now.id ? from : 0
      return { ...now, from: at, findings: found.slice(at, known) }
    },
  }, 5)
  const off = store.subscribe(() => {})
  await store.start(['A'], 'H1')
  assert.deepEqual(store.snapshot().findings.map((f) => f.symbol), ['A'])
  known = 3
  now = { ...now, state: 'done' }
  await new Promise((r) => setTimeout(r, 30))
  assert.deepEqual(store.snapshot().findings.map((f) => f.symbol), ['A', 'B', 'C'])
  assert.deepEqual(asked, [[0, 0], [5, 0], [6, 1]])
  off()
})
