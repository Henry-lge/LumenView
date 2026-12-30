import assert from 'node:assert/strict'
import { test } from 'node:test'
import { DrawingStore, readDrawings } from './chart/drawings'
import { distance, DrawingLayer, Tools } from './chart/tools'
import { Area, type TimeView } from './chart/view'
import { chartsIn, DeskStore, mostWindows, readPanels, readPlanning, readScene, shownOf, windowsOf } from './desk'

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms))
const first = { symbol: 'EURUSD', timeframe: 'H1' as const }
function desk(saved?: unknown, fail = 0) {
  const stored: any[] = []
  const store = new DeskStore(saved, first, async (value) => {
    if (fail-- > 0) throw new Error('no')
    stored.push(JSON.parse(JSON.stringify(value)))
  }, 5)
  return { store, stored }
}
const line = (id: string) => ({
  id, kind: 'horizontal' as const, points: [{ time: 1, price: 2 }], color: '#6f9bf2', width: 1, dash: 'solid' as const, text: '', locked: false,
})

test('a larger grid adds charts, a smaller one keeps the active chart and forgets none', () => {
  const { store } = desk()
  store.setGrid('4')
  const four = store.snapshot().scene.charts
  assert.equal(new Set(four.map((c) => c.id)).size, 4)
  store.activate(four[3]!.id)
  store.show({ symbol: 'GBPUSD' })
  store.setGrid('1')
  const { scene, active } = store.snapshot()
  assert.equal(scene.charts[0]!.id, active)
  assert.equal(scene.charts[0]!.symbol, 'GBPUSD')
  assert.equal(scene.charts.length, 4)
})

test('linked charts change together', () => {
  const { store } = desk()
  store.setGrid('2h')
  store.show({ symbol: 'GBPUSD' })
  assert.deepEqual(store.snapshot().scene.charts.map((c) => c.symbol), ['GBPUSD', 'EURUSD'])
  store.link({ symbol: true })
  assert.deepEqual(store.snapshot().scene.charts.map((c) => c.symbol), ['GBPUSD', 'GBPUSD'])
  store.show({ symbol: 'USDJPY', timeframe: 'M5' })
  assert.deepEqual(store.snapshot().scene.charts.map((c) => c.symbol + c.timeframe), ['USDJPYM5', 'USDJPYH1'])
})

test('layouts and drawings survive saving, equal names replace', async () => {
  const { store, stored } = desk()
  store.setGrid('2v')
  store.keep('Morgens')
  store.tools.store.commit('EURUSD', [line('a')])
  store.setGrid('4')
  store.keep('morgens')
  await wait(30)
  assert.equal(stored.length, 1, 'changes in a row are stored once')
  const again = desk(stored[0]).store
  assert.equal(again.snapshot().layouts.length, 1)
  assert.equal(again.snapshot().scene.grid, '4')
  assert.deepEqual(again.tools.store.of('EURUSD'), [line('a')])
  again.setGrid('1')
  again.open(again.snapshot().layouts[0]!.id)
  assert.equal(again.snapshot().scene.charts.length, 4)
})

test('a failed save says so and tries again', async () => {
  const { store, stored } = desk(undefined, 1)
  store.setGrid('2h')
  await wait(20)
  assert.equal(store.snapshot().unsaved, true)
  await wait(80)
  assert.equal(store.snapshot().unsaved, false)
  assert.equal(stored.length, 1)
})

test('damaged data is left out', () => {
  assert.equal(readScene({ charts: [{ id: 'a', symbol: 'X', timeframe: 'H13' }] }), null)
  assert.equal(readScene({ grid: 'constructor', charts: [{ id: 'a', symbol: 'X', timeframe: 'H1' }] })!.grid, '1')
  for (const bad of [null, 5, 'x', [], { version: 1, scene: 3, layouts: [1, { scene: {} }], drawings: { A: [null, { id: 'x', kind: 'trend', points: [] }] } }]) {
    assert.equal(desk(bad).store.snapshot().scene.charts.length, 1)
  }
  assert.equal(readDrawings({ A: [line('a'), { ...line('b'), points: [{ time: 'x', price: 1 }] }] }).get('A')!.length, 1)
})

test('undo and redo, also after a preview', () => {
  const { store } = desk()
  const drawings = store.tools.store
  drawings.commit('A', [line('a')])
  const before = drawings.of('A')
  drawings.preview('A', [{ ...line('a'), points: [{ time: 1, price: 5 }] }])
  drawings.commit('A', drawings.of('A'), before)
  drawings.undo()
  assert.equal(drawings.of('A')[0]!.points[0]!.price, 2)
  drawings.undo()
  assert.equal(drawings.of('A').length, 0)
  drawings.redo()
  drawings.redo()
  assert.equal(drawings.of('A')[0]!.points[0]!.price, 5)
  assert.equal(drawings.canRedo, false)
})

test('the distance to a line ends at its ends', () => {
  assert.equal(distance(5, 3, 0, 0, 10, 0), 3)
  assert.equal(distance(13, 4, 0, 0, 10, 0), 5)
  assert.equal(distance(3, 4, 0, 0, 0, 0), 5)
})

test('another tool starts afresh', () => {
  const tools = new Tools(new DrawingStore(undefined, () => {}))
  const layer = new DrawingLayer(tools, { repaint() {}, round: (price) => price })
  layer.setSymbol('A')
  const area = new Area(null, 1)
  area.height = 100
  const view = { index: (x: number) => x, time: (index: number) => index } as TimeView
  const click = (x: number) => layer.grip({ x, y: 50, area }, view)!.end!(false)
  tools.set({ kind: 'trend' })
  click(1)
  tools.set({ kind: 'horizontal' })
  click(2)
  assert.deepEqual(tools.store.of('A').map((d) => [d.kind, d.points.length]), [['horizontal', 1]])
})

