import assert from 'node:assert/strict'
import { test } from 'node:test'
import { bookPane, heatContent } from '../analysis/draw'
import { own } from '../analysis/own'
import { theme } from '../chart/view'
import { readContent } from '../remote/commands'
import { byRow, type Depth, type DepthMoment, filtered, heatmapOf, joined, longest, noFilter, perBar, readWalls, type Step, sumOf, toneOf, usualSizes, usualWalls, wallsOf, withdrawnOf } from './book'
import { DepthSource, type Tools } from './source'
import { filterText, rangeText } from './words'

const steps = (from: number, by: number, sizes: number[]): Step[] => sizes.map((size, i) => ({ price: Number((from + by * i).toFixed(5)), size }))
const book = (second: number, bids: Step[], asks: Step[], known = true): DepthMoment => ({ at: 1e12 + second * 1000, time: second * 1000, known, bids: known ? bids : [], asks: known ? asks : [] })
const usual = [100, 200, 300, 400, 500]
const plain = (second: number) => book(second, steps(99, -1, usual), steps(101, 1, usual))
const gap = (second: number) => book(second, [], [], false)
const walled = (second: number, size = 1200) => book(second, steps(99, -1, usual), steps(101, 1, [100, 200, size, 400, 500]))

test('sizes add up in the rows of the ladder', () => {
  // Five points are a row, as in the ladder.
  assert.deepEqual([...byRow([{ price: 1.06123, size: 2 }, { price: 1.06125, size: 3 }, { price: 1.06129, size: 5 }], 0.00005)], [[21225, 5], [21226, 5]])
  assert.equal(byRow([], 1).size, 0)
})

test('an answer continues the history, or shows that it began anew', () => {
  const [a, b, c] = [plain(0), plain(10), plain(20)]
  assert.deepEqual(joined([], [a, b]), [a, b])
  // The moment that held at the time asked for comes again.
  assert.deepEqual(joined([a, b], [b, c]), [a, b, c])
  assert.equal(joined([a, b], [c]), null)
  assert.equal(joined([a], []), null)
  const late = plain(longest / 1000 + 15)
  // What held an hour ago is still needed.
  assert.deepEqual(joined([a, b, c], [c, late]), [b, c, late])
})

test('a gap is never filled in the heatmap', () => {
  const map = heatmapOf([plain(0), gap(20), plain(50)], 70_000, 1)!
  assert.deepEqual([...new Set(map.cells.map((x) => `${x.from}-${x.to}`))], ['0-20000', '50000-70000'])
  assert.equal(map.since, 0)
  assert.equal(heatmapOf([gap(0)], 70_000, 1), null)
  assert.equal(heatmapOf([], 70_000, 1), null)
  // It begins with the first book that is certain.
  assert.equal(heatmapOf([gap(0), plain(30)], 70_000, 1)!.since, 30_000)
})

test('a cell has the average size over its time', () => {
  const map = heatmapOf([book(0, [{ price: 99, size: 100 }], []), book(30, [{ price: 99, size: 300 }], []), book(45, [], [])], 60_000, 1)!
  assert.deepEqual(map.cells, [{ from: 0, to: 60_000, row: 99, size: (100 * 30 + 300 * 15) / 60, wall: false, there: 45_000 }])
  assert.equal(toneOf(0, 10, 5), 0)
  assert.equal(toneOf(50, 10, 5), 4)
  assert.equal(toneOf(5, 0, 5), 0)
})

test('rows are as high as the prices are apart', () => {
  assert.equal(heatmapOf([book(0, steps(99, -0.25, [1, 1]), [])], 1000, 0.05)!.step, 0.25)
  assert.equal(heatmapOf([book(0, steps(99, -0.01, [1, 1]), [])], 1000, 0.05)!.step, 0.05)
})

test('a wall is large for its place and has to stand for a while', () => {
  assert.deepEqual(usualSizes([plain(0)], 60_000), usual)
  const found = wallsOf([plain(0), walled(100), plain(170), walled(300), walled(301, 1300)], 380_000)
  assert.deepEqual(found.map((x) => [x.side, x.price, x.from, x.to, x.size, x.stands, x.atLeast]), [['sell', 103, 100_000, 170_000, 1200, false, false], ['sell', 103, 300_000, 380_000, 1300, true, false]])
  // Too short, and too small.
  assert.deepEqual(wallsOf([plain(0), walled(100), plain(159)], 300_000), [])
  assert.deepEqual(wallsOf([plain(0), walled(100, 899)], 300_000), [])
  // The last step is always large, which makes it none.
  assert.deepEqual(wallsOf([plain(0)], 300_000), [])
  // One that stands from the beginning on one side is not the usual.
  assert.deepEqual(wallsOf([walled(0)], 120_000).map((x) => [x.price, x.atLeast]), [[103, true]])
})

