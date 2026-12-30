import assert from 'node:assert/strict'
import { test } from 'node:test'
import { aggregate, merged, startOfMinutes } from './aggregate'

const bar = (time: number, open: number, high: number, low: number, close: number) => ({ time, open, high, low, close, volume: 10 })

test('small candles make a larger one', () => {
  assert.equal(merged([]), null)
  assert.deepEqual(merged([bar(60, 2, 3, 1, 2.5), bar(120, 2.5, 5, 2, 4)], 0), { time: 0, open: 2, high: 5, low: 1, close: 4, volume: 20 })
})

test('gaps stay gaps, and candles begin at midnight again', () => {
  const m5 = [0, 300, 600, 3600, 86_100, 86_400].map((time, i) => bar(time, i, i + 1, i - 1, i))
  const got = aggregate(m5, startOfMinutes(10))
  assert.deepEqual(got.map((b) => b.time), [0, 600, 3600, 85_800, 86_400])
  assert.equal(got[0]!.high, 2)
  // 7 hours do not fit into a day.
  assert.equal(startOfMinutes(420)(86_400 + 60), 86_400)
})
