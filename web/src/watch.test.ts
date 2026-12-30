import assert from 'node:assert/strict'
import { test } from 'node:test'
import { mostWatched, unwatched, watch } from './watch'

test('never asks for more symbols than the program takes, those with positions first', async () => {
  const sent: string[][] = []
  globalThis.fetch = (async (_: string, init: { body: string }) => {
    sent.push(JSON.parse(init.body).symbols)
    return new Response(null, { status: 204 })
  }) as unknown as typeof fetch
  const alarms = Array.from({ length: mostWatched }, (_, i) => `A${i}`)
  watch('alarms', alarms)
  assert.equal(sent.at(-1)!.length, mostWatched)
  assert.deepEqual(unwatched.value, [])
  watch('paper', ['P1', 'P2', 'A3'])
  assert.equal(sent.at(-1)!.length, mostWatched)
  assert.ok(['P1', 'P2', 'A3'].every((s) => sent.at(-1)!.includes(s)))
  assert.deepEqual(unwatched.value, ['A48', 'A49'])
  watch('paper', [])
  assert.deepEqual(unwatched.value, [])
})
