import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Quote, RecordedDay, RecordedTick, State } from '../api'
import type { Timeframe } from '../core/feed'
import { type Contract, type OrderRequest, type Portfolio, trade } from '../core/trade'
import { live } from '../live'
import { Replay } from './replay'
import { Tape } from './tape'
import { joined, type Recorder, spansOf, Ticks } from './ticks'
import { Venue } from './venue'

const monday = Date.UTC(2026, 5, 1) / 1000
/** Two minutes past nine, where the recording begins. */
const begin = monday + 9 * 3600 + 120

const tick = (time: number, bid: number, gap: RecordedTick['gap'] = null, spread = 0.2): RecordedTick =>
  ({ time: time * 1000, at: 0, bid, ask: bid + spread, last: null, volume: null, gap })

/** Two each second for five minutes, then three minutes of nothing, then five more. */
const ticks: RecordedTick[] = []
for (let s = 0; s < 780; s++) {
  if (s >= 300 && s < 480) continue
  const price = 100 + s / 100
  ticks.push(tick(begin + s, price, s === 0 ? 'closed' : s === 480 ? 'connection' : null), tick(begin + s, price + 0.005))
}
const days: RecordedDay[] = [{
  day: monday * 1000, count: ticks.length, first: begin * 1000, last: (begin + 779) * 1000, damaged: false,
  gaps: [{ from: (begin + 299) * 1000, to: (begin + 480) * 1000, kind: { notRecorded: 'connection' } }],
}]

function recorder(most = 100): Recorder & { calls: number } {
  return {
    calls: 0,
    days: async () => days,
    async ticks(_, from, to) {
      this.calls++
      const all = ticks.filter((t) => t.time >= from && t.time < to)
      return { ticks: all.slice(-most), more: all.length > most, damaged: false }
    },
  }
}

/** Minutes that agree with the ticks as far as there are any. */
const minutes = Array.from({ length: 600 }, (_, i) => {
  const time = monday + 9 * 3600 - 3600 + i * 60
  const open = 100 + (time - begin) / 100
  return { time, open, high: open + 0.595, low: open, close: open + 0.595, volume: 120 }
})
const fetch = async (_: string, tf: Timeframe, before: number, count: number) =>
  tf === 'M1' ? minutes.filter((b) => b.time < (before || Infinity)).slice(-count) : []
const present = () => monday + 86_400

test('knows where nothing was missed', () => {
  assert.deepEqual(spansOf(days), [{ from: begin, to: begin + 300 }, { from: begin + 480, to: begin + 780 }])
  assert.deepEqual(spansOf([]), [])
})

test('every tick has a moment of its own, within its second', async () => {
  const r = recorder()
  const t = new Ticks(r)
  const all = await t.read('X', begin - 60, begin + 300)
  assert.equal(all.length, 600)
  assert.ok(all.every((x, i) => i === 0 || x.time > all[i - 1]!.time))
  assert.ok(all.every((x, i) => Math.floor(x.time) === begin + Math.floor(i / 2) && x.time > Math.floor(x.time)))
  const { calls } = r
  await t.read('X', begin, begin + 200)
  assert.equal(r.calls, calls, 'loads nothing twice')
})

test('no step leads over a gap', async () => {
  const t = new Ticks(recorder())
  assert.equal(await t.next('X', begin - 60), null)
  let at = begin
  let count = 0
  for (let n = await t.next('X', at); n; n = await t.next('X', at)) [at, count] = [n.time, count + 1]
  assert.deepEqual([count, Math.floor(at)], [600, begin + 299])
  assert.equal(await t.last('X', begin + 400), null, 'the last price before the gap is no price in it')
  assert.equal(await t.last('X', begin), null)
  assert.equal(await t.covers('X', begin + 10, begin + 500), false)
  assert.equal(await t.bar('X', begin + 240, begin + 400), false)
})

test('the candle that runs is as far as its ticks', async () => {
  const tape = new Tape(fetch, present, new Ticks(recorder()))
  const at = begin + 90.9
  const m1 = await tape.running('X', 'M1', at)
  assert.deepEqual([m1!.time, m1!.open, m1!.close, m1!.volume], [begin + 60, 100.6, 100.905, 62])
  const m5 = await tape.running('X', 'M5', at)
  assert.deepEqual([m5!.time, m5!.close], [begin - 120, 100.905])
  assert.equal((await new Tape(fetch, present).running('X', 'M5', at))!.close, minutes.find((b) => b.time === begin)!.close)
})

