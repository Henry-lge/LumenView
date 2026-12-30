import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Portfolio } from '../core/trade'
import { atBroker, endsPermission, latest } from './access'

test('the emergency stop stays while the program does not answer, but not for another account', () => {
  const [mine, newer, other] = [{ accountId: 'a', n: 1 }, { accountId: 'a', n: 2 }, { accountId: 'b', n: 3 }]
  assert.equal(latest(null, null, 'a'), null)
  assert.equal(latest(mine, null, 'a'), mine)
  assert.equal(latest(mine, newer, 'a'), newer)
  // Another account, and signed out.
  assert.equal(latest(mine, null, 'b'), null)
  assert.equal(latest(mine, other, 'a'), null)
  assert.equal(latest(mine, null, null), null)
})

test('the switch goes off with the emergency stop and with its end', () => {
  const [on, off] = [{ stopped: true }, { stopped: false }]
  assert.deepEqual([[off, on], [on, off], [on, on], [off, off]].map(([a, b]) => endsPermission(a!, b!)), [true, true, false, false])
})

test('only what the AI opened on this account counts as its own', () => {
  const known = { sl: false, tp: false }
  const account = { accountId: 'a', orders: [{ ticket: '1' }, { ticket: '2' }], positions: [{ ticket: '3', sl: null, unknown: known }, { ticket: '4', sl: null, unknown: known }, { ticket: '5', sl: 1, unknown: known }, { ticket: '6', sl: null, unknown: { sl: true, tp: false } }] } as Portfolio
  assert.deepEqual(atBroker(account, { accountId: 'a', tickets: ['2', '3', '5', '6', '9'] }), { orders: ['2'], positions: ['3', '5', '6'], bare: ['3'] })
  for (const [x, own] of [[account, { accountId: 'b', tickets: ['2'] }], [account, null], [null, { accountId: 'a', tickets: ['2'] }]] as const) {
    assert.deepEqual(atBroker(x, own), { orders: [], positions: [], bare: [] })
  }
})
