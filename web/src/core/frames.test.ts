import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bar } from '../api'
import { endOf, type Frame, fromPine, pineFrame, readFrame, serverFrame, startOf, withOwnFrames } from './frames'
import type { Timeframe } from './feed'

const day = 86_400
const bar = (time: number, close = time): Bar => ({ time, open: close, high: close + 1, low: close - 1, close, volume: 1 })

test('reads timeframes with one name for each length', () => {
  const read = Object.entries({ m10: 'M10', M120: 'H2', 90: 'M90', H24: 'D1', H12: 'H12', W2: 'W2', MN3: 'MN3', D2: null, H13: null, MN5: null, M0: null, X: null, W5: null })
  for (const [text, name] of read) assert.equal(readFrame(text), name, text)
  assert.equal(readFrame(5), null)
})

test('finds the largest candles of the server that fit', () => {
  const from: [Frame, Timeframe][] = [['M10', 'M5'], ['M7', 'M1'], ['M45', 'M15'], ['H2', 'H1'], ['M90', 'M30'], ['H8', 'H4'], ['H12', 'H4'], ['W2', 'W1'], ['MN3', 'MN1'], ['H4', 'H4']]
  for (const [own, server] of from) assert.equal(serverFrame(own), server, own)
})

test('Pine has its own names', () => {
  for (const [own, pine] of [['M10', '10'], ['H2', '120'], ['D1', '1D'], ['W2', '2W'], ['MN3', '3M']] as const) {
    assert.equal(pineFrame(own), pine)
    assert.equal(fromPine(pine), own)
  }
  assert.equal(fromPine('M'), 'MN1')
  assert.equal(fromPine(''), null)
  assert.equal(fromPine('30S'), null)
})

test('candles begin at midnight, on Sundays and with the quarter', () => {
  const at = (...x: [number, number, number, number?]) => Date.UTC(...x) / 1000
  assert.equal(startOf('H5')(at(2026, 11, 29, 23)), at(2026, 11, 29, 20))
  assert.equal(endOf('H5', at(2026, 11, 29, 20) * 1000), at(2026, 11, 30) * 1000)
  assert.equal(new Date(startOf('W1')(at(2026, 11, 29)) * 1000).getUTCDay(), 0)
  assert.equal(startOf('MN3')(at(2026, 11, 29)), at(2026, 9, 1))
  assert.equal(endOf('MN3', at(2026, 9, 1) * 1000), at(2027, 0, 1) * 1000)
})

/** A server with M5 candles from `first` on, that sends at most 7 at once. */
function server(count: number, first = 100 * day + 300) {
  const all = Array.from({ length: count }, (_, i) => bar(first + i * 300))
  let send = (_: Bar[]) => {}
  let asked = 0
  const source = withOwnFrames({
    async history(_symbol, timeframe, before, wanted) {
      asked++
      assert.equal(timeframe, 'M5')
      return all.filter((b) => !before || b.time < before).slice(-Math.min(7, wanted))
    },
    follow: (_symbol, _timeframe, onBars) => ((send = onBars), () => {}),
  })
  return { all, source, send: (bars: Bar[]) => send(bars), asked: () => asked }
}

test('pages of made candles fit together without a cut one', async () => {
  const { all, source } = server(40)
  let bars: Bar[] = []
  for (;;) {
    const got = await source.history('X', 'M20', bars[0]?.time ?? 0, 100)
    if (got.length === 0) break
    bars = [...got, ...bars]
  }
  const sums = new Map<number, number>()
  for (const b of all) sums.set(startOf('M20')(b.time), (sums.get(startOf('M20')(b.time)) ?? 0) + 1)
  assert.deepEqual(bars.map((b) => [b.time, b.volume]), [...sums])
})

test('the running candle has all its small ones, also after an interruption', async () => {
  const { all, source, send } = server(12, 100 * day)
  const seen = new Map<number, Bar>()
  source.follow('X', 'M20', (bars) => bars.forEach((b) => seen.set(b.time, b)))
  const settle = () => new Promise((r) => setTimeout(r, 1))
  send([all.at(-1)!])
  await settle()
  assert.equal(seen.get(100 * day + 2400)!.volume, 4)
  const add = (n: number) => { const b = bar(100 * day + n * 300, 9000 + n); all.push(b); return b }
  send([add(12)])
  assert.deepEqual([seen.get(100 * day + 3600)!.volume, seen.get(100 * day + 3600)!.close], [1, 9012])
  // Nobody tells of the candles 13 and 14.
  add(13)
  add(14)
  send([add(15)])
  await settle()
  assert.equal(seen.get(100 * day + 3600)!.volume, 4)
  assert.equal(seen.get(100 * day + 3600)!.high, 9016)
})
