import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bar } from '../api'
import type { Market } from './api'
import { BarStore } from './bars'
import { DrawingStore, kinds, pointsOf, readDrawings } from './drawings'
import { DrawingLayer, Tools } from './tools'
import { derive, resample, usualBox, volumeBars } from './derive'
import { digitsFor, indexOf, logMarks, priceMarks, spread, timeAt, timeMarks } from './scale'
import { extended, histogramRects, studyRange, type StudyState } from './study'
import { Area, TimeView } from './view'

const hour = 3600
const friday = Date.UTC(2026, 11, 18, 20) / 1000
const bar = (time: number, close = 1): Bar => ({ time, open: 1, high: 2, low: 0.5, close, volume: 3 })
/** Friday 20:00 to 23:00, then Monday from 0:00. */
const weekend = () => {
  const bars = new BarStore()
  bars.merge([0, 1, 2, 3, 52, 53, 54].map((h) => bar(friday + h * hour)))
  return bars
}
const times = (b: BarStore) => Array.from({ length: b.length }, (_, i) => b.time(i) / 1000)

test('merging replaces, appends and inserts, but leaves older candles to the paging', () => {
  const bars = new BarStore()
  assert.equal(bars.merge([bar(100), bar(300)]), 2)
  assert.equal(bars.merge([bar(200), bar(300, 9), bar(400)]), 1)
  assert.deepEqual(times(bars), [100, 200, 300, 400])
  assert.equal(bars.close(2), 9)
  bars.merge([bar(50)])
  assert.deepEqual(times(bars), [100, 200, 300, 400])
  assert.equal(bars.prepend([bar(50), bar(100, 7)]), 1)
  assert.deepEqual(times(bars), [50, 100, 200, 300, 400])
  assert.equal(bars.close(1), 1)
  assert.equal(bars.prepend([bar(50)]), 0)
  assert.equal(bars.packed().length, 30)
})

test('many candles one by one', () => {
  const bars = new BarStore()
  for (let i = 0; i < 5000; i++) bars.merge([bar(i * 60, i)])
  assert.equal(bars.length, 5000)
  assert.equal(bars.close(4999), 4999)
  assert.equal(bars.find(4999 * 60_000 + 59_999), 4999)
  assert.equal(bars.find(-1), -1)
})

test('positions skip the weekend and go on beyond both ends', () => {
  const bars = weekend()
  for (let i = -5; i < 12; i++) assert.equal(indexOf(bars, 'H1', timeAt(bars, 'H1', i)), i)
  const saturday = (friday + 20 * hour) * 1000
  assert.equal(indexOf(bars, 'H1', saturday), 3)
  assert.equal(indexOf(bars, 'H1', bars.time(2) + 59 * 60_000), 2)
})

test('months have different lengths', () => {
  const bars = new BarStore()
  bars.merge([bar(Date.UTC(2026, 10, 1) / 1000), bar(Date.UTC(2026, 11, 1) / 1000)])
  assert.equal(timeAt(bars, 'MN1', 3), Date.UTC(2027, 1, 1))
  assert.equal(timeAt(bars, 'MN1', -9), Date.UTC(2026, 1, 1))
  for (let i = -30; i < 30; i++) assert.equal(indexOf(bars, 'MN1', timeAt(bars, 'MN1', i)), i)
})

test('marks on the time axis keep their distance and stay when panning', () => {
  const bars = weekend()
  const timeOf = (i: number) => timeAt(bars, 'H1', i)
  const marks = timeMarks(timeOf, 'H1', -200, 60, 10, 74)
  assert.ok(marks.length > 5)
  const sorted = marks.map((m) => m.index).sort((a, b) => a - b)
  sorted.slice(1).forEach((x, i) => assert.ok((x - sorted[i]!) * 10 >= 74))
  assert.ok(marks.some((m) => m.index === 4 && m.strong), 'Monday is marked')
  const moved = timeMarks(timeOf, 'H1', -190, 70, 10, 74)
  const inner = (list: typeof marks) => list.map((m) => m.index).filter((i) => i > -180 && i < 50).sort((a, b) => a - b)
  assert.deepEqual(inner(moved), inner(marks))
})