test('a gap does not count for a wall', () => {
  const found = wallsOf([plain(0), walled(200), gap(250), walled(270)], 340_000)
  assert.deepEqual(found.map((x) => [x.from, x.to]), [[270_000, 340_000]])
  assert.deepEqual(wallsOf([plain(0), walled(200), gap(250), walled(270)], 320_000), [])
})

test('the chart shows walls only if wanted, and nothing before the recording', () => {
  const chart = { bars: { length: 1, time: () => 0 }, market: { symbol: 'X', timeframe: 'M1', digits: 0 } } as never
  const history = { moments: [plain(0), walled(200)], until: 300_000 }
  const { heat } = heatContent(own('heatmap'), history, 'live', chart)
  assert.deepEqual(heat!.names!.map((x) => [x.price, x.text]), [[103, 'Wall 103']])
  assert.match(heat!.note('15:09'), /15:09/)
  assert.equal(heatContent(own('heatmap', { walls: false }), history, 'live', chart).heat!.names!.length, 0)
  const old = heatContent(own('heatmap'), history, 'unknown', chart).heat!
  assert.match(old.note('15:09'), /gerade unbekannt/)
  // What was recorded stays, but nobody knows whether the wall still stands.
  assert.deepEqual([old.names!.length, old.cells.some((c) => c.color === `${theme.heatWall}f2`)], [0, true])
  const none = heatContent(own('heatmap'), null, 'refused', chart).heat!
  assert.deepEqual([none.since, none.cells.length], [null, 0])
  assert.match(none.note(''), /nicht verfügbar/)
})

test('an AI learns how sure the order book is, and reads only walls that stand', () => {
  const bars = { length: 1, time: () => 0, find: () => 0 } as never
  const chart = { bars, market: { symbol: 'X', timeframe: 'M1', digits: 0 } } as never
  const history = { moments: [plain(0), walled(200)], until: 300_000 }
  const read = (state: Depth['state'], h: typeof history | null = history) => readContent(heatContent(own('heatmap'), h, state, chart), bars).orderBook
  assert.deepEqual(read('live'), { state: 'live', since: 0, walls: [{ price: 103, text: 'Wall 103' }] })
  assert.deepEqual(read('unknown'), { state: 'unknown', since: 0, walls: [] })
  assert.deepEqual(read('refused', null), { state: 'refused', since: null, walls: [] })
})

const tick = (ms = 0) => new Promise((done) => setTimeout(done, ms))
const depthOf = (symbol: string, state: Depth['state'] = 'live'): Depth => ({ symbol, state, bids: [], asks: [], time: 1, receivedAt: 1, corrected: 0 })
function source(part: Partial<Tools> = {}) {
  const sent: string[][] = []
  const s = new DepthSource({ send: (x) => void sent.push(x), history: async () => ({ moments: [] }), offset: () => null, visible: () => true, every: 5, linger: 5, ...part })
  return { s, sent }
}

test('a symbol stays while anybody looks, and a little longer', async () => {
  const { s, sent } = source()
  const [a, b] = [s.follow('A'), s.follow('A')]
  a()
  a()
  await tick(15)
  assert.deepEqual(sent, [['A']])
  b()
  // Another part takes over before it is gone.
  const c = s.follow('A')
  await tick(15)
  assert.deepEqual(sent, [['A']])
  c()
  await tick(15)
  assert.deepEqual(sent, [['A'], []])
})

test('no more than four symbols, that of the user among them', async () => {
  const { s, sent } = source()
  const ends = ['A', 'B', 'C', 'D', 'E'].map((x) => s.follow(x))
  assert.deepEqual([sent.at(-1), s.state('E').value], [['A', 'B', 'C', 'D'], 'full'])
  const f = s.follow('F', { first: true })
  assert.deepEqual([sent.at(-1), s.state('D').value], [['F', 'A', 'B', 'C'], 'full'])
  assert.ok(sent.every((x) => x.length <= 4))
  f()
  // One that nobody looks at any more makes room at once.
  assert.deepEqual([[...sent.at(-1)!].sort(), s.state('D').value], [['A', 'B', 'C', 'F'], 'full'])
  s.follow('D')
  assert.deepEqual(s.state('D').value, 'waiting')
  ends.forEach((end) => end())
})

