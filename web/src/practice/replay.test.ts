import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bar, Quote, State } from '../api'
import { aggregate, startOfMinutes } from '../core/aggregate'
import type { Timeframe } from '../core/feed'
import { type Contract, type OrderRequest, type Portfolio, trade } from '../core/trade'
import { live } from '../live'
import { Replay } from './replay'
import { end } from './tape'
import { Venue } from './venue'

const contract: Contract = {
  tickSize: 0.01, volumeMin: 0.01, volumeMax: 10, volumeStep: 0.01, unitValue: 100, stopsDistance: 0, canBuy: true, canSell: true,
}
const day = 86_400
const monday = Date.UTC(2026, 5, 1) / 1000
const minutes: Bar[] = []
for (let t = monday; t < monday + 5 * day; t += 60) {
  // Up by one per hour, down a little in each.
  const at = 100 + (t - monday) / 3600
  minutes.push({ time: t, open: at, high: at + 0.02, low: at - 0.02, close: at + 1 / 60, volume: 1 })
}
const all: Partial<Record<Timeframe, Bar[]>> = { M1: minutes, M15: aggregate(minutes, startOfMinutes(15)), H1: aggregate(minutes, startOfMinutes(60)), D1: aggregate(minutes, startOfMinutes(1440)) }

const real: Portfolio = { accountId: 'real', currency: 'EUR', balance: 5, credit: 0, kind: 'demo', blocked: null, positions: [], orders: [], unclear: [], checking: [], problem: null }
const order: OrderRequest = { clientOrderId: 'x', symbol: 'X', side: 'buy', kind: 'market', volume: 1, price: null, stopLimitPrice: null, sl: null, tp: null }

async function setup(timeframe: Timeframe = 'M15') {
  let sending = false
  live.state.set({ phase: 'online', server: 'Demo', since: 0, simulation: true, clockOffset: 0 } as State)
  live.portfolio.set(real)
  live.quote('X').set({ symbol: 'X', bid: 999, ask: 999.5, digits: 2, serverTime: 0, received: 0 } as Quote)
  const venue = new Venue()
  venue.load(null, async () => true)
  venue.connect({ contract: () => contract, sending: () => sending, unsaved() {} })
  venue.choose({ spread: 0 })
  let fetches = 0
  const replay = new Replay(venue, async (_, tf, before, count) => (fetches++, all[tf] ?? []).filter((b) => b.time < before).slice(-count), () => monday + 5 * day)
  /** What a chart would hold. */
  const chart = {
    market: { symbol: 'X', timeframe }, bars: new Map<number, Bar>(), reloads: 0, emptied: 0, off: () => {},
    reload(empty: boolean) {
      this.reloads++
      if (empty) this.emptied++
      this.off()
      this.bars.clear()
      if (!replay.isOn()) return
      this.off = replay.source.follow('X', timeframe, (bars) => bars.forEach((b) => this.bars.set(b.time, b)))
      void replay.source.history('X', timeframe, 0, 100).then((bars) => bars.forEach((b) => this.bars.has(b.time) || this.bars.set(b.time, b)))
    },
  }
  replay.attach(chart)
  replay.active = 'X'
  const begin = monday + 2 * day
  await replay.start(begin)
  const settle = () => new Promise((r) => setTimeout(r, 5))
  await settle()
  return { venue, replay, chart, fetched: () => fetches, begin, settle, send: (on: boolean) => void (sending = on), book: () => venue.portfolio.value! }
}

test('steps on, and no price or candle is from later', async () => {
  const { venue, replay, chart, begin } = await setup()
  assert.equal(venue.mode.value, 'replay')
  for (let i = 1; i <= 6; i++) {
    assert.ok(await replay.forward())
    const { at } = replay.state.value
    assert.equal(at, begin + i * 900)
    const last = [...chart.bars.values()].at(-1)!
    assert.equal(end(last, 'M15'), at)
    assert.equal(venue.quote('X').value!.bid, last.close)
    assert.equal(venue.quote('X').value!.serverTime, at)
  }
})

test('builds a large candle out of small steps', async () => {
  const { replay, chart, begin } = await setup('H1')
  replay.setStep('M15')
  await replay.forward()
  await replay.forward()
  const bar = chart.bars.get(begin)!
  const own = minutes.filter((b) => b.time >= begin && b.time < begin + 1800)
  assert.deepEqual([bar.high, bar.close, bar.volume], [Math.max(...own.map((b) => b.high)), own.at(-1)!.close, 30])
})

test('live prices never get into the replay', async () => {
  const { venue } = await setup()
  const before = venue.quote('X').value
  live.quote('X').set({ symbol: 'X', bid: 1, ask: 2, digits: 2, serverTime: 0, received: 0 })
  assert.equal(venue.quote('X').value, before)
  live.portfolio.set({ ...real, balance: 77 })
  assert.equal(venue.portfolio.value!.balance, 10_000)
})

