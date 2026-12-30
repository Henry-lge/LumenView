import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { CarePlan, Contract, Position } from '../core/trade'
import { breakEvenOf, type CareForm, type Cared, formOf, pick, planOf, rulesOf } from './care'

const contract: Contract = {
  tickSize: 0.00001, volumeMin: 0.01, volumeMax: 10, volumeStep: 0.01, unitValue: 100_000, stopsDistance: 0.0001, canBuy: true, canSell: true,
}
const position = (part: Partial<Position> = {}): Position => ({
  ticket: '7', symbol: 'EURUSD', side: 'buy', volume: 0.1, openPrice: 1.1, sl: 1.09, tp: null, unknown: { sl: false, tp: false },
  profit: 0, swap: 0, comment: 'TU0123456789', unitValue: 10_000, ...part,
})
const at = (bid: number, fresh = true) => ({ bid, ask: bid + 0.0001, fresh })
const about: Cared = { side: 'buy', volume: 0.1, open: 1.1, contract, now: 1.1005 }
const off = (): CareForm => ({ ...formOf(null, 0.1, 'EURUSD', 5), targets: [] })

test('a break-even only ever improves the stop loss', () => {
  const go = (p: Partial<Position>, bid: number, fresh?: boolean) => breakEvenOf(position(p), contract, at(bid, fresh), 5)
  assert.deepEqual(go({}, 1.101), { sl: 1.1 })
  assert.deepEqual(go({ sl: null }, 1.101), { sl: 1.1 })
  assert.deepEqual(go({ sl: 1.1005 }, 1.101), { why: 'already' })
  assert.deepEqual(go({}, 1.10005), { why: 'early' })
  assert.deepEqual(go({}, 1.09), { why: 'early' })
  assert.deepEqual(go({}, 1.101, false), { why: 'loading' })
  // A sale is closed at the ask.
  assert.deepEqual(go({ side: 'sell', sl: 1.11 }, 1.0998), { sl: 1.1 })
  assert.deepEqual(go({ side: 'sell', sl: 1.11 }, 1.09985), { why: 'early' })
  assert.deepEqual(go({ side: 'sell', sl: 1.0999 }, 1.09), { why: 'already' })
})

test('pips become prices and back', () => {
  const form = off()
  form.breakEven = { on: true, at: '20', afterTarget: false, plus: '1,5' }
  form.trail = { on: true, distance: '15', from: '10', step: '' }
  form.targets = [{ price: '1,102', percent: '50' }, { price: '1,104', percent: '50' }]
  const read = rulesOf(form, about, 'EURUSD', 5)
  assert.deepEqual(read, {
    rules: {
      breakEven: { at: 0.002, afterTarget: false, plus: 0.00015 }, trail: { distance: 0.0015, from: 0.001, step: 0 },
      targets: [{ price: 1.102, percent: 50 }, { price: 1.104, percent: 50 }],
    },
  })
  const plan: CarePlan = { ticket: '7', symbol: 'EURUSD', rules: (read as any).rules, progress: [{ is: 'waiting' }, { is: 'waiting' }], volume: 0.1, paused: null }
  assert.deepEqual(rulesOf(formOf(plan, 0.1, 'EURUSD', 5), about, 'EURUSD', 5), read)
})

test('a changed plan leaves out what is done and keeps the lots of the rest', () => {
  const targets = [{ price: 1.102, percent: 30 }, { price: 1.104, percent: 50 }]
  const plan: CarePlan = {
    ticket: '7', symbol: 'EURUSD', rules: { breakEven: { at: null, afterTarget: true, plus: 0 }, trail: null, targets },
    progress: [{ is: 'done', lots: 0.03 }, { is: 'waiting' }], volume: 0.1, paused: null,
  }
  const form = formOf(plan, 0.07, 'EURUSD', 5)
  assert.deepEqual(form.targets, [{ price: '1,104', percent: '71,43' }])
  assert.equal(Math.floor(0.07 * 71.43) / 100, 0.05)
})

test('what the program would refuse is told before', () => {
  const problem = (change: (f: CareForm) => void, more: Partial<Cared> = {}) => {
    const form = off()
    change(form)
    const read = rulesOf(form, { ...about, ...more }, 'EURUSD', 5)
    return 'problem' in read ? read.problem : null
  }
  const goals = (...of: [string, string][]) => (f: CareForm) => void (f.targets = of.map(([price, percent]) => ({ price, percent })))
  assert.equal(problem(() => {}), 'nothing')
  assert.equal(problem((f) => (f.breakEven = { on: true, at: '', afterTarget: false, plus: '' })), 'moment')
  assert.equal(problem((f) => (f.breakEven = { on: true, at: '', afterTarget: true, plus: '' })), 'noTarget')
  assert.equal(problem((f) => (f.breakEven = { on: true, at: '2', afterTarget: false, plus: '2' })), 'plus')
  assert.equal(problem((f) => (f.trail = { on: true, distance: '0,5', from: '', step: '' })), 'distance')
  assert.equal(problem((f) => (f.trail = { on: true, distance: 'x', from: '', step: '' })), 'number')
  // Reached already, or not farther than the one before.
  assert.equal(problem(goals(['1,1004', '50'])), 'order')
  assert.equal(problem(goals(['1,102', '50'], ['1,102', '50'])), 'order')
  assert.equal(problem(goals(['1,098', '50']), { side: 'sell', now: 1.0995 }), null)
  assert.equal(problem(goals(['1,102', '0'])), 'share')
  assert.equal(problem(goals(['1,102', '60'], ['1,103', '60'])), 'tooMuch')
  assert.equal(problem(goals(['1,102', '50']), { volume: 0.01 }), 'part')
  assert.equal(problem(goals(['1,102', '100']), { volume: 0.01 }), null)
})

test('positions of other programs are only closed when chosen by hand', () => {
  const all = [{ ticket: '1', ours: true, profit: 5 }, { ticket: '2', ours: true, profit: -5 }, { ticket: '3', ours: false, profit: 5 }, { ticket: '4', ours: true, profit: null }]
  assert.deepEqual([...pick('all', all)], ['1', '2', '4'])
  assert.deepEqual([...pick('winners', all)], ['1'])
  assert.deepEqual([...pick('losers', all)], ['2'])
})

test('a plan of another account is not shown', () => {
  const plan = { ticket: '7' } as CarePlan
  assert.equal(planOf({ accountId: 'a', plans: [plan] }, 'a', '7'), plan)
  assert.equal(planOf({ accountId: 'b', plans: [plan] }, 'a', '7'), null)
  assert.equal(planOf(null, 'a', '7'), null)
})