test('without a connection nothing of the book stays', () => {
  const { s } = source()
  s.follow('A')
  s.receive([depthOf('A'), depthOf('B')])
  // An AI may look at others.
  assert.deepEqual([s.state('A').value, s.book('A').value?.symbol, s.book('B').value], ['live', 'A', null])
  s.receive([depthOf('A', 'unknown')])
  assert.equal(s.state('A').value, 'unknown')
  s.receive([depthOf('A')])
  s.receive(null)
  assert.deepEqual([s.state('A').value, s.book('A').value], ['waiting', null])
})

test('a failed answer keeps what is known and is tried again', async () => {
  let count = 0
  const { s } = source({ history: async () => { if (++count % 2) throw new Error('notFound'); return { moments: [plain(0)] } } })
  const end = s.follow('A', { history: true })
  await tick(2)
  assert.equal(s.history('A').value, null)
  await tick(40)
  assert.ok(count >= 3)
  assert.deepEqual(s.history('A').value!.moments, [plain(0)])
  end()
})

test('the history is asked for from the last moment on, and anew after a loss', async () => {
  const asked: number[] = []
  let answers: DepthMoment[][] = [[plain(0), plain(1)], [plain(1), plain(2)], [plain(9)], [plain(9)]]
  const { s } = source({ history: async (_, from) => { asked.push(from); return { moments: answers.shift() ?? [plain(9)] } } })
  const end = s.follow('A', { history: true })
  await tick(60)
  assert.deepEqual(asked.slice(0, 4), [0, plain(1).at, plain(2).at, 0])
  assert.deepEqual(s.history('A').value!.moments, [plain(9)])
  // Not live, so the last book does not go on until now.
  assert.equal(s.history('A').value!.until, 9000)
  end()
  await tick(20)
  assert.equal(s.history('A').value, null)
  const count = asked.length
  await tick(20)
  assert.equal(asked.length, count)
  answers = []
})

test('the user decides what counts as a wall', () => {
  const moments = [plain(0), walled(100), plain(170)]
  assert.equal(wallsOf(moments, 300_000).length, 1)
  assert.equal(wallsOf(moments, 300_000, { times: 5, minutes: 1 }).length, 0)
  assert.equal(wallsOf(moments, 300_000, { times: 3, minutes: 2 }).length, 0)
  assert.equal(wallsOf([plain(0), walled(100), plain(101)], 300_000, { times: 3, minutes: 0 }).length, 1)
  assert.deepEqual(readWalls({ times: 0, minutes: 2 }), { times: usualWalls.times, minutes: 2 })
  assert.deepEqual(readWalls(null), usualWalls)
})

test('the filter leaves the largest, and what stays long enough', () => {
  const at = (second: number, sizes: Record<number, number>) => book(second, Object.entries(sizes).map(([p, size]) => ({ price: Number(p), size })).sort((a, b) => b.price - a.price), [])
  const moments = [at(0, { 99: 10, 98: 50, 97: 20 }), at(30, { 99: 10, 98: 50 }), at(120, { 99: 10 })]
  const map = heatmapOf(moments, 240_000, 1, [])!
  const rows = (m: typeof map) => m.cells.map((c) => [c.from / 1000, c.row])
  assert.deepEqual(rows(map), [[0, 99], [0, 98], [0, 97], [120, 99]])
  assert.deepEqual(rows(filtered(map, { ...noFilter, only: 25 }, null)), [[0, 98]])
  // The third was there for half a minute only, though its cell has two.
  assert.deepEqual(rows(filtered(map, { ...noFilter, minutes: 1 }, null)), [[0, 99], [0, 98], [120, 99]])
  assert.deepEqual(rows(filtered(map, { ...noFilter, minutes: 3 }, null)), [[0, 99], [120, 99]])
  assert.equal(filtered(map, { ...noFilter, contrast: false }, null).strong, 50)
  // A wall stays whatever the size.
  const wall = { ...map, cells: map.cells.map((c) => ({ ...c, wall: c.row === 97 })) }
  assert.deepEqual(rows(filtered(wall, { ...noFilter, only: 1, minutes: 60 }, null)), [[0, 97]])
})