test('trades, and going back takes that back', async () => {
  const { replay, book, begin, settle } = await setup()
  const { accountId } = book()
  const at = replay.state.value.at
  await trade.place(accountId, { ...order, tp: 148.6 })
  assert.equal(book().positions[0]!.openPrice, 148)
  await replay.forward()
  assert.equal(book().positions.length, 1)
  await replay.forward()
  await replay.forward()
  assert.deepEqual([book().positions.length, book().balance], [0, 10_060])
  await replay.back()
  await settle()
  assert.deepEqual([replay.state.value.at, book().positions.length, book().balance], [at + 1800, 1, 10_000])
  await replay.seek(begin - 3600)
  assert.deepEqual([book().positions.length, book().balance], [0, 10_000])
  await replay.seek(begin + 7200)
  assert.equal(book().positions.length, 0)
})

test('a jump ahead does not skip a stop on the way', async () => {
  const { replay, book, begin } = await setup()
  await trade.place(book().accountId, { ...order, side: 'sell', sl: 150 })
  await replay.seek(begin + 10 * 3600)
  assert.deepEqual([book().positions.length, book().balance], [0, 9800])
})

test('a jump back between two steps keeps what was traded before', async () => {
  const { replay, book, begin } = await setup()
  await trade.place(book().accountId, order)
  await replay.seek(begin + 7200)
  await replay.seek(begin + 3600)
  assert.equal(book().positions.length, 1)
})

test('does not begin or end while something is on its way', async () => {
  const { venue, replay, send } = await setup()
  send(true)
  assert.equal(replay.leave(), false)
  assert.ok(replay.isOn())
  send(false)
  assert.ok(replay.leave())
  assert.equal(venue.mode.value, 'broker')
  assert.equal(venue.portfolio.value, live.portfolio.value)
  send(true)
  await replay.start(monday + 2 * day)
  assert.deepEqual([replay.state.value.phase, replay.state.value.note, venue.mode.value], ['choosing', 'notNow', 'broker'])
})

test('the way back to the broker ends it and gives the charts the present', async () => {
  const { venue, replay, chart } = await setup()
  const { reloads, emptied } = chart
  await replay.seek(replay.state.value.at + 3600)
  assert.deepEqual([chart.reloads, chart.emptied], [reloads + 1, emptied])
  assert.ok(venue.use('broker'))
  assert.equal(replay.state.value.phase, 'off')
  assert.deepEqual([chart.reloads, chart.emptied], [reloads + 2, emptied + 1])
})

test('stops at the present', async () => {
  const { replay } = await setup()
  await replay.seek(monday + 5 * day - 900)
  assert.ok(await replay.forward())
  assert.equal(await replay.forward(), false)
  assert.equal(replay.state.value.note, 'present')
})

test('another account ends it, without going to the broker by itself, and its candles are gone', async () => {
  const { venue, replay, fetched } = await setup()
  live.portfolio.set({ ...real, accountId: 'other' })
  assert.deepEqual([replay.state.value.phase, venue.mode.value], ['off', 'paper'])
  const before = fetched()
  await replay.start(monday + 2 * day)
  assert.ok(fetched() > before)
})

test('signing out ends it', async () => {
  const { venue, replay } = await setup()
  live.state.set({ ...live.state.value!, phase: 'loggedOut' })
  assert.deepEqual([replay.state.value.phase, venue.mode.value], ['off', 'paper'])
})

test('a jump at odd minutes does not skip a stop in the last one', async () => {
  const { replay, book, begin } = await setup()
  await trade.place(book().accountId, { ...order, side: 'sell', sl: 100 + (2 * day + 10 * 3600 + 7 * 60) / 3600 })
  await replay.seek(begin + 10 * 3600 + 8 * 60 + 20)
  assert.equal(book().positions.length, 0)
})

test('a doubt about the way stays until it was read', async () => {
  const { replay, book, begin } = await setup()
  const m1 = all.M1
  const m15 = all.M15
  delete all.M1
  delete all.M15
  try {
    await replay.start(begin + 1800)
    await trade.place(book().accountId, order)
    await replay.seek(begin + 5 * 3600)
    assert.equal(replay.state.value.note, 'unsure')
    await replay.forward()
    assert.equal(replay.state.value.note, 'unsure')
    replay.seen()
    assert.equal(replay.state.value.note, null)
  } finally {
    Object.assign(all, { M1: m1, M15: m15 })
  }
})

test('a random jump tells that it is loading, also from another moment', async () => {
  const { replay } = await setup()
  // It wants a month of days.
  const short = replay.random()
  assert.deepEqual([replay.state.value.phase, replay.state.value.note], ['on', 'loading'])
  await short
  assert.equal(replay.state.value.note, 'noData')
  const months = Array.from({ length: 60 }, (_, i): Bar => ({ ...all.D1![0]!, time: monday + (i - 55) * day }))
  const { D1 } = all
  all.D1 = months
  try {
    const { replay } = await setup()
    const notes = new Set<unknown>()
    replay.state.subscribe(() => notes.add(replay.state.value.note))
    await replay.random()
    assert.ok(notes.has('loading'))
    assert.notEqual(replay.state.value.note, 'loading')
    assert.equal(replay.state.value.phase, 'on')
    assert.ok(replay.state.value.at >= monday)
  } finally {
    all.D1 = D1
  }
})