test('marks on the price axis are round and never finer than a price', () => {
  assert.deepEqual(priceMarks(1.1003, 1.1021, 4, 5).map((p) => p.toFixed(5)), ['1.10050', '1.10100', '1.10150', '1.10200'])
  assert.ok(priceMarks(1, 1.00003, 20, 5).length <= 4)
  assert.deepEqual(priceMarks(5, 5, 4, 2), [])
  assert.deepEqual(priceMarks(-1, 1, 4, null), [-1, -0.5, 0, 0.5, 1])
  assert.equal(digitsFor(100), 0)
  assert.equal(digitsFor(0.002), 5)
})

test('zooming keeps the candle under the pointer', () => {
  const market: Market = { symbol: 'X', timeframe: 'H1', digits: 2 }
  const bars = new BarStore()
  bars.merge(Array.from({ length: 500 }, (_, i) => bar(i * hour)))
  const view = new TimeView(bars, market)
  view.width = 800
  const before = view.index(300)
  view.zoom(1.5, 300)
  assert.ok(Math.abs(view.index(300) - before) < 1e-9)
  assert.ok(Math.abs(view.index(view.x(77.5)) - 77.5) < 1e-9)
  view.pan(1e9)
  assert.ok(view.range()[1] >= 0)
  view.pan(-1e9)
  assert.ok(view.x(499) > 0)
})

test('an area maps prices both ways, even for a flat market', () => {
  const area = new Area(null, 1)
  area.top = 10
  area.height = 200
  area.fit(5, 5, 0.1)
  assert.ok(area.max > 5 && area.min < 5)
  assert.ok(Math.abs(area.price(area.y(5)) - 5) < 1e-9)
  const { min, max } = area
  area.fit(Infinity, -Infinity, 0.1)
  assert.deepEqual([area.min, area.max], [min, max])
})

test('lines go on to the edge', () => {
  const area = { top: 0, height: 100 }
  assert.deepEqual(extended(10, 50, 20, 50, true, true, 200, area), [0, 50, 200, 50])
  assert.deepEqual(extended(10, 10, 20, 20, false, true, 200, area), [10, 10, 100, 100])
  const [, , x2] = extended(-500, 50, -400, 50, false, true, 200, area)
  assert.ok(x2 >= 200)
})

test('labels move apart around the price', () => {
  assert.deepEqual(spread([50, 48, 90, 52], 18, 0, 200), [34, 16, 90, 52])
  assert.deepEqual(spread([50], 18, 0, 200), [50])
})

test('levels count only for the scale of their own study', () => {
  const bars = weekend()
  const view = new TimeView(bars, { symbol: 'X', timeframe: 'H1', digits: 2 })
  view.width = 800
  const level = { title: '', price: 70, color: '#fff', dash: 'solid' as const, width: 1, visible: true }
  const rsi: StudyState = {
    options: { id: 'rsi', title: 'RSI', area: 'own' }, visible: true, status: { kind: 'ready' },
    content: { start: bars.time(0), levels: [level] },
  }
  assert.deepEqual(studyRange(rsi, new Area('rsi', 1), view), [70, 70])
  assert.deepEqual(studyRange(rsi, new Area('macd', 1), view), [Infinity, -Infinity])
  assert.deepEqual(studyRange(rsi, new Area(null, 1), view), [Infinity, -Infinity])
})

test('histogram bars end at the right edge and stay in their area', () => {
  Object.assign(globalThis, { devicePixelRatio: 1 })
  const area = new Area(null, 1)
  Object.assign(area, { top: 10, height: 100, min: 0, max: 100 })
  const bar = (bottom: number, top: number, size: number) => ({ bottom, top, size, color: 'red' })
  const h = { overlay: false, width: 0.5, bars: [bar(50, 60, 4), bar(60, 70, 2), bar(95, 120, 1), bar(130, 140, 9), bar(-20, -5, 9), bar(10, 20, 0)] }
  const rects = histogramRects({ ...h, max: 4 }, area, 200).map((r) => [r.x, r.y, r.width, r.height])
  assert.deepEqual(rects, [[0, 50, 200, 9], [100, 40, 100, 9], [150, 10, 50, 4]])
  assert.equal(histogramRects(h, area, 180)[0]!.width, 80, 'the largest bar takes all, seen or not')
  assert.deepEqual(histogramRects({ ...h, bars: [bar(1, 2, 0)] }, area, 200), [])
  assert.equal(histogramRects({ ...h, bars: [bar(50, 50.001, 1)] }, area, 200)[0]!.height, 1)
})