test('only what vanished before the price came counts as withdrawn', () => {
  const bids = (second: number, ...prices: number[]) => book(second, prices.map((price) => ({ price, size: 1 })), [])
  const rows = (moments: DepthMoment[], until = 100_000) => [...withdrawnOf(moments, until, 1)].map(([row, all]) => [row, all.map((x) => [x.from / 1000, x.to / 1000])])
  assert.deepEqual(rows([bids(0, 99, 98, 97), bids(20, 99, 97)]), [[98, [[0, 20]]]])
  // Back after a moment.
  assert.deepEqual(rows([bids(0, 99, 98, 97), bids(20, 99, 97), bids(25, 99, 98, 97)]), [])
  // The price went through it, or it left the part that the broker shows.
  assert.deepEqual(rows([bids(0, 99, 98, 97), bids(20, 97, 96)]), [])
  assert.deepEqual(rows([bids(0, 99, 98, 97), bids(20, 100, 99, 98)]), [])
  // Nobody knows what happened during a gap.
  assert.deepEqual(rows([bids(0, 99, 98, 97), gap(10), bids(20, 99, 97)]), [])
  const map = heatmapOf([bids(0, 99, 98, 97), bids(110, 99, 97)], 240_000, 1, [])!
  const left = filtered(map, { ...noFilter, gone: false }, withdrawnOf([bids(0, 99, 98, 97), bids(110, 99, 97)], 240_000, 1))
  assert.deepEqual([map.cells.some((c) => c.row === 98), left.cells.some((c) => c.row === 98)], [true, false])
})

const minutes = { length: 4, time: (i: number) => i * 60_000, find: (time: number) => Math.min(3, Math.floor(time / 60_000)) }

test('a candle has the average over its time, and none during a gap', () => {
  const sized = (second: number, size: number) => book(second, [{ price: 99, size }], [])
  const sum = (m: DepthMoment) => sumOf(m.bids, 0, 0)
  assert.deepEqual(perBar([sized(70, 10), sized(90, 40), gap(120), sized(190, 5)], 200_000, minutes, sum), [null, (10 * 20 + 40 * 30) / 50, null, 5])
  assert.deepEqual(perBar([], 200_000, minutes, sum), [null, null, null, null])
  const sides = plain(0).bids
  assert.deepEqual([sumOf(sides, 0, 0), sumOf(sides, 200, 400), sumOf(sides, 400, 200), sumOf(sides, 300, 0)], [1500, 900, 900, 1200])
})

test('the areas below the candles show the book, and where it begins', () => {
  const history = { moments: [book(60, steps(99, -1, [3, 1]), steps(101, 1, [1, 3]))], until: 120_000 }
  const tracker = bookPane(own('tracker', { from: 2 }), history, 'live', minutes as never)
  assert.deepEqual(tracker.plots!.map((p) => 'values' in p && [...(p.values as number[])]), [[null, 3, null, null], [null, 3, null, null]])
  assert.equal(tracker.heat!.since, 60_000)
  const share = bookPane(own('imbalance', { steps: 1 }), history, 'live', minutes as never)
  assert.deepEqual('values' in share.plots![0]! && [...(share.plots![0].values as number[])], [null, 75, null, null])
  const none = bookPane(own('tracker'), null, 'refused', minutes as never)
  assert.equal(none.plots, undefined)
  assert.deepEqual(readContent(none, minutes as never).orderBook, { state: 'refused', since: null })
})

test('a filter and a range are told in a few words', () => {
  assert.equal(filterText(noFilter), null)
  assert.equal(filterText({ only: 5, minutes: 2, gone: true, contrast: true }), 'Größte 5 %, mindestens 2 Min.')
  assert.equal(filterText({ only: 100, minutes: 0, gone: false, contrast: true }), 'Ohne Zurückgezogenes')
  assert.deepEqual([rangeText(0, 0), rangeText(100, 0), rangeText(0, 500), rangeText(500, 100)], ['Alle Preisstufen', 'Je Preisstufe ab 100', 'Je Preisstufe bis 500', 'Je Preisstufe 100 bis 500'])
})

test('one change of the symbol sends one list', async () => {
  const { s, sent } = source()
  const end = s.follow('A')
  end()
  const other = s.follow('B')
  assert.deepEqual(sent, [['A'], ['B']])
  await tick(20)
  assert.equal(sent.length, 2)
  // Back in time, nothing is sent at all.
  other()
  s.follow('B')
  await tick(20)
  assert.equal(sent.length, 2)
})
