import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { PendingOrder, Position } from '../core/trade'
import type { Profile } from '../analysis/studies'
import { readPlanning } from '../desk'
import { follow, marginOf, mineOf, priceOf, rowOf, rowsAround, stepOf, stopsAt, ticksAt } from './ladder'

test('the rows are five ticks apart and around the price', () => {
  assert.equal(priceOf(rowOf(5982.55, stepOf(0.1, 1)), 0.5, 1), 5982.5)
  assert.equal(priceOf(rowOf(1.068349, stepOf(null, 5)), stepOf(null, 5), 5), 1.06835)
  assert.deepEqual(rowsAround(10, 5), [12, 11, 10, 9, 8])
})

test('the ladder stands still until the price comes near its end', () => {
  assert.equal(follow(null, 100, 21), 100)
  assert.equal(follow(100, 107, 21), 100)
  assert.equal(follow(100, 108, 21), 108)
})

test('each row has the most ticks of its prices', () => {
  const profile = { bottom: 1, step: 0.1, rows: [0.2, 0.4, 1, 0.1] } as Profile
  // Finer than the profile: the same value more than once.
  assert.deepEqual([21, 22, 24].map((row) => ticksAt(profile, row, 0.05)), [0.2, 0.4, 1])
  // Coarser: the largest one.
  assert.equal(ticksAt(profile, 6, 0.2), 1)
  assert.deepEqual([ticksAt(profile, 100, 0.05), ticksAt(profile, 1, 0.05), ticksAt(null, 1, 0.05)], [0, 0, 0])
})

test('orders and stops of a position are in their rows', () => {
  const order = { ticket: '1', kind: 'limit', side: 'buy', volume: 1, price: 5978, sl: 5970, tp: null } as unknown as PendingOrder
  const position = { ticket: '2', side: 'buy', volume: 2, openPrice: 5980.8, sl: null, tp: 5986.1 } as unknown as Position
  const mine = mineOf([order, position], 0.5, (x) => ({ price: 'kind' in x ? x.price : null, sl: x.sl, tp: x.tp }))
  assert.deepEqual([...mine], [[11956, [{ ticket: '1', what: 'buy', volume: 1 }]], [11972, [{ ticket: '2', what: 'tp', volume: 2 }]]])
})

test('stops go to the side that belongs to them, and none is made up', () => {
  assert.deepEqual(stopsAt('buy', 5980, { sl: 8, tp: 12 }), { sl: 5972, tp: 5992 })
  assert.deepEqual(stopsAt('sell', 5980, { sl: 8, tp: null }), { sl: 5988, tp: null })
})

test('no margin without the leverage', () => {
  assert.equal(marginOf(1.1, 1, { unitValue: 100_000, leverage: 100 })!.toFixed(2), '1100.00')
  assert.equal(marginOf(1.1, 1, { unitValue: 100_000, leverage: null }), null)
  assert.equal(marginOf(null, 1, { unitValue: 1, leverage: 1 }), null)
})

test('a saved distance has to be a number above zero', () => {
  const read = (stops: unknown) => readPlanning({ stops }).stops
  assert.deepEqual(read({ EURUSD: { sl: 0.001, tp: 'x' }, US500: { sl: -1 }, X: 3 }), { EURUSD: { sl: 0.001, tp: null } })
  assert.deepEqual(read(null), {})
  assert.deepEqual([readPlanning({}).ladder, readPlanning({}).attach], [false, true])
})
