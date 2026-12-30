import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Chart } from '../chart/api'
import { isNewer, partOf, searched } from '../market/find'
import type { Entry } from '../market/types'
import { headOf, newPlugin } from './head'
import { type Placed, readInstalled, readPlaced } from './placed'
import { type Calls, PluginStore } from './store'
import type { Plugin, Right, Work } from './types'

const plugin = (id: string, state: Plugin['state'], allowed: Right[] = []): Plugin => ({
  id, state, hash: `${id}1`, allowed, manifest: { id, title: id, version: '1', author: '', about: '', license: '', overlay: true, card: false, draws: true, rights: ['candles', 'trades'], inputs: [{ key: 'n', title: 'N', default: 5 }] },
})
const chart = () => ({
  market: { symbol: 'EURUSD', timeframe: 'H1', digits: 5 },
  bars: { length: 1, time: () => 0, open: () => 1, high: () => 1, low: () => 1, close: () => 1, volume: () => 1 },
  on: () => () => {}, addStudy: () => ({ draw() {}, setStatus() {}, setVisible() {}, remove() {} }),
}) as unknown as Chart
const pause = () => new Promise((r) => setTimeout(r, 10))

function bench(plugins: Plugin[], placed: Placed[] = []) {
  const ran: [string, Work][] = []
  const listeners = new Set<() => void>()
  const desk = { active: 'c', placed }
  const calls: Calls = {
    view: async () => ({ sandbox: { state: 'ready', python: '3' }, folder: '/x', plugins: [...plugins] }), read: async () => '', trades: () => [{ profit: 1 }],
    add: async () => plugins[0]!, stop: async (id) => { plugins.splice(plugins.findIndex((p) => p.id === id), 1, plugin(id, 'off')) }, remove: async (id) => { plugins.splice(plugins.findIndex((p) => p.id === id), 1) },
    allow: async (id, _, rights) => { const p = plugin(id, 'on', rights); plugins.splice(plugins.findIndex((x) => x.id === id), 1, p); return p },
    run: async (id, work) => { ran.push([id, work]); return { kind: 'drawn', notes: '', drawn: { plots: [], levels: [] } } },
  }
  const store = new PluginStore({
    snapshot: () => desk as never, subscribe: (f) => { listeners.add(f); return () => {} },
    setPlaced: (next) => { desk.placed = next; listeners.forEach((f) => f()) },
  }, calls)
  return { store, ran, desk }
}

test('only what the user turned on runs, in the chart where it is', async () => {
  const { store, ran, desk } = bench([plugin('a', 'off')], [{ id: '1', plugin: 'a', chart: 'c', inputs: { n: 9 } }])
  store.attach(chart(), 'c')
  await pause()
  assert.equal(ran.length, 0)
  await store.allow('a', 'a1', ['candles'])
  await pause()
  assert.deepEqual([ran.length, ran[0]![1].inputs, ran[0]![1].trades], [1, { n: 9 }, []], 'without the right there are no trades')
  assert.equal(store.stateOf('a')?.kind, 'ready')
  assert.equal(desk.placed.length, 1)
  await store.turnOff('a')
  assert.equal(store.stateOf('a'), null)
})

test('a plugin that is in no chart goes into the active one, and out of all when it is deleted', async () => {
  const { store, ran, desk } = bench([plugin('a', 'off')])
  store.attach(chart(), 'c')
  await store.load()
  await store.allow('a', 'a1', ['candles', 'trades'])
  await pause()
  assert.deepEqual([desk.placed.map((p) => [p.plugin, p.chart]), ran[0]![1].trades], [[['a', 'c']], [{ profit: 1 }]])
  await store.remove('a')
  assert.deepEqual([desk.placed, store.snapshot().states], [[], {}])
})

test('the saved lists take only what they understand', () => {
  assert.deepEqual(readPlaced([{ id: '1', plugin: 'a', chart: 'c', inputs: { n: 1, x: {} }, hidden: 1 }, { id: '1', plugin: 'b', chart: 'c' }, 5]), [{ id: '1', plugin: 'a', chart: 'c', inputs: { n: 1 } }])
  assert.deepEqual([readPlaced('x'), readInstalled({ a: { version: '1', script: 3 }, b: 1 }), readInstalled(null)], [[], { a: { version: '1' } }, {}])
})

test('a new plugin has a head that can be read, and an id of its own', () => {
  assert.deepEqual(headOf(newPlugin('Mein Plugin', [])), { id: 'mein-plugin', title: 'Mein Plugin', card: false, draws: true })
  assert.deepEqual(headOf(newPlugin('Mein Plugin', ['mein-plugin'])), { id: 'mein-plugin-2', title: 'Mein Plugin 2', card: false, draws: true })
  assert.deepEqual([headOf('print(1)'), headOf('# /// lumenview\n# {\n# ///\n')], [null, null])
})

test('the marketplace finds words, and knows what is newer', () => {
  assert.deepEqual([isNewer('1.10', '1.9'), isNewer('1.0', '1'), isNewer('2', '1.9.9'), isNewer('1.0', '1.0')], [true, false, true, false])
  const entry = (id: string, kind: Entry['kind'], version = '1.0'): Entry => ({ id, kind, title: id, author: 'x', about: { de: 'Mittelwert', en: 'Average' }, license: 'MIT', version, date: '', file: '', sha256: '', rights: [] })
  const all = [entry('one', 'plugin', '1.2'), entry('two', 'indicator')]
  const installed = { one: { version: '1.1' }, two: { version: '1.0' } }
  assert.deepEqual([partOf(all, 'installed', installed).length, partOf(all, 'updates', installed).map((e) => e.id), partOf(all, 'plugins', {}).length], [2, ['one'], 1])
  assert.deepEqual([searched(all, 'average TWO').map((e) => e.id), searched(all, 'nope')], [['two'], []])
})
