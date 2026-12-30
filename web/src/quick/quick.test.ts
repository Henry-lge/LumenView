import assert from 'node:assert/strict'
import { test } from 'node:test'
import { type Entry, matching, timeframeOf } from './find'
import { actionOf, commandIds, isFree, type Key, keysOf, loses, nameOf, readShortcuts, rivals } from './keys'

const key = (key: string, part: Partial<Key> = {}): Key => ({
  key, code: '', ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, repeat: false, defaultPrevented: false, isComposing: false, ...part,
})

test('typing begins a search, but not in a field and never with a key of orders', () => {
  const of = (k: Key, typing = false) => actionOf(k, typing)
  assert.deepEqual(of(key('e')), { do: 'symbol', text: 'e' })
  assert.deepEqual(of(key('E', { shiftKey: true })), { do: 'symbol', text: 'E' })
  assert.deepEqual([of(key('1')), of(key('/')), of(key('?', { shiftKey: true }))], [{ do: 'find', text: '1' }, { do: 'find', text: '', only: 'indicator' }, { do: 'help' }])
  for (const k of ['Enter', 'Escape', 'Delete', 'ArrowUp', 'Tab', ' ', '+', 'Dead']) assert.equal(of(key(k)), null, k)
  assert.deepEqual([of(key('e'), true), of(key('t', { altKey: true }), true), of(key('e', { repeat: true })), of(key('e', { defaultPrevented: true }))], [null, null, null, null])
  assert.deepEqual(of(key('k', { ctrlKey: true }), true), { do: 'find', text: '' }, 'from everywhere')
  assert.deepEqual([of(key('2', { ctrlKey: true }), true), of(key('0', { ctrlKey: true }))], [{ do: 'view', at: 1 }, null])
  assert.deepEqual([of(key('c', { ctrlKey: true })), of(key('@', { ctrlKey: true, altKey: true }))], [null, null])
  assert.deepEqual([of(key('t', { altKey: true })), of(key('†', { altKey: true, code: 'KeyT' }))], [{ do: 'draw', kind: 'trend' }, { do: 'draw', kind: 'trend' }])
  assert.deepEqual([of(key('ArrowUp', { altKey: true })), of(key('2', { altKey: true })), of(key('9', { altKey: true }))], [{ do: 'step', by: -1 }, { do: 'chart', at: 1 }, null])
})

test('timeframes as people type them', () => {
  assert.deepEqual(['15', '60', '4h', 'd', 'M5', '1W', '10', '0', 'm', '', 'constructor'].map(timeframeOf), ['M15', 'H1', 'H4', 'D1', 'M5', 'W1', 'M10', null, null, null, null])
})

test('names that begin with the text come first', () => {
  const entry = (group: Entry['group'], text: string, hint?: string): Entry => ({ id: text, group, text, hint, run() {} })
  const all = [entry('page', 'Analyse'), entry('indicator', 'Smoothed RSI'), entry('indicator', 'RSI', 'Schwung'), entry('action', 'x', 'mit rsi'), entry('symbol', 'RSIUSD')]
  assert.deepEqual(matching(all, 'rsi').map((e) => e.text), ['RSI', 'RSIUSD', 'Smoothed RSI', 'x'])
  assert.deepEqual(matching(all, 'schw rsi').map((e) => e.text), ['RSI'])
  assert.equal(matching(all, '').length, 5)
})

test('as delivered no two commands have the same keys, and none that is fixed', () => {
  for (const id of commandIds) {
    assert.deepEqual(rivals({}, id), [], id)
    const keys = keysOf({}, id)
    if (keys) assert.ok(isFree(keys.replace(/#$/, '1'), id), id)
  }
})

test('keys of the user win over typing, and the one that was not changed wins', () => {
  assert.deepEqual(actionOf(key('b'), false, { buy: 'B' }), { do: 'draft', side: 'buy' })
  assert.equal(actionOf(key('b'), true, { buy: 'B' }), null, 'not in a field')
  assert.deepEqual(actionOf(key('b'), false), { do: 'symbol', text: 'b' })
  const twice = { sell: 'Alt+T' }
  assert.deepEqual(actionOf(key('t', { altKey: true }), false, twice), { do: 'draw', kind: 'trend' })
  assert.deepEqual([loses(twice, 'sell'), loses(twice, 'trend'), rivals(twice, 'sell')], [true, false, ['trend']])
  assert.equal(actionOf(key('t', { altKey: true }), false, { trend: null }), null, 'taken away')
  assert.deepEqual(actionOf(key('3', { ctrlKey: true }), false, { chart: 'Ctrl+#', view: null }), { do: 'chart', at: 2 })
  assert.deepEqual(rivals({ buy: 'Alt+3' }, 'buy'), ['chart'])
})

test('buying and selling only ever prepare, and have no keys by themselves', () => {
  assert.deepEqual([keysOf({}, 'buy'), keysOf({}, 'sell'), keysOf({}, 'stop')], [null, null, null])
  for (const k of ['Enter', 'Escape', 'Delete', '1', 'ArrowUp', 'Ctrl+C', 'F5', 'Shift+A']) assert.equal(isFree(k, 'buy'), false, k)
  for (const k of ['B', 'F2', 'Alt+B', 'Ctrl+B', 'Alt+Shift+B']) assert.equal(isFree(k, 'buy'), true, k)
  assert.equal(isFree('Alt+B', 'chart'), false)
})

test('names of keys, and what is read from the file', () => {
  assert.deepEqual([nameOf(key('b', { ctrlKey: true, shiftKey: true })), nameOf(key('?', { shiftKey: true })), nameOf(key('F2', { shiftKey: true })), nameOf(key('Shift', { shiftKey: true })), nameOf(key('@', { ctrlKey: true, altKey: true }))], ['Ctrl+Shift+B', '?', 'Shift+F2', null, null])
  assert.deepEqual(readShortcuts({ buy: 'Alt+B', sell: 'Enter', stop: 5, trend: null, chart: 'Alt+B', nothing: 'X' }), { buy: 'Alt+B', trend: null })
  assert.deepEqual(readShortcuts('x'), {})
})
