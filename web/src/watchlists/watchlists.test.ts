import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bar } from '../api'
import { changeOf, dayOf, Days } from './days'
import { activeOf, type Book, change, isGroup, type List, readBook, rowsOf, stepOf, symbolsOf, WatchlistStore } from './store'

/** "A" is a symbol, "[g]" a group. */
const list = (text: string): List => ({
  id: 'l', name: 'L', color: null, items: text.split(' ').map((x) => (x.startsWith('[') ? { group: x.slice(1, -1), closed: false } : { symbol: x, color: null })),
})
const text = (l: List) => l.items.map((i) => (isGroup(i) ? `[${i.group}]` : i.symbol)).join(' ')

test('saved lists keep only what is understood', () => {
  const good = { version: 1, active: 'b', view: 'quotes', lists: [
    { id: 'a', name: 'A', items: [{ symbol: 'X', color: '#ff0000' }, { symbol: 'X' }, { group: 'g', closed: true }, 5] }, { id: 'a', name: 'twice' }, { id: 'c' },
    { id: 'b', name: 'B', color: 'red', items: [{ symbol: 'gone' }] },
  ] }
  const book = readBook(good, ['Y'], 'W')
  assert.deepEqual(book.lists.map((l) => [l.id, l.color, text(l)]), [['a', null, 'X [g]'], ['b', null, 'gone Y']])
  assert.deepEqual([book.active, book.view], ['b', 'quotes'])
  const first = readBook(null, ['X', 'Y'], 'W')
  assert.deepEqual([first.view, activeOf(first).name, symbolsOf(activeOf(first))], ['day', 'W', ['X', 'Y']])
})

test('symbols and whole groups change their place', () => {
  const l = list('A [g] B C [h] D')
  assert.equal(text(change.move(l, 0, 3)), '[g] B A C [h] D')
  assert.equal(text(change.move(l, 5, 0)), 'D A [g] B C [h]')
  assert.equal(text(change.move(l, 1, 6)), 'A [h] D [g] B C')
  assert.equal(text(change.move(l, 4, 2)), text(l), 'not into another group')
  assert.equal(text(change.move(l, 4, 1)), 'A [h] D [g] B C')
  assert.equal(text(change.move(l, 1, 3)), text(l))
  assert.equal(text(change.into(l, 'A', 'g')), '[g] B C A [h] D')
  assert.equal(text(change.into(l, 'D', null)), 'A D [g] B C [h]')
  assert.deepEqual([stepOf(l, 0, -1), stepOf(l, 0, 1), stepOf(l, 1, -1), stepOf(l, 1, 1), stepOf(l, 4, -1), stepOf(l, 4, 1)], [null, 2, null, 6, 1, null])
  assert.equal(change.group(l, ' g '), null)
  assert.deepEqual(rowsOf(change.fold(l, 1)).map((r) => [r.at, r.count]), [[0, 0], [1, 2], [4, 1], [5, 0]])
})

test('the program gets the shown list, and a failure brings the old one back', async () => {
  const stored: string[][] = []
  let fails = false
  const store = new WatchlistStore(null, ['A'], (s) => s !== 'gone', 'W', async (symbols) => {
    if (fails) throw new Error()
    stored.push(symbols)
  })
  const before = store.active()
  await store.setSymbols(['A', 'B'])
  assert.notEqual(store.active(), before)
  store.editList('first', (l) => change.color(l, 0, '#ff0000'))
  store.edit((b: Book) => change.add(b, 'Second'))
  await store.setSymbols(['C'])
  assert.deepEqual(stored, [['A', 'B'], ['A', 'B'], [], ['C']])
  fails = true
  await assert.rejects(store.setSymbols([]))
  assert.deepEqual(store.active(), ['C'])
})

const bar = (time: number, close: number): Bar => ({ time, open: 1, high: 1, low: 1, close, volume: 1 })

test('the change of the day begins at the close of the day before, also over a weekend', () => {
  const [friday, monday] = [20 * 86_400, 23 * 86_400]
  const day = dayOf([bar(friday + 22 * 3600, 90), bar(friday + 23 * 3600, 100), bar(monday, 104), bar(monday + 3600, 105)])!
  assert.deepEqual([day.before, day.closes.length], [100, 4])
  assert.equal(changeOf(110, day), 10)
  assert.equal(changeOf(110, dayOf([bar(monday, 1)])!), null)
  assert.equal(dayOf([]), null)
})

test('days are asked for one at a time, once per hour', async () => {
  let [open, most, clock] = [0, 0, 3_600_000]
  const asked: string[] = []
  const days = new Days(async (symbol) => {
    most = Math.max(most, ++open)
    asked.push(symbol)
    await new Promise((r) => setTimeout(r, 1))
    open--
    if (symbol === 'bad') throw new Error()
    return [bar(0, 1), bar(86_400, 2)]
  }, () => true, () => clock)
  const settled = () => new Promise((r) => setTimeout(r, 20))
  days.want(['A', 'bad', 'B'])
  await settled()
  days.want(['B', 'bad', 'C'])
  await settled()
  assert.deepEqual([asked, most], [['A', 'bad', 'B', 'C'], 1])
  clock += 3_600_000
  days.want(['A', 'bad'])
  await settled()
  days.want([])
  assert.deepEqual(asked.slice(4), ['A', 'bad'])
  assert.equal(days.of('A').value?.before, 1)
})
