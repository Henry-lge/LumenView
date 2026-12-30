import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bar } from '../api'
import { aggregate, startOfMinutes } from '../core/aggregate'
import type { Timeframe } from '../core/feed'
import { end, order, Tape } from './tape'

const day = 86_400
/** A Monday. */
const monday = Date.UTC(2026, 5, 1) / 1000
const lengths: Partial<Record<Timeframe, number>> = { M1: 1, M5: 5, M15: 15, M30: 30, H1: 60, H4: 240, D1: 1440 }

/** Six weeks of minutes without weekends, and every larger candle made of them. */
const all = new Map<Timeframe, Bar[]>()
{
  const small: Bar[] = []
  let price = 100
  for (let t = monday; t < monday + 42 * day; t += 60) {
    if (((t - monday) / day) % 7 >= 5) continue
    const open = price
    price += Math.sin(t * 12.9898) * 0.5
    small.push({ time: t, open, high: Math.max(open, price) + 0.1, low: Math.min(open, price) - 0.1, close: price, volume: 3 })
  }
  for (const [tf, m] of Object.entries(lengths)) all.set(tf as Timeframe, aggregate(small, startOfMinutes(m)))
  all.set('W1', aggregate(small, (t) => monday - day + Math.floor((t - monday + day) / (7 * day)) * 7 * day))
  all.set('MN1', aggregate(small, (t) => Date.UTC(new Date(t * 1000).getUTCFullYear(), new Date(t * 1000).getUTCMonth(), 1) / 1000))
}

function setup(now = monday + 40 * day, without: Timeframe[] = [], begins: Partial<Record<Timeframe, number>> = {}) {
  const calls: string[] = []
  const tape = new Tape(async (_, tf, before, count) => {
    calls.push(tf)
    if (without.includes(tf)) return []
    return all.get(tf)!
      .filter((b) => b.time < (before || Infinity) && b.time >= (begins[tf] ?? 0)).slice(-count)
  }, () => now)
  return { tape, calls }
}
const known = (tf: Timeframe, at: number) => all.get(tf)!.filter((b) => end(b, tf) <= at)

test('shows no candle before it was over, and the running one only as far as it had come', async () => {
  const { tape } = setup()
  for (const at of [monday + 9 * day + 37_260, monday + 15 * day + 60, monday + 21 * day, monday + 12 * day + 5000]) {
    for (const tf of order) {
      const got = await tape.history('X', tf, 0, 300, at)
      const over = known(tf, at)
      const last = got.at(-1)!
      const running = end(last, tf) > at
      assert.deepEqual(running ? got.slice(0, -1) : got, over.slice(-(300 - (running && over.length >= 300 ? 1 : 0))), `${tf} ${at}`)
      if (!running) continue
      const minutes = known('M1', at).filter((b) => b.time >= last.time)
      assert.ok(minutes.length > 0)
      assert.equal(last.high, Math.max(...minutes.map((b) => b.high)))
      assert.equal(last.low, Math.min(...minutes.map((b) => b.low)))
      assert.equal(last.close, minutes.at(-1)!.close)
      assert.equal(last.open, minutes[0]!.open)
    }
  }
})

test('pages back without gaps and without doubles', async () => {
  const { tape } = setup()
  const at = monday + 30 * day + 4000
  let got = await tape.history('X', 'H1', 0, 50, at)
  for (;;) {
    const older = await tape.history('X', 'H1', got[0]!.time, 50, at)
    if (older.length === 0) break
    got = [...older, ...got]
  }
  assert.deepEqual(got.slice(0, -1), known('H1', at))
})

test('steps from candle to candle, over the weekend and back', async () => {
  const { tape } = setup()
  const friday = monday + 5 * day
  assert.equal(await tape.next('X', 'M5', friday - 300), friday)
  assert.equal(await tape.next('X', 'M5', friday), monday + 7 * day + 300)
  assert.equal(await tape.next('X', 'M5', monday + 7 * day + 60), monday + 7 * day + 300)
  assert.equal(await tape.previous('X', 'M5', monday + 7 * day + 300), friday)
  assert.equal(await tape.previous('X', 'M5', monday + 7 * day + 400), monday + 7 * day + 300)
})