test('the first chart keeps its id although nothing was stored', () => {
  const ids = () => desk().store.charts()
  assert.deepEqual(ids(), ids())
  const { store } = desk()
  store.keep('A')
  store.setGrid('2h')
  assert.equal(new Set(store.charts()).size, 2)
})

test('the column and the pages below the charts survive saving', async () => {
  let saved: unknown = null
  const desk = new DeskStore(null, { symbol: 'EURUSD', timeframe: 'H1' }, async (value) => void (saved = value), 0)
  assert.deepEqual(desk.snapshot().panels, { side: 'watchlist', page: 'positions', open: null })
  desk.arrange({ side: null, page: 'tester', open: false })
  desk.prefer({ byRisk: true })
  desk.flush()
  assert.deepEqual(new DeskStore(saved, { symbol: 'X', timeframe: 'H1' }, async () => {}).snapshot().planning, { byRisk: true, quick: true, trades: false, ladder: false, attach: true, stops: {} })
  assert.deepEqual(readPlanning({ byRisk: 1, quick: false }), { byRisk: false, quick: false, trades: false, ladder: false, attach: true, stops: {} })
  assert.deepEqual(new DeskStore(saved, { symbol: 'X', timeframe: 'H1' }, async () => {}).snapshot().panels, { side: null, page: 'tester', open: false })
  assert.deepEqual(readPanels({ side: 'constructor', page: 7, open: 'yes' }), { side: 'watchlist', page: 'positions', open: null })
})

test('a window has charts of its own, and they go with it', async () => {
  const { store, stored } = desk()
  store.setGrid('2h')
  store.addWindow()
  const [extra] = windowsOf(store.snapshot().scene)
  const { active } = store.snapshot()
  assert.equal(chartsIn(store.snapshot().scene, extra)[0]!.id, active)
  store.show({ symbol: 'GBPUSD' })
  store.setGrid('4', extra!.id)
  store.setGrid('1')
  store.placeWindow(extra!.id, { left: -1920, top: 0, width: 1900, height: 1000 })
  const { scene } = store.snapshot()
  // The charts of the program come first, also the one that waits for a larger grid.
  assert.deepEqual(scene.charts.map((c) => c.window === extra!.id), [false, false, true, true, true, true])
  assert.deepEqual(shownOf(scene).map((c) => c.symbol), ['EURUSD', 'GBPUSD', 'GBPUSD', 'GBPUSD', 'GBPUSD'])
  store.keep('Two screens')
  await wait(20)
  const saved = stored.at(-1)

  store.closeWindow(extra!.id)
  assert.deepEqual([store.snapshot().scene.windows, store.snapshot().scene.charts.length], [undefined, 2])
  assert.ok(store.snapshot().scene.charts.some((c) => c.id === store.snapshot().active))

  const again = desk(saved).store
  assert.deepEqual(again.snapshot().scene, scene)
  again.closeWindow(extra!.id)
  again.open(again.snapshot().layouts[0]!.id)
  assert.deepEqual(windowsOf(again.snapshot().scene)[0]!.bounds, { left: -1920, top: 0, width: 1900, height: 1000 })
  for (let i = 0; i < 9; i++) again.addWindow()
  assert.equal(windowsOf(again.snapshot().scene).length, mostWindows)
})

test('charts of a window that is not there are left out', () => {
  const chart = { id: 'a', symbol: 'EURUSD', timeframe: 'H1' }
  const lost = { ...chart, id: 'b', window: 'w' }
  assert.equal(readScene({ grid: '1', charts: [chart, lost] })!.charts.length, 1)
  assert.equal(readScene({ grid: '1', charts: [lost], windows: [{ id: 'w', grid: '1' }] }), null)
  const { windows, charts } = readScene({ grid: '1', charts: [lost, chart], windows: [{ id: 'w', grid: '2h', bounds: { left: 0 } }, 3] })!
  assert.deepEqual([windows, charts.map((c) => c.window)], [[{ id: 'w', grid: '2h' }], [undefined, 'w', 'w']])
})

test('a new user has no lines of news and no templates, one from before keeps both', async () => {
  const saved: unknown[] = []
  const first = { symbol: 'EURUSD', timeframe: 'H1' } as const
  const of = (value: unknown, bare: boolean) => new DeskStore(value, first, async (x) => void saved.push(JSON.parse(JSON.stringify(x))), 0, bare).snapshot()
  assert.deepEqual([of(null, true).news.lines, of(null, true).templates], ['off', []])
  await new Promise((r) => setTimeout(r, 20))
  const file = saved.at(-1) as { bare: boolean }
  assert.equal(file.bare, true, 'the next start has to know it')
  assert.deepEqual([of(file, true).news.lines, of(file, true).templates], ['off', []])
  saved.length = 0
  assert.deepEqual([of({ version: 1 }, false).news.lines, of({ version: 1 }, false).templates], ['high', null])
  await new Promise((r) => setTimeout(r, 20))
  assert.deepEqual(saved, [], 'nothing is written before a change')
})

test('the timeframes of the main window stay with its own charts', () => {
  const { store } = desk()
  store.setGrid('2h')
  const [first, second] = store.snapshot().scene.charts.map((c) => c.id)
  store.activate(second!)
  store.addWindow()
  const { active, home, scene } = store.snapshot()
  assert.equal(scene.charts.find((c) => c.id === active)!.window !== undefined, true)
  assert.equal(home, second)
  store.setGrid('1')
  assert.equal(store.snapshot().home, first, 'what is out of sight cannot be the one')
  store.closeWindow(windowsOf(store.snapshot().scene)[0]!.id)
  assert.equal(store.snapshot().home, store.snapshot().active)
})