const contract: Contract = {
  tickSize: 0.01, volumeMin: 0.01, volumeMax: 10, volumeStep: 0.01, unitValue: 100, stopsDistance: 0, canBuy: true, canSell: true,
}
const real: Portfolio = { accountId: 'real', currency: 'EUR', balance: 5, credit: 0, kind: 'demo', blocked: null, positions: [], orders: [], unclear: [], checking: [], problem: null }
const order: OrderRequest = { clientOrderId: 'x', symbol: 'X', side: 'buy', kind: 'market', volume: 1, price: null, stopLimitPrice: null, sl: null, tp: null }

async function setup() {
  live.state.set({ phase: 'online', server: 'Demo', since: 0, simulation: true, clockOffset: 0 } as State)
  live.portfolio.set(real)
  live.quote('X').set({ symbol: 'X', bid: 999, ask: 1000, digits: 3, serverTime: 0, received: 0 } as Quote)
  const venue = new Venue()
  venue.load(null, async () => true)
  venue.connect({ contract: () => contract, sending: () => false, unsaved() {} })
  const replay = new Replay(venue, fetch, present, recorder())
  replay.active = 'X'
  replay.setStep('tick')
  await replay.start(begin)
  return { venue, replay, quote: () => venue.quote('X').value! }
}

test('goes tick by tick with the spread of then, and back', async () => {
  const { replay, quote } = await setup()
  assert.equal(replay.state.value.phase, 'on')
  await replay.forward()
  assert.deepEqual([quote().bid, quote().ask, quote().serverTime], [100, 100.2, begin])
  await replay.forward()
  await replay.forward()
  assert.deepEqual([quote().bid, quote().ask, quote().serverTime, replay.state.value.used], [100.01, 100.21, begin + 1, 'tick'])
  await replay.back()
  assert.deepEqual([quote().bid, quote().serverTime], [100.005, begin])
})

test('says so where ticks are missing, and takes them again after that', async () => {
  const { replay } = await setup()
  await replay.seek(begin + 300)
  await replay.forward()
  assert.deepEqual([replay.state.value.at, replay.state.value.used, replay.state.value.note], [begin + 360, 'M1', 'noTicks'])
  await replay.forward()
  await replay.forward()
  assert.equal(replay.state.value.at, begin + 480)
  await replay.forward()
  assert.deepEqual([replay.state.value.used, replay.state.value.note], ['tick', null])
})

test('fills at the ask of the tick, and a stop at its own', async () => {
  const { venue, replay } = await setup()
  for (let i = 0; i < 3; i++) await replay.forward()
  const placed = await trade.place(venue.portfolio.value!.accountId, { ...order, tp: 100.3 })
  assert.equal(placed.price, 100.21)
  // Bids from 100.30 on, a second later each time by 0.01.
  for (let i = 0; i < 70 && venue.portfolio.value!.positions.length; i++) await replay.forward()
  assert.equal(venue.portfolio.value!.positions.length, 0)
  assert.equal(Math.floor(replay.state.value.at), begin + 30)
  assert.equal(replay.state.value.note, null)
})

test('tells what a day has, and which tick it is', async () => {
  const day = Date.UTC(2026, 5, 3) / 1000
  const of = (h: number, count: number, gaps: RecordedDay['gaps'] = []) => ({ day: (day + h * 3600) * 1000, count, first: 0, last: 0, gaps, damaged: false })
  const ms = (h: number) => (day + h * 3600) * 1000
  // Closed from 22:00 on the day before to 9:00, and from 12:00 to 13:00.
  const gap = (from: number, to: number) => ({ from: ms(from), to: ms(to), kind: { notRecorded: 'closed' as const } })
  const days = [
    { ...of(-24, 1), first: ms(-10), last: ms(-2) },
    { ...of(0, 4), first: ms(9), last: ms(15), gaps: [gap(-2, 9), gap(12, 13)] },
  ]
  const all = [-10, 9, 11, 13, 15].map((h) => ({ time: ms(h), at: ms(h), bid: 1, ask: 2, last: null, volume: null, gap: null }))
  const ticks = new Ticks({ days: async () => days, ticks: async (_, from, to) => ({ ticks: all.filter((t) => t.time >= from && t.time < to), more: false, damaged: false }) })
  const at = (h: number) => ticks.day('X', day + h * 3600)
  const hours = (r: { from: number; to: number }[]) => r.map((p) => [(p.from - day) / 3600, Math.floor((p.to - day) / 3600)])
  const r = await at(14)
  assert.deepEqual([r.day, hours(r.parts), r.count, r.passed, (r.since! - day) / 3600, r.earlier], [day, [[9, 12], [13, 15]], 4, 3, 13, true])
  assert.deepEqual([(await at(12.5)).since, (await at(12.5)).passed, (await at(40)).count], [null, 2, 0])
})