test('ends at the present, where the running candle does not count', async () => {
  const now = monday + 10 * day + 1000
  const { tape } = setup(now)
  assert.equal(await tape.next('X', 'M5', now - 100), null)
  assert.equal(await tape.next('X', 'M5', now - 400), now - 100)
  assert.equal(await tape.next('Y', 'H1', now - 100), null)
})

test('tells when the broker has no candles so small', async () => {
  const { tape } = setup(undefined, ['M1', 'M5'])
  assert.equal(await tape.next('X', 'M1', monday + 10 * day), 'none')
  const at = monday + 10 * day + 1800 + 60
  assert.equal((await tape.history('X', 'H1', 0, 10, at)).at(-1)!.close, all.get('M30')!.find((b) => b.time === at - 1860)!.close)
  assert.ok((await tape.path('X', at - 7200, at)).steps.length > 0)
})

test('gives the whole way of the price once, and loads it only once', async () => {
  const { tape, calls } = setup()
  const [from, to] = [monday + 8 * day, monday + 8 * day + 3600]
  const path = await tape.path('X', from, to)
  assert.deepEqual(path.steps.map((p) => p.bar), known('M1', to).filter((b) => b.time >= from))
  const count = calls.length
  await tape.path('X', from, to)
  await tape.path('X', to, to + 3600)
  assert.equal(calls.length, count)
})

const extremes = (bars: Bar[]) => [Math.max(...bars.map((b) => b.high)), Math.min(...bars.map((b) => b.low))]
const inside = (from: number, to: number) => all.get('M1')!.filter((b) => b.time >= from && end(b, 'M1') <= to)
const ordered = (steps: { bar: Bar; end: number }[]) => steps.every((s, i) => i === 0 || s.bar.time >= steps[i - 1]!.end)

test('a long way leaves out nothing at its ends', async () => {
  const { tape } = setup()
  for (const [from, to] of [[monday + 7 * day + 120, monday + 18 * day + 37_380], [monday + 3 * day + 3660, monday + 38 * day + 3540], [monday + 60, monday + 240]] as const) {
    const { steps, sure } = await tape.path('X', from, to)
    const minutes = inside(from, to)
    assert.ok(sure && ordered(steps))
    assert.equal(steps[0]!.bar.time, from)
    assert.equal(steps.at(-1)!.end, to)
    assert.deepEqual(extremes(steps.map((s) => s.bar)), extremes(minutes))
    assert.equal(steps.reduce((n, s) => n + s.bar.volume, 0), minutes.length * 3)
  }
})

test('takes larger candles where the small ones do not reach back', async () => {
  const [from, to] = [monday + 8 * day + 300, monday + 9 * day + 7200]
  const { tape } = setup(undefined, [], { M1: monday + 8 * day + 43_200 + 120, M5: monday + 8 * day + 21_600 })
  const { steps, sure } = await tape.path('X', from, to)
  assert.ok(ordered(steps))
  assert.equal(steps.at(-1)!.end, to)
  // Only the first ten minutes are lost, and that is told.
  assert.equal(steps[0]!.bar.time, monday + 8 * day + 900)
  assert.equal(sure, false)
  assert.deepEqual(extremes(steps.map((s) => s.bar)), extremes(inside(monday + 8 * day + 900, to)))
  assert.equal((await tape.path('X', from + 600, to)).sure, true)
})

test('a minute without a price does not make the way coarser', async () => {
  const [from, to] = [monday + 8 * day, monday + 8 * day + 3600]
  const holes = new Tape(async (_, tf, before, count) => all.get(tf)!
    .filter((b) => b.time < before && !(tf === 'M1' && b.time === from + 1200)).slice(-count), () => monday + 40 * day)
  const quiet = await holes.path('X', from, to)
  assert.ok(quiet.steps.length >= 55)
  assert.deepEqual(extremes(quiet.steps.map((s) => s.bar)), extremes(inside(from, to)))
})