const walk = (count: number): Bar[] => {
  let seed = 7
  const next = () => ((seed = (seed * 16807) % 2147483647) / 2147483647 - 0.5)
  let price = 100
  return Array.from({ length: count }, (_, i) => {
    const open = price
    price += next() * 2
    return { time: i * hour, open, close: price, high: Math.max(open, price) + 0.3, low: Math.min(open, price) - 0.3, volume: 5 }
  })
}
const closes = (values: number[]): BarStore => {
  const out = new BarStore()
  out.merge(values.map((close, i) => ({ time: (i + 1) * hour, open: values[i - 1] ?? close, close, high: Math.max(close, values[i - 1] ?? close), low: Math.min(close, values[i - 1] ?? close), volume: 1 })))
  return out
}
const shape = (bars: BarStore) => Array.from({ length: bars.length }, (_, i) => [bars.open(i), bars.close(i)])

test('every scale maps prices both ways and keeps up with dragging', () => {
  for (const logarithmic of [false, true]) {
    for (const inverted of [false, true]) {
      const area = new Area(null, 1)
      Object.assign(area, { top: 30, height: 400, logarithmic, inverted })
      area.fit(20, 180, 0.2)
      const check = () => {
        for (const p of [20, 33.3, 100, 180]) assert.ok(Math.abs(area.price(area.y(p)) - p) < 1e-9, `${logarithmic} ${inverted} ${p}`)
        assert.equal(area.y(150) < area.y(50), !inverted)
      }
      check()
      assert.ok(Math.abs(area.y(inverted ? 180 : 20) - 430) > 40, 'room for the volume below')
      const y = area.y(100)
      area.shift(25)
      assert.ok(Math.abs(area.y(100) - y - 25) < 1e-6, 'follows the pointer')
      check()
      const middle = area.price(230)
      area.stretch(1.3)
      assert.ok(Math.abs(area.price(230) - middle) < 1e-9)
      check()
    }
  }
})

test('marks of a logarithmic scale are round and apart', () => {
  const area = new Area(null, 1)
  Object.assign(area, { height: 500, logarithmic: true, min: 1, max: 1000 })
  const marks = logMarks(area.price, 0, 500, 44, 2)
  assert.ok(marks.length >= 8 && marks.length <= 12)
  marks.slice(1).forEach((m, i) => assert.ok(area.y(marks[i]!) - area.y(m) > 20))
})

test('Heikin Ashi averages, one bar for each candle', () => {
  const real = new BarStore()
  real.merge([{ time: 60, open: 10, high: 14, low: 8, close: 12, volume: 1 }, { time: 120, open: 12, high: 16, low: 11, close: 15, volume: 1 }])
  const { bars, source } = derive(real, 'heikinAshi', 0, 2)!
  assert.equal(source, null)
  assert.deepEqual(shape(bars), [[11, 11], [11, 13.5]])
  assert.deepEqual([bars.high(1), bars.low(1)], [16, 11])
})

test('Renko turns after two boxes and stays on its grid', () => {
  assert.deepEqual(shape(derive(closes([10, 11, 13.2, 12.1, 11, 9.9]), 'renko', 1, 2)!.bars), [[10, 11], [11, 12], [12, 13], [12, 11], [11, 10]])
  const all = walk(3000)
  const [long, short] = [new BarStore(), new BarStore()]
  long.merge(all)
  short.merge(all.slice(1500))
  const [a, b] = [long, short].map((x) => shape(derive(x, 'renko', 0.5, 2)!.bars).slice(-200))
  assert.deepEqual(a, b, 'older candles change nothing')
})

