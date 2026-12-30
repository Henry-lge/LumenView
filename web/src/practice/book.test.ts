import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Contract, OrderRequest, OrderResult } from '../core/trade'
import { Book, fresh, readSaved } from './book'
import { statsOf } from './stats'

const contract: Contract = {
  tickSize: 0.0001, volumeMin: 0.01, volumeMax: 10, volumeStep: 0.01, unitValue: 100_000, stopsDistance: 0, canBuy: true, canSell: true,
}

function setup(commission = 0) {
  const state = { bid: 1.1, ask: 1.1002, fresh: true, now: 1000, contract: contract as Contract | null }
  const reports: OrderResult[] = []
  const book = new Book(fresh(10_000), 'EUR', {
    prices: () => ({ bid: state.bid, ask: state.ask, fresh: state.fresh }), contract: () => state.contract, now: () => state.now,
  }, () => ({ commission }), () => {}, (r) => void reports.push(r))
  const order = (part: Partial<OrderRequest> = {}): OrderRequest => ({
    clientOrderId: 'x', symbol: 'EURUSD', side: 'buy', kind: 'market', volume: 1, price: null, stopLimitPrice: null, sl: null, tp: null, ...part,
  })
  const candle = (open: number, high: number, low: number, close = open) => book.feed('EURUSD', { open, high, low, close }, 0.0002, 2000)
  return { state, book, reports, order, candle, last: () => book.saved().closed.at(-1)! }
}

test('buys at the ask, sells at the bid and takes both commissions', async () => {
  const { book, order, state, last } = setup(3)
  const r = await book.place(order())
  assert.deepEqual([r.status, r.price, r.volume], ['filled', 1.1002, 1])
  assert.equal(book.portfolio().balance, 9997)
  Object.assign(state, { bid: 1.1102, ask: 1.1104 })
  await book.close(r.ticket!, 0.4)
  assert.equal(last().profit, 397.6)
  assert.equal(book.portfolio().positions[0]!.volume, 0.6)
  await book.close(r.ticket!, null)
  assert.equal(book.portfolio().positions.length, 0)
  assert.equal(book.portfolio().balance, 10_994)
  assert.equal(statsOf(book.saved().closed).profit, 994)
})

test('refuses what the broker would refuse', async () => {
  const { book, order, state } = setup()
  assert.equal((await book.place(order({ sl: 1.2 }))).status, 'rejected')
  assert.equal((await book.place(order({ volume: 50 }))).status, 'rejected')
  state.fresh = false
  assert.equal((await book.place(order())).status, 'rejected')
  state.fresh = true
  state.contract = null
  await assert.rejects(book.place(order()))
  assert.equal(book.portfolio().positions.length, 0)
})

test('counts the stop loss if a candle touches both', async () => {
  const { book, order, candle, last } = setup()
  await book.place(order({ sl: 1.095, tp: 1.105 }))
  candle(1.1, 1.106, 1.094)
  assert.deepEqual([last().why, last().closePrice], ['sl', 1.095])
})

test('gives a worse price when the market jumps over a stop, and a better one over a target', async () => {
  const { book, order, candle, last } = setup()
  await book.place(order({ sl: 1.095 }))
  candle(1.09, 1.091, 1.089)
  assert.equal(last().closePrice, 1.09)
  await book.place(order({ tp: 1.105 }))
  candle(1.11, 1.111, 1.109)
  assert.deepEqual([last().why, last().closePrice], ['tp', 1.11])
})

test('closes a short position by the ask', async () => {
  const { book, order, candle, last } = setup()
  await book.place(order({ side: 'sell', sl: 1.105 }))
  candle(1.1, 1.1047, 1.1)
  assert.equal(book.portfolio().positions.length, 1)
  candle(1.1, 1.1049, 1.1)
  assert.deepEqual([last().why, last().closePrice], ['sl', 1.105])
})

test('fills waiting orders, and does not count a target that was before the entry', async () => {
  const { book, order, candle, last } = setup()
  await book.place(order({ kind: 'limit', price: 1.095, tp: 1.0975 }))
  candle(1.1, 1.101, 1.094)
  assert.equal(book.portfolio().positions[0]!.openPrice, 1.095)
  candle(1.095, 1.0976, 1.0945)
  assert.equal(last().why, 'tp')
  await book.place(order({ kind: 'stop', price: 1.102, tp: 1.104 }))
  candle(1.1, 1.1045, 1.0999)
  assert.deepEqual([last().openPrice, last().closePrice], [1.102, 1.104])
})

test('turns a stop limit order into a limit order', async () => {
  const { book, order, candle } = setup()
  await book.place(order({ kind: 'stopLimit', price: 1.102, stopLimitPrice: 1.101 }))
  candle(1.1, 1.103, 1.0999)
  assert.deepEqual([book.portfolio().orders[0]!.kind, book.portfolio().orders[0]!.price], ['limit', 1.101])
  candle(1.103, 1.104, 1.1)
  assert.equal(book.portfolio().positions[0]!.openPrice, 1.101)
})

test('changes and removes orders, and leaves other symbols alone', async () => {
  const { book, order } = setup()
  const { ticket } = await book.place(order({ kind: 'limit', price: 1.09 }))
  await book.modify(ticket!, { price: 1.08, sl: 1.07, tp: null })
  assert.deepEqual([book.portfolio().orders[0]!.price, book.portfolio().orders[0]!.sl], [1.08, 1.07])
  book.feed('GBPUSD', { open: 1, high: 2, low: 0.5, close: 1 }, 0, 1)
  assert.equal(book.portfolio().positions.length, 0)
  await book.cancel(ticket!)
  assert.deepEqual([book.portfolio().orders.length, Object.keys(book.saved().extra).length], [0, 0])
})

test('reads only a whole account', async () => {
  const { book, order } = setup()
  await book.place(order({ sl: 1.09 }))
  const saved = JSON.parse(JSON.stringify(book.saved()))
  assert.deepEqual(readSaved(saved), book.saved())
  assert.equal(readSaved({ ...saved, extra: {} }), null)
  assert.equal(readSaved({ ...saved, balance: 'x' }), null)
  assert.equal(readSaved(null), null)
})

test('keeps the first stop that limited the loss', async () => {
  const { book, order, state, last } = setup()
  const first = await book.place(order({ sl: 1.095 }))
  await book.modify(first.ticket!, { sl: 1.098, tp: null })
  await book.close(first.ticket!, 0.4)
  assert.equal(last().stopLoss, 1.095)
  await book.close(first.ticket!, null)
  assert.equal(last().stopLoss, 1.095)
  const later = await book.place(order())
  await book.modify(later.ticket!, { sl: 1.09, tp: null })
  await book.close(later.ticket!, null)
  assert.equal(last().stopLoss, 1.09)
  const safe = await book.place(order())
  Object.assign(state, { bid: 1.12, ask: 1.1202 })
  await book.modify(safe.ticket!, { sl: 1.11, tp: null })
  await book.close(safe.ticket!, null)
  assert.equal('stopLoss' in last(), false)
  assert.ok(readSaved(JSON.parse(JSON.stringify(book.saved()))))
  // As an older version saved it: with a stop, but without remembering the first.
  const old = await book.place(order({ sl: 1.115 }))
  const { stop: _, ...rest } = book.saved().extra[old.ticket!]!
  book.restore({ ...book.saved(), extra: { [old.ticket!]: rest } })
  await book.modify(old.ticket!, { sl: 1.118, tp: null })
  await book.close(old.ticket!, null)
  assert.equal(last().stopLoss, 1.115)
})