/** A file with milliseconds from nine to half past nine, on a day of which only 9:10 to 9:20 was recorded. */
const file = monday - 86_400 * 3 + 9 * 3600
const fileTick = (ms: number, bid: number) => tick(file + ms / 1000, bid)
const fromFile = [fileTick(3660, 1), fileTick(3660, 2), fileTick(3700, 3), fileTick(60_000, 4), fileTick(700_000, 5), fileTick(1_500_000, 6), fileTick(1_800_000, 7)]
const both: Recorder = {
  days: async () => [{ day: (file - 9 * 3600) * 1000, count: 2, first: (file + 600) * 1000, last: (file + 1199) * 1000, gaps: [], damaged: false }],
  ticks: async (_, from, to) => ({ ticks: [tick(file + 600, 50), tick(file + 1199, 51)].filter((t) => t.time >= from && t.time < to), more: false, damaged: false }),
  importedTimes: async () => ({ placed: true, certain: false, spans: [[file * 1000 + 3660, file * 1000 + 1_800_001]] }),
  importedTicks: async (_, from, to) => ({ ticks: fromFile.filter((t) => t.time >= from && t.time < to), more: false, damaged: false }),
}

test('takes imported ticks where none were recorded', async () => {
  assert.deepEqual(joined([{ from: 2, to: 3 }, { from: 5, to: 9 }], [{ from: 1, to: 6 }, { from: 7, to: 8 }]), [
    { from: 1, to: 2, origin: 'import' }, { from: 2, to: 3, origin: 'own' }, { from: 3, to: 5, origin: 'import' }, { from: 5, to: 9, origin: 'own' },
  ])
  const t = new Ticks(both)
  let at = file + 3.66
  const seen: number[] = []
  for (let n = await t.next('X', at); n; n = await t.next('X', at)) {
    assert.ok(n.time > at)
    seen.push(n.bid)
    at = n.time
  }
  assert.deepEqual(seen, [1, 2, 3, 4, 50, 51, 6, 7], 'the own ones count where both have some')
  assert.deepEqual((await t.read('X', file, file + 3600)).map((x) => x.bid), seen)
  assert.ok((await t.last('X', file + 3.7))!.time < file + 3.661, 'within its millisecond')
  assert.deepEqual([(await t.last('X', file + 1300))!.bid, await t.last('X', file)], [51, null])
  // A tick at the full minute belongs to the candle that begins there.
  assert.equal((await t.read('X', file, file + 60)).length, 3)
  const d = await t.day('X', file + 1300)
  assert.deepEqual([d.parts.map((p) => p.origin), d.gaps, d.count, d.passed, d.origin, d.since! - file, d.certain], [['import', 'own', 'import'], 0, 8, 6, 'import', (file + 3.66) - file, false])
  assert.equal((await t.day('X', file + 700)).origin, 'own')
})

test('says that imported ticks cannot be placed, and does without them if they cannot be read', async () => {
  const none = { days: async () => [], ticks: both.ticks }
  const t = new Ticks({ ...none, importedTimes: async () => ({ placed: false, certain: true, spans: [] }) })
  const d = await t.day('X', file)
  assert.deepEqual([d.unplaced, d.count, d.origin], [true, 0, null])
  const broken = new Ticks({ ...none, importedTimes: async () => { throw new Error() } })
  assert.equal((await broken.day('X', file)).unplaced, false)
})
