import assert from 'node:assert/strict'
import test from 'node:test'
import type { Cot, Report, Yield } from './figures'
import { Followed } from './figures'
import { cotPane, yieldPane } from './panes'
import { correlation, DAY, knownAt, moodOf, round, together } from './reckon'
import { contracts, contractsShort, inPercent, moved, w } from './words'

const HOUR = DAY / 24
const bars = (times: number[]) => ({ length: times.length, time: (i: number) => times[i]! })
const rate = (day: number, tenYears: number, at = day * DAY + 21 * HOUR): Yield => ({ asOf: day * DAY, published: { at, certain: true }, tenYears })
const report = (day: number, spec: number): Report => ({
  market: 'EUR', asOf: day * DAY, published: { at: (day + 3) * DAY + 20 * HOUR, certain: true }, openInterest: 9,
  speculators: { long: Math.max(spec, 0), short: Math.max(-spec, 0) }, hedgers: { long: 0, short: spec }, small: { long: 1, short: 1 },
})
const source = { id: 'cot', on: true, origin: '', page: '', read: 1, asOf: null, failure: null }

test('a candle only knows what was out when it began', () => {
  const items = [rate(10, 4.1), rate(11, 4.2)]
  assert.deepEqual(knownAt(items, bars([10, 11, 12, 13].map((d) => d * DAY)), 0), [-1, 0, 1, 1])
  // 21:00 UTC is midnight at a broker three hours ahead.
  const hours = [20, 21, 23, 24].map((h) => 10 * DAY + h * HOUR)
  assert.deepEqual(knownAt(items, bars(hours), 0), [-1, 0, 0, 0])
  assert.deepEqual(knownAt(items, bars(hours), 3 * HOUR), [-1, -1, -1, 0])
})

test('several figures at once: the newest day counts, and an old one never replaces it', () => {
  const late = [rate(10, 1, 20 * DAY), rate(11, 2, 20 * DAY), rate(9, 3, 21 * DAY)]
  assert.deepEqual(knownAt(late, bars([19, 20, 21].map((d) => d * DAY)), 0), [-1, 1, 1])
})

test('the pane of COT has one block for each report and colours by side', () => {
  const cot: Cot = { source, markets: [{ id: 'EUR', name: '', reports: [report(5, -200), report(12, 300)] }] }
  const times = Array.from({ length: 14 }, (_, i) => (7 + i) * DAY)
  const c = cotPane(cot, bars(times), 0, { group: 'speculators', side: 'second' })
  assert.deepEqual(c.boxes!.map((b) => [b.left, b.right, b.top, b.bottom]), [[1.5, 8.37, 0, -200], [8.5, 13.37, 300, 0]])
  assert.deepEqual([c.plots![0]!.legend, c.plots![1]!.pane], [false, false])
  assert.deepEqual(cotPane({ source, markets: [] }, bars(times), 0, {}), { start: 7 * DAY }, 'nothing is made up')
  assert.deepEqual((yieldPane({ source, values: [rate(7, 4)] }, bars(times.slice(0, 2)), 0, {}).plots![0] as { values: unknown }).values, [null, 4])
})

test('how the yield and a price move together', () => {
  assert.equal(correlation([1, 2, 3], [2, 4, 6]), 1)
  assert.equal(correlation([1, 1], [2, 4]), null)
  const yields = Array.from({ length: 80 }, (_, i) => rate(i, 4 + Math.sin(i)))
  const days = yields.map((y, i) => ({ time: y.asOf, close: Math.exp(-0.001 * y.tenYears), i }))
  const both = together(yields, days)!
  assert.equal(both.days, 60)
  assert.ok(both.value < -0.99)
  assert.equal(together(yields, days.slice(0, 20)), null, 'too few days say nothing')
})

test('the sentence tells on which side they are and whether that is new', () => {
  assert.deepEqual([[-1, 2], [1, 2], [1, -2], [-1, -2], [1, 0], []].map(moodOf), ['forNew', 'for', 'againstNew', 'against', 'even', 'even'])
  assert.equal(w.cot.says.forNew(w.cot.markets.EUR!), 'Spekulanten setzen wieder auf den Euro.')
})

test('numbers with their sign', () => {
  assert.deepEqual([contracts(21000), contracts(-48200), contracts(0)], ['+21.000', '−48.200', '0'])
  assert.deepEqual([contractsShort(40000), contractsShort(-2500), contractsShort(0)], ['+40T', '−2,5T', '0'])
  assert.deepEqual([moved(-0.04, 2), moved(-0.001, 2), inPercent(-0.3)], ['−0,04', '0,00', '−0,3 %'])
  assert.deepEqual([38000, 21, 0, 260000].map(round), [40000, 20, 1, 400000])
  assert.match(w.cot.about('X', Date.UTC(2026, 11, 15), Date.UTC(2026, 11, 18), true), /^X\. Stand Dienstag, 15\.12\., veröffentlicht am 18\.12\. Kommt/)
})

test('asks only while somebody needs it and keeps what it had', async () => {
  let asked = 0
  const answers = [async () => 1, async () => { throw new Error() }]
  const f = new Followed(() => answers[asked++]!(), 1, 1e6)
  const [a, b] = [f.follow(), f.follow()]
  assert.equal(asked, 1)
  for (const until = Date.now() + 5000; asked < 2 && Date.now() < until;) await new Promise((r) => setTimeout(r, 1))
  await new Promise((r) => setTimeout(r, 5))
  assert.equal(f.cell.value, 1)
  a(); a(); b()
  assert.equal(asked, 2)
})