test('range bars all go equally far and follow each other', () => {
  const real = new BarStore()
  real.merge(walk(500))
  const { bars } = derive(real, 'range', 1, 5)!
  assert.ok(bars.length > 100)
  for (let i = 0; i < bars.length - 1; i++) {
    assert.ok(Math.abs(bars.high(i) - bars.low(i) - 1) < 1e-4)
    assert.equal(bars.open(i + 1), bars.close(i))
  }
  assert.ok(Math.abs(bars.close(bars.length - 1) - real.close(499)) < 1e-4)
})

test('line break, Kagi and Point & Figure turn where they should', () => {
  assert.deepEqual(shape(derive(closes([10, 11, 12, 13, 12.5, 10.5, 9.5, 14]), 'lineBreak', 0, 2)!.bars), [[10, 10], [10, 11], [11, 12], [12, 13], [12, 9.5], [12, 14]])
  const kagi = derive(closes([10, 13, 12.5, 11, 14, 10]), 'kagi', 2, 2)!
  assert.deepEqual(shape(kagi.bars), [[10, 13], [13, 11], [11, 14], [14, 10]])
  assert.deepEqual(kagi.strokes.map((s) => s.thick), [true, true, true, true])
  assert.equal(kagi.strokes[3]!.turn, 11, 'thin below the turn before')
  assert.deepEqual(shape(derive(closes([10, 13.4, 11, 10.2, 9.9, 12.8]), 'pointFigure', 1, 2)!.bars), [[9.5, 13.5], [12.5, 9.5]])
})

test('bars that follow the price can be found again by time', () => {
  const real = new BarStore()
  real.merge(walk(2000))
  for (const style of ['renko', 'range', 'lineBreak', 'kagi', 'pointFigure'] as const) {
    const { bars, source } = derive(real, style, usualBox(real, 5) / 4, 5)!
    assert.equal(source!.length, bars.length)
    assert.equal(source!.at(-1), 1999)
    let volume = 0
    for (let i = 0; i < bars.length; i++) {
      assert.equal(indexOf(bars, 'H1', bars.time(i)), i)
      volume += bars.volume(i)
    }
    assert.equal(volume, 10_000, style)
  }
})

const minute = 60_000
const minutes = (from: number, volumes: number[]) => {
  const out = new BarStore()
  out.merge(volumes.map((volume, i) => ({ time: (from + i * minute) / 1000, open: i, high: i + 2, low: i - 1, close: i + 1, volume })))
  return out
}

test('bars of volume end with the minute that fills them, and each day begins anew', () => {
  const night = 5 * 86_400_000
  const real = minutes(night - 10 * minute, Array(20).fill(100))
  const m1 = minutes(night - 10 * minute, Array(20).fill(100))
  const { bars, source, begin } = volumeBars(m1, 250, real)!
  // The first day may have begun earlier, so it is left out.
  assert.deepEqual([bars.length, bars.time(0), begin], [4, night, 10])
  assert.deepEqual([0, 1, 2, 3].map((i) => bars.volume(i)), [300, 300, 300, 100])
  assert.deepEqual([bars.open(0), bars.high(0), bars.low(0), bars.close(0)], [10, 14, 9, 13])
  assert.deepEqual(source, [12, 15, 18, 19])
  assert.equal(volumeBars(minutes(night, [100, 100]), 250, real)!.bars.length, 1, 'one day alone is shown as it is')
})

test('older minutes do not move the bars of volume, and newer ones only the last', () => {
  const volumes = Array.from({ length: 4000 }, (_, i) => 50 + ((i * 37) % 90))
  const from = 5 * 86_400_000
  const real = minutes(from, volumes)
  const whole = shape(volumeBars(real, 1000, real)!.bars)
  const later = minutes(from + 1200 * minute, volumes.slice(1200))
  const part = volumeBars(later, 1000, later)!.bars
  assert.equal(part.length > 50, true)
  const time = (b: BarStore) => Array.from({ length: b.length }, (_, i) => [b.time(i), b.volume(i)])
  assert.deepEqual(time(part), time(volumeBars(real, 1000, real)!.bars).slice(-part.length))
  const cut = minutes(from, volumes.slice(0, 3000))
  const before = shape(volumeBars(cut, 1000, cut)!.bars)
  assert.deepEqual(before.slice(0, -1), whole.slice(0, before.length - 1))
})

