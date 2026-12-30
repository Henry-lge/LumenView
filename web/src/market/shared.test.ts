import assert from 'node:assert/strict'
import { test } from 'node:test'
import { mostSpans } from '../analysis/windows'
import { readTemplate, readView } from './shared'

const view = (more: object) => JSON.stringify({ format: 1, kind: 'view', cards: ['setup', 'pulse'], ...more })
const template = (...indicators: unknown[]) => JSON.stringify({ format: 1, kind: 'template', indicators })

test('a shared view is a list of cards that the program has, and nothing else', () => {
  assert.deepEqual(readView(view({})), ['setup', 'pulse'])
  for (const wrong of [
    { cards: [] }, { cards: ['setup', 'setup'] }, { cards: ['setup', 'fromTheFuture'] }, { cards: ['plugin:one'] }, { cards: 'setup' }, { cards: [{ id: 'setup' }] },
    { format: 2 }, { kind: 'template' }, { script: 'alert(1)' }, { name: '<b>x</b>' },
  ]) assert.equal(readView(view(wrong)), null, JSON.stringify(wrong))
  assert.deepEqual([readView('no json'), readView('null'), readView('[]')], [null, null, null])
})

test('a shared template takes only known indicators with inputs that are allowed', () => {
  assert.deepEqual(readTemplate(template({ id: 'vwap' }, { id: 'levels', inputs: { day: false, week: true } }, { id: 'builtin:rsi', inputs: { Length: 9 } })), {
    own: [{ id: 'vwap' }, { id: 'levels', inputs: { day: false } }], items: [{ script: 'builtin:rsi', inputs: { Length: 9 }, properties: {}, visible: true }],
  })
  for (const wrong of [
    { id: 'nope' }, { id: 'builtin:nope' }, 'vwap', { id: 'vwap', source: 'plot(close)' }, { id: 'levels', inputs: { day: 1 } }, { id: 'levels', inputs: { nope: true } }, { id: 'levels', inputs: { toString: true } },
    { id: 'builtin:rsi', inputs: { Length: { a: 1 } } }, { id: 'builtin:rsi', inputs: { Length: 1e9 } }, { id: 'builtin:rsi', inputs: [9] }, { id: 'sessions', inputs: { windows: 'x'.repeat(24 * mostSpans) } },
  ]) assert.equal(readTemplate(template(wrong)), null, JSON.stringify(wrong))
  assert.equal(readTemplate(template({ id: 'vwap' }, { id: 'vwap' })), null)
  assert.equal(readTemplate(template(...Array.from({ length: 31 }, () => ({ id: 'builtin:rsi' })))), null)
})
