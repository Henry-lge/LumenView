import assert from 'node:assert/strict'
import { test } from 'node:test'
import { exportedEvents, filtered } from './events'
import type { Note } from './types'

const note = (part: Partial<Note>): Note => ({ time: 0, kind: 'swept', timeframe: null, level: 'asia', high: true, direction: null, price: 1.1, ...part })
const all = [note({ time: 3000 }), note({ time: 2000, kind: 'choch', timeframe: 'H1', level: null, high: null, direction: 'up' }), note({ time: 1000, kind: 'choch', timeframe: 'H4' })]

test('events are filtered by kind, timeframe and time', () => {
  const of = (part: object) => filtered(all, { kinds: [], timeframe: null, since: null, ...part }).map((n) => n.time)
  assert.deepEqual(of({}), [3000, 2000, 1000])
  assert.deepEqual(of({ kinds: ['choch'] }), [2000, 1000])
  assert.deepEqual(of({ timeframe: 'H1' }), [2000])
  assert.deepEqual(of({ since: 2000 }), [3000, 2000])
})

test('a file holds codes', () => {
  assert.equal(exportedEvents('EURUSD', all.slice(0, 2), 'csv'),
    'time,symbol,kind,timeframe,level,side,direction,price\n1970-01-01T00:00:03,EURUSD,swept,,asia,high,,1.1\n1970-01-01T00:00:02,EURUSD,choch,H1,,,up,1.1\n')
  assert.equal(JSON.parse(exportedEvents('EURUSD', all, 'json')).events[1].timeframe, 'H1')
  assert.equal(exportedEvents('EURUSD', [], 'csv'), 'time,symbol,kind,timeframe,level,side,direction,price\n')
})
