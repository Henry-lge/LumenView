import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Dataset } from '../analysis/studies'
import type { Cot, Yields } from '../markets/figures'
import { withForeign } from './foreign'

const hour = 3_600_000
const day = 24 * hour
/** Hourly candles from day 10 on, on a clock two hours ahead of UTC. */
const table = (n: number, zone = true) => ({
  columns: ['atr'], rows: Array.from({ length: n }, (_, i) => ({ time: 10 * day + (i + 2) * hour, utc: zone ? 10 * day + i * hour : null, values: [i], label: 0, known: null, weight: null, part: 'train' })),
}) as unknown as Dataset
const out = (at: number) => ({ at, certain: true })
const rates = { values: [
  { asOf: 8 * day, published: out(9 * day), tenYears: 4 }, { asOf: 9 * day, published: out(10 * day + 3 * hour), tenYears: 4.25 },
] } as Yields
const side = (long: number, short: number) => ({ long, short })
const cot = { source: null, markets: [{ id: 'EUR', name: 'Euro', reports: [
  { market: 'EUR', asOf: 5 * day, published: out(10 * day + 2 * hour), openInterest: 100, speculators: side(30, 10), hedgers: side(5, 20), small: side(1, 1) },
] }] } as Cot

test('each figure counts from the first candle that closed after it came out', () => {
  const { columns, rows } = withForeign(table(4), { yields: rates, cot, vix: null }, hour)
  assert.deepEqual(columns, ['atr', 'us10y', 'us10y_change', 'cot_eur_speculators', 'cot_eur_hedgers', 'cot_eur_small'])
  assert.deepEqual(rows.map((r) => r.values), [[0, 4, null, null, null, null], [1, 4, null, 20, -15, 0], [2, 4.25, 0.25, 20, -15, 0], [3, 4.25, 0.25, 20, -15, 0]])
})

test('without the zone of the broker nothing is guessed', () => {
  assert.deepEqual(withForeign(table(1, false), { yields: rates, cot: null, vix: null }, hour).rows[0]!.values, [0, null, null])
})

test('a day of the VIX counts from its end, and the running one never', () => {
  const k = (time: number, close: number, closed: boolean) => ({ time, open: 1, high: 1, low: 1, close, tickVolume: 1, closed })
  const vix = [k(9 * day, 15, true), k(10 * day, 20, false)]
  assert.deepEqual(withForeign(table(2), { yields: null, cot: null, vix }, hour).rows.map((r) => r.values[1]), [15, 15])
  assert.deepEqual(withForeign(table(2), { yields: null, cot: null, vix: [k(10 * day, 20, true)] }, hour).rows.map((r) => r.values[1]), [null, null])
})
