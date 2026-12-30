import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Contract, OrderResult, Portfolio, Position } from '../core/trade'
import { type After, startCare, untilListed } from './after'
import { careOf, firstTemplates, readTemplates, stopsOf, type Template } from './templates'

const contract: Contract = {
  tickSize: 0.00001, volumeMin: 0.01, volumeMax: 10, volumeStep: 0.01, unitValue: 100_000, stopsDistance: 0, canBuy: true, canSell: true,
}
const swings = [
  { time: 1, price: 1.09, high: false }, { time: 2, price: 1.11, high: true }, { time: 3, price: 1.095, high: false },
  { time: 4, price: 1.105, high: true }, { time: 5, price: 1.103, high: false }, { time: 6, price: 1.099, high: true },
]
const place = { symbol: 'EURUSD', digits: 5, contract, entry: 1.1, spread: 0.0002, swings }
const [swing, pips] = firstTemplates({ swing: 'a', pips: 'b' }) as [Template, Template]

test('the stop loss goes behind the latest swing on its side of the price', () => {
  // The newest low is above the price already, so the one before counts.
  assert.deepEqual(stopsOf(swing, { ...place, side: 'buy' }), { sl: 1.0948, tp: 1.1104 })
  // With the spread, because a sale closes at the ask.
  assert.deepEqual(stopsOf(swing, { ...place, side: 'sell' }), { sl: 1.1054, tp: 1.0892 })
  assert.deepEqual(stopsOf(swing, { ...place, side: 'buy', swings: [] }), { why: 'noSwing' })
  assert.deepEqual(stopsOf(swing, { ...place, side: 'buy', entry: null }), { why: 'noPrice' })
  assert.deepEqual(stopsOf(pips, { ...place, side: 'buy' }), { sl: 1.098, tp: 1.104 })
  assert.deepEqual(stopsOf({ ...pips, stop: null }, { ...place, side: 'buy' }), { why: 'noStop' })
  assert.deepEqual(stopsOf({ ...pips, stop: null, target: null }, { ...place, side: 'buy' }), { sl: null, tp: null })
})

test('stored templates are read back, broken ones are dropped and never changed', () => {
  assert.deepEqual(readTemplates(JSON.parse(JSON.stringify([swing, pips]))), [swing, pips])
  assert.equal(readTemplates(undefined), null)
  assert.deepEqual(readTemplates([]), [])
  for (const bad of [{ stop: { by: 'pips', value: 0 } }, { stop: 5 }, { stop: undefined }, { target: { by: 'x', value: 1 } }, { size: { by: 'risk', value: -1 } }]) {
    assert.deepEqual(readTemplates([{ ...swing, ...bad }]), [], JSON.stringify(bad))
  }
  assert.equal(readTemplates([swing, swing])!.length, 1)
})

const position = { ticket: '7', symbol: 'EURUSD', side: 'buy', openPrice: 1.1, sl: 1.098, unknown: { sl: false, tp: false } } as Position
const result = (status: OrderResult['status'], ticket: string | null = '7'): OrderResult => ({ clientOrderId: null, status, ticket, price: null, volume: null, retcode: null })

test('the automatic part counts from what was really opened', async () => {
  assert.deepEqual(careOf({ breakEven: 1.5, trail: 20 }, { open: 1.1, sl: 1.098, symbol: 'EURUSD', digits: 5 }), {
    breakEven: { at: 0.003, afterTarget: false, plus: 0 }, trail: { distance: 0.002, from: 0, step: 0.0001 }, targets: [],
  })
  assert.equal(careOf({ breakEven: 1, trail: null }, { open: 1.1, sl: null, symbol: 'EURUSD', digits: 5 }), null)

  const sent: unknown[] = []
  let failures = 1
  const tools: After = {
    listed: async () => position, wait: async () => {},
    setPlan: async (...args) => {
      sent.push(args)
      if (failures-- > 0) throw new Error('not listed yet')
    },
  }
  assert.equal(await startCare(tools, 'a', result('filled'), { breakEven: 1, trail: null }, 5), true)
  assert.equal(sent.length, 2)
  // Nobody knows which position it would be.
  for (const r of [result('unknown'), result('filled', null), result('rejected')]) assert.equal(await startCare(tools, 'a', r, { breakEven: 1, trail: null }, 5), false)
  assert.equal(await startCare({ ...tools, listed: async () => null }, 'a', result('filled'), { breakEven: 1, trail: null }, 5), false)
  assert.equal(sent.length, 2)
})

test('it waits for the position, but not on another account', async () => {
  let now = { accountId: 'a', positions: [] as Position[], orders: [], problem: null } as unknown as Portfolio
  let tell = () => {}
  const wait = (ms?: number) => untilListed(() => now, (f) => ((tell = f), () => {}), 'a', '7', ms)
  const found = wait()
  now = { ...now, positions: [position] }
  tell()
  assert.equal(await found, position)
  now = { ...now, positions: [] }
  assert.equal(await wait(5), null)
  const other = wait()
  now = { ...now, accountId: 'b', positions: [position] }
  tell()
  assert.equal(await other, null)
})
