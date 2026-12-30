import assert from 'node:assert/strict'
import { test } from 'node:test'
import { asked, go, leave, nextAccount } from './accounts'
import { api, ApiError } from './api'
import { live } from './live'

const to = { id: 'b', server: 'Other-Demo', ending: '42' }

test('an order that is still on its way keeps the account until the user decides', async () => {
  const calls: boolean[] = []
  api.logout = async (atOnce = false) => {
    calls.push(atOnce)
    if (!atOnce) throw new ApiError('busy')
  }
  await go(to)
  assert.deepEqual([asked.value, nextAccount.value], [{ to, warnings: [{ kind: 'sending' }] }, null])
  await go(to, true)
  assert.deepEqual([asked.value, nextAccount.value, calls], [null, to, [false, true]])
})

test('a running automation is a reason to ask, one that stands is not', () => {
  let left = 0
  api.logout = async () => void left++
  live.portfolio.set({ accountId: 'a', unclear: [], checking: [] } as never)
  const plans = (paused: string | null) => live.plans.set({ accountId: 'a', plans: [{ paused }] } as never)
  plans(null)
  leave(to)
  assert.deepEqual([asked.value?.warnings, left], [[{ kind: 'automation', count: 1 }], 0])
  asked.set(null)
  plans('user')
  leave(to)
  assert.deepEqual([asked.value, left], [null, 1])
})