test('studies move to the bars that are drawn', () => {
  const real = closes([10, 11, 13.2, 13.3, 13.4, 11, 10.9])
  const { bars, source } = derive(real, 'renko', 1, 2)!
  // Bricks: 10-11 (candle 0), 11-12 and 12-13 (candle 2), 12-11 (candle 5).
  assert.deepEqual(source, [0, 2, 2, 6])
  const line = { bars: true, overlay: false, x1: 1, y1: 0, x2: 8, y2: 0, extend: 'none', color: null, style: 'solid', width: 1 }
  const out = resample({
    start: real.time(1), lines: [line],
    plots: [{ kind: 'line', values: [1, 2, 3, 4, 5, 6], title: '', offset: 0, pane: true, priceScale: false, legend: false, overlay: false, bridged: false, color: '', colors: null, width: 1, dash: 'solid', base: 0 }],
  }, 1, real, bars, source!)
  assert.deepEqual((out.plots![0] as { values: unknown }).values, [NaN, 2, 2, 6])
  assert.deepEqual([out.lines![0]!.x1, out.lines![0]!.x2], [1, 6])
})

test('drawings: every kind can be drawn, saved, hidden and held in place', () => {
  const bars = new BarStore()
  bars.merge(Array.from({ length: 300 }, (_, i) => bar(i * hour + 3600)))
  const view = new TimeView(bars, { symbol: 'X', timeframe: 'H1', digits: 2 })
  view.width = 1000
  const area = new Area(null, 1)
  Object.assign(area, { height: 400, min: 0, max: 400 })
  let saves = 0
  const store = new DrawingStore(undefined, () => void saves++)
  const tools = new Tools(store)
  const layer = new DrawingLayer(tools, { repaint() {}, round: (p) => Number(p.toFixed(2)) })
  layer.setSymbol('X')
  const at = (x: number, y: number) => ({ x, y, area })
  const click = (x: number, y: number) => layer.grip(at(x, y), view)!.end!(false)
  const way = (i: number): [number, number] => [200 + i * 70, i % 2 ? 100 : 300]
  for (const kind of kinds) {
    tools.set({ kind })
    if (kind === 'brush') {
      const grip = layer.grip(at(200, 300), view)!
      for (let x = 201; x < 300; x++) grip.move!(at(x, 300 - x / 3))
      grip.end!(true)
    } else if (kind === 'path') {
      for (const i of [0, 1, 2, 2]) click(...way(i))
    } else for (let i = 0; i < pointsOf[kind]; i++) click(...way(i))
    const d = store.of('X').at(-1)!
    assert.equal(d.kind, kind)
    assert.equal(tools.kind, null, kind)
    if (kind === 'path') assert.equal(d.points.length, 3)
    if (kind === 'brush') assert.ok(d.points.length > 20 && new Set(d.points.map((p) => p.time)).size > 20, 'finer than candles')
  }
  assert.equal(saves, kinds.length)
  assert.deepEqual(readDrawings(JSON.parse(JSON.stringify(store))).get('X'), [...store.of('X')])

  const line = store.of('X').filter((d) => d.kind === 'trend').map((d) => ({ ...d, id: 'only' }))
  store.commit('X', line)
  const middle = at(235, 200)
  const cursor = () => layer.grip(middle, view)?.cursor
  tools.set({ selected: null })
  assert.equal(cursor(), 'move')
  tools.set({ frozen: true })
  assert.equal(cursor(), 'pointer')
  tools.set({ frozen: false, hidden: true })
  assert.equal(cursor(), undefined)
  tools.set({ hidden: false })
  store.change('X', 'only', { hidden: true })
  assert.equal(cursor(), undefined)
  store.undo()
  assert.equal(cursor(), 'move')
})
