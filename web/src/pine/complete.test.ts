import assert from 'node:assert/strict'
import { test } from 'node:test'
import { callAt, indentAfter, offersAt, ownNames, written } from './complete'

const names = [
  { name: 'close' }, { name: 'color.red' }, { name: 'size.small' }, { name: 'plot', params: ['series', 'title', 'color'] }, { name: 'strategy.close', params: ['id'] },
  { name: 'ta.crossover', params: ['source1', 'source2'] }, { name: 'ta.sma', params: ['source', 'length'] },
]
/** The caret is at the bar. */
const at = (text: string, asked = false) => offersAt(text.replace('|', ''), text.indexOf('|'), names, asked)
const list = (text: string, asked = false) => at(text, asked)?.list.map((o) => o.name) ?? null
const call = (text: string) => {
  const found = callAt(text.replace('|', ''), text.indexOf('|'))
  return found && [found.name, found.index, found.named]
}

test('the beginning of a name counts most, then the part after the dot', () => {
  assert.deepEqual(list('x = clo|'), ['close', 'strategy.close'])
  assert.deepEqual(list('x = sm|'), ['ta.sma', 'size.small'])
  assert.deepEqual(list('x = ta.|'), ['ta.crossover', 'ta.sma'])
  assert.deepEqual(list('x = TA.S|'), ['ta.sma'])
  assert.equal(at('x = ta.s|')!.from, 4)
})

test('nothing is offered in texts, comments and numbers, or for a finished word', () => {
  for (const text of ['x = "clo|', '// clo|', 'x = 1e|', 'x = |', 'x = zzz|']) assert.equal(list(text), null, text)
  assert.equal(list('x = color.red|'), null)
  assert.ok(list('x = |', true)!.length > 5)
})

test('own variables and functions are offered', () => {
  const source = `//@version=6
var int count = 0
float[] many = array.new<float>()
[a, _, b] = f()
mix(float x, y = 2) =>
    inner = x + y
for i = 0 to 3
    count += 1
label.new(bar_index, close, text = "no = 1")
if count == 3
    count := 0
// gone = 1`
  assert.deepEqual(ownNames(source).map((n) => n.name), ['count', 'many', 'a', 'b', 'mix', 'inner', 'i'])
  assert.deepEqual(ownNames(source).find((n) => n.name === 'mix')!.params, ['x', 'y'])
  assert.deepEqual(list('counter = 1\ny = cou|'), ['counter'])
  // Not the word that is being written.
  assert.equal(list('counter| = 1'), null)
})

test('the call around the caret is found', () => {
  assert.deepEqual(call('ta.sma(close, |'), ['ta.sma', 1, null])
  assert.deepEqual(call('plot(ta.sma(close, 3), |'), ['plot', 1, null])
  assert.deepEqual(call('plot(ta.sma(close, |3), "a")'), ['ta.sma', 1, null])
  assert.deepEqual(call('plot(x, color = |'), ['plot', 1, 'color'])
  assert.deepEqual(call('plot(x[1], (a + |'), ['plot', 1, null])
  assert.deepEqual(call('plot(close, "a, (b", |'), ['plot', 2, null])
  assert.deepEqual(call('plot(close,\n  title = "a",\n  |'), ['plot', 2, null])
  assert.equal(call('plot(close)|'), null)
  assert.equal(call('if (a > |'), null)
})

test('arguments of the call come first', () => {
  assert.deepEqual(list('plot(close, col|')!.slice(0, 2), ['color', 'color.red'])
  assert.equal(at('plot(close, col|')!.list[0]!.kind, 'argument')
  // Not after the name of one.
  assert.deepEqual(list('plot(close, color = col|'), ['color.red'])
})

test('a function brings its brackets', () => {
  assert.deepEqual(written({ name: 'f', kind: 'function', params: ['a'] }, ''), { text: 'f()', back: 1 })
  assert.deepEqual(written({ name: 'f', kind: 'function', params: [] }, ''), { text: 'f()', back: 0 })
  assert.deepEqual(written({ name: 'f', kind: 'function', params: ['a'] }, '(1)'), { text: 'f', back: 0 })
  assert.deepEqual(written({ name: 'a', kind: 'argument' }, ''), { text: 'a = ', back: 0 })
})

test('a block is indented', () => {
  for (const line of ['if a > b', 'f(x) =>', 'for i = 0 to 3', 'y = switch', 'x = if a // note']) assert.equal(indentAfter(line), '    ', line)
  assert.equal(indentAfter('    x = 1'), '    ')
  assert.equal(indentAfter('    if a'), '        ')
  assert.equal(indentAfter('ifx = 1'), '')
})
