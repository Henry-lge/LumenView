// Runs the built engine (npm run pine) and compares it with values computed
// here from the formulas in the Pine reference, not with its own code.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { PineHost } from './host'
import { library } from './library'
import type { CandlePlot, LinePlot, Outcome, PackedBars, Result, SeriesKey, ShapePlot, Value } from './protocol'

const module = new WebAssembly.Module(readFileSync('src/pine/generated/pine.wasm'))
const host = new PineHost(module)

interface Candle { time: number; open: number; high: number; low: number; close: number; volume: number }
const hour = 3_600_000
/** Repeatable random candles from Monday, 2 March 2026 on, normally without the weekends. */
function candles(count: number, step = hour, weekends = false): Candle[] {
  let seed = 42
  const random = () => (seed = (seed * 1103515245 + 12345) % 2 ** 31) / 2 ** 31
  const out: Candle[] = []
  let close = 1.1
  for (let time = Date.UTC(2026, 2, 2); out.length < count; time += step) {
    if (!weekends && [0, 6].includes(new Date(time).getUTCDay())) continue
    const open = close
    close = open + (random() - 0.5) * 0.004
    out.push({ time, open, close, high: Math.max(open, close) + random() * 0.001, low: Math.min(open, close) - random() * 0.001,
      volume: 1 + Math.floor(random() * 900) })
  }
  return out
}
const pack = (bars: Candle[]): PackedBars =>
  Float64Array.from(bars.flatMap((b) => [b.time, b.open, b.high, b.low, b.close, b.volume]))

function run(source: string, bars: Candle[], more: { inputs?: Record<string, Value>; properties?: Record<string, Value>; timeframe?: string; now?: number
  series?: { key: SeriesKey; bars: Candle[] }[] } = {}): Outcome {
  return host.answer({
    kind: 'run', source, inputs: more.inputs ?? {}, properties: more.properties ?? {}, now: more.now ?? 0, bars: pack(bars),
    market: { symbol: 'EURUSD', description: 'Euro vs US Dollar', mintick: 0.00001, timeframe: more.timeframe ?? '60' },
    series: (more.series ?? []).map((s) => ({ key: s.key, bars: pack(s.bars) })),
  })
}
function result(...args: Parameters<typeof run>): Result {
  const outcome = run(...args)
  assert.equal(outcome.kind, 'result', JSON.stringify(outcome).slice(0, 300))
  return (outcome as Outcome & { kind: 'result' }).result
}
const v6 = (body: string, head = 'indicator("t")') => `//@version=6\n${head}\n${body}\n`
const values = (r: Result, i = 0) => (r.plots[i] as LinePlot).values
const builtin = (id: string) => library.find((s) => s.id === `builtin:${id}`)!.source

function same(got: (number | null)[], want: (number | null)[], what: string) {
  assert.equal(got.length, want.length, what)
  want.forEach((w, i) => {
    const g = got[i]!
    if (w === null || g === null) assert.equal(g, w, `${what}, bar ${i}`)
    else assert.ok(Math.abs(g - w) <= 1e-9 * Math.max(1, Math.abs(w)), `${what}, bar ${i}: ${g} instead of ${w}`)
  })
}

// The formulas. `null` is Pine's `na`.
type Series = (number | null)[]
const windows = (x: Series, n: number, f: (w: number[]) => number): Series => x.map((_, i) => {
  const w = x.slice(Math.max(0, i - n + 1), i + 1)
  return w.length < n || w.includes(null) ? null : f(w as number[])
})
const mean = (w: number[]) => w.reduce((a, b) => a + b, 0) / w.length
const sma = (x: Series, n: number) => windows(x, n, mean)
/** Starts with the plain average of the first n values. */
function smoothed(x: Series, n: number, alpha: number): Series {
  const start = sma(x, n)
  let last: number | null = null
  return x.map((v, i) => (last = last === null ? start[i]! : alpha * v! + (1 - alpha) * last))
}
const ema = (x: Series, n: number) => smoothed(x, n, 2 / (n + 1))
const rma = (x: Series, n: number) => smoothed(x, n, 1 / n)
const zip = (a: Series, b: Series, f: (a: number, b: number) => number): Series =>
  a.map((v, i) => (v === null || b[i] === null ? null : f(v, b[i]!)))
const trueRange = (b: Candle[]): Series => b.map((x, i) => (i === 0 ? x.high - x.low
  : Math.max(x.high - x.low, Math.abs(x.high - b[i - 1]!.close), Math.abs(x.low - b[i - 1]!.close))))
const change = (x: number[]): Series => x.map((v, i) => (i === 0 ? null : v - x[i - 1]!))
function rsi(x: number[], n: number): Series {
  const d = change(x)
  const up = rma(d.map((v) => (v === null ? null : Math.max(v, 0))), n)
  const down = rma(d.map((v) => (v === null ? null : Math.max(-v, 0))), n)
  return zip(up, down, (u, w) => (w === 0 ? 100 : 100 - 100 / (1 + u / w)))
}

const bars = candles(400)
const close = bars.map((b) => b.close)

test('the module can reach nothing outside', () => assert.deepEqual(WebAssembly.Module.imports(module), []))

test('SMA, EMA and ATR', () => {
  same(values(result(builtin('sma'), bars)), sma(close, 20), 'SMA')
  same(values(result(builtin('ema'), bars)), ema(close, 20), 'EMA')
  same(values(result(builtin('atr'), bars)), rma(trueRange(bars), 14), 'ATR')
})

test('RSI, also against a published example', () => {
  same(values(result(builtin('rsi'), bars)), rsi(close, 14), 'RSI')
  // StockCharts' ChartSchool, with its closes rounded to cents.
  const known = [44.34, 44.09, 44.15, 43.61, 44.33, 44.83, 45.1, 45.42, 45.84, 46.08, 45.89, 46.03, 45.61, 46.28, 46.28, 46.0, 46.03,
    46.41, 46.22, 45.64]
  const example = candles(known.length).map((b, i) => ({ ...b, close: known[i]! }))
  const got = values(result(builtin('rsi'), example)).slice(14)
  ;[70.53, 66.32, 66.55, 69.41, 66.36, 57.97].forEach((w, i) => assert.ok(Math.abs(got[i]! - w) < 0.1, `${got[i]} instead of ${w}`))
})

test('Bollinger bands', () => {
  const r = result(builtin('bb'), bars)
  const deviation = windows(close, 20, (w) => Math.sqrt(mean(w.map((x) => (x - mean(w)) ** 2))))
  const middle = sma(close, 20)
  same(values(r, 0), middle, 'middle')
  same(values(r, 1), zip(middle, deviation, (m, d) => m + 2 * d), 'upper')
  same(values(r, 2), zip(middle, deviation, (m, d) => m - 2 * d), 'lower')
  assert.deepEqual([r.fills.length, r.fills[0]!.from, r.fills[0]!.to], [1, 1, 2])
})

test('MACD', () => {
  const r = result(builtin('macd'), bars)
  const line = zip(ema(close, 12), ema(close, 26), (a, b) => a - b)
  const from = line.findIndex((x) => x !== null)
  const signal = [...line.slice(0, from), ...ema(line.slice(from), 9)]
  same(values(r, 1), line, 'line')
  same(values(r, 2), signal, 'signal')
  same(values(r, 0), zip(line, signal, (a, b) => a - b), 'histogram')
})

test('Stochastic', () => {
  const low = windows(bars.map((b) => b.low), 14, (w) => Math.min(...w))
  const high = windows(bars.map((b) => b.high), 14, (w) => Math.max(...w))
  const k = sma(close.map((c, i) => (low[i] === null ? null : (100 * (c - low[i]!)) / (high[i]! - low[i]!))), 3)
  const r = result(builtin('stoch'), bars)
  same(values(r, 0), k, 'K')
  same(values(r, 1), sma(k, 3), 'D')
})

test('Supertrend', () => {
  const atr = rma(trueRange(bars), 10)
  let [upper, lower, line] = [NaN, NaN, NaN]
  const directions: number[] = []
  // As written in the Pine reference; NaN compares like `na`, as false.
  const lines = bars.map((b, i) => {
    const middle = (b.high + b.low) / 2
    const range = 3 * (atr[i] ?? NaN)
    const before = bars[i - 1]?.close ?? NaN
    const [oldUpper, oldLower] = [upper || 0, lower || 0]
    lower = middle - range > oldLower || before < oldLower ? middle - range : oldLower
    upper = middle + range < oldUpper || before > oldUpper ? middle + range : oldUpper
    const down = atr[i - 1] == null || (line === oldUpper ? b.close <= upper : b.close < lower)
    directions.push(down ? 1 : -1)
    return (line = down ? upper : lower)
  })
  const only = (sign: number) => lines.map((x, i) => (atr[i] !== null && directions[i] === sign ? x : null))
  const r = result(builtin('supertrend'), bars)
  same(values(r, 0), only(-1), 'up')
  same(values(r, 1), only(1), 'down')
  const turns = directions.flatMap((x, i) => (x < directions[i - 1]! ? [i] : []))
  assert.ok(turns.length > 1)
  assert.deepEqual((r.plots[2] as ShapePlot).marks.map((m) => m.bar), turns)
})

test('VWAP starts anew with each day of the server', () => {
  let day = 0
  let sum = 0
  let volume = 0
  const want = bars.map((b) => {
    const today = Math.floor(b.time / 86_400_000)
    if (today !== day) [day, sum, volume] = [today, 0, 0]
    sum += ((b.high + b.low + b.close) / 3) * b.volume
    volume += b.volume
    return sum / volume
  })
  same(values(result(builtin('vwap'), bars)), want, 'VWAP')
})

test('time, days and symbol are the server\'s', () => {
  const r = result(v6(`plot(hour)\nplot(dayofweek)\nplot(time)\nplot(timenow)\nplot(syminfo.mintick)
plot(timeframe.change("1D") ? 1 : 0)\nplot(session.ismarket ? 1 : 0)\nplot(syminfo.ticker == "EURUSD" ? 1 : 0)`), bars, { now: 1_772_600_000_000 })
  same(values(r, 0), bars.map((b) => new Date(b.time).getUTCHours()), 'hour')
  same(values(r, 1), bars.map((b) => new Date(b.time).getUTCDay() + 1), 'dayofweek')
  same(values(r, 2), bars.map((b) => b.time), 'time')
  assert.equal(values(r, 3).at(-1), 1_772_600_000_000)
  assert.equal(values(r, 4)[0], 0.00001)
  same(values(r, 5).slice(1), bars.slice(1).map((b) => (new Date(b.time).getUTCHours() === 0 ? 1 : 0)), 'new day')
  assert.ok(values(r, 6).every((x) => x === 1))
  assert.ok(values(r, 7).every((x) => x === 1))
})

test('only the last candle is still running', () => {
  const r = result(v6('plot(barstate.isconfirmed ? 1 : 0)\nplot(barstate.islast ? 1 : 0)\nplot(barstate.isrealtime ? 1 : 0)'), bars)
  const last = bars.map((_, i) => (i === bars.length - 1 ? 1 : 0))
  same(values(r, 0), last.map((x) => 1 - x), 'confirmed')
  same(values(r, 1), last, 'last')
  same(values(r, 2), last, 'realtime')
})

const daily = v6('plot(request.security(syminfo.tickerid, "1D", ta.sma(close, 3)[1], lookahead = barmerge.lookahead_on))')
for (const weekends of [false, true]) test(`a longer timeframe uses its candles from before the chart, weekends: ${weekends}`, () => {
  const bars = candles(400, hour, weekends)
  const asked = run(daily, bars)
  assert.deepEqual(asked, { kind: 'needs', series: [{ symbol: 'MT5:EURUSD', timeframe: '1D' }] })
  const before = [10, 20, 30, 40].map((c, i) => ({ time: Date.UTC(2026, 1, 24 + i), open: c, high: c, low: c, close: c, volume: 1 }))
  const days = [...new Set(bars.map((b) => Math.floor(b.time / 86_400_000)))].map((day) => {
    const own = bars.filter((b) => Math.floor(b.time / 86_400_000) === day)
    return { time: day * 86_400_000, open: own[0]!.open, high: Math.max(...own.map((b) => b.high)), low: Math.min(...own.map((b) => b.low)),
      close: own.at(-1)!.close, volume: 1 }
  })
  const all = [...before, ...days]
  const averages = sma(all.map((d) => d.close), 3)
  const got = values(result(daily, bars, { series: [{ key: { symbol: 'MT5:EURUSD', timeframe: '1D' }, bars: all }] }))
  const want = bars.map((b) => averages[all.findIndex((d) => d.time === Math.floor(b.time / 86_400_000) * 86_400_000) - 1]!)
  assert.equal(want[0], 30)
  same(got, want, 'daily average')
  const starts = values(result(v6('plot(timeframe.change("1D") ? 1 : 0)'), bars)).slice(1)
  same(starts, bars.slice(1).map((b) => (b.time % 86_400_000 === 0 ? 1 : 0)), 'new day')
})

test('another symbol is asked for by the name in the script', () => {
  const source = v6('plot(request.security("GBPUSD", timeframe.period, close))')
  const key = { symbol: 'GBPUSD', timeframe: '60' }
  assert.deepEqual(run(source, bars), { kind: 'needs', series: [key] })
  const other = bars.map((b) => ({ ...b, close: b.close * 2 }))
  same(values(result(source, bars, { series: [{ key, bars: other }] })), close.map((c) => c * 2), 'GBPUSD')
  assert.ok(values(result(source, bars, { series: [{ key, bars: [] }] })).every((x) => x === null))
})

test('inputs arrive', () => {
  const prepared = host.answer({ kind: 'prepare', source: builtin('bb'), market: null })
  assert.ok(prepared.kind === 'prepared')
  const [length, mult] = prepared.prepared.inputs
  assert.deepEqual([length!.type, length!.title, length!.defval, length!.min, length!.max], ['int', 'Länge', 20, 1, undefined])
  assert.deepEqual([mult!.type, mult!.defval, mult!.step], ['float', 2, 0.1])
  same(values(result(builtin('sma'), bars, { inputs: { [length!.key]: 5, unknown: 1 } })), sma(close, 5), 'SMA 5')
  const kinds = v6(`c = input.color(color.new(color.red, 50), "c")\ns = input.string("b", "s", options = ["a", "b"])
t = input.time(timestamp("2026-03-02 00:00"), "t")\nb = input.bool(true, "b")\ns2 = input.source(high, "src")
plot(b and s == "a" ? s2 : na, color = c)\nplot(t)`)
  const all = host.answer({ kind: 'prepare', source: kinds, market: null })
  assert.ok(all.kind === 'prepared', JSON.stringify(all))
  assert.deepEqual(all.prepared.inputs.map((i) => [i.type, i.defval]), [
    ['color', '#f2364580'], ['string', 'b'], ['time', Date.UTC(2026, 2, 2)], ['bool', true], ['source', 'high'],
  ])
  const keys = all.prepared.inputs.map((i) => i.key)
  const r = result(kinds, bars, { inputs: { [keys[0]!]: '#00ff00', [keys[1]!]: 'a', [keys[2]!]: 5000, [keys[4]!]: 'low' } })
  same(values(r), bars.map((b) => b.low), 'source')
  assert.equal((r.plots[0] as LinePlot).color, '#00ff00ff')
  assert.equal(values(r, 1)[0], 5000)
  const volume = result(kinds, bars, { inputs: { [keys[1]!]: 'a', [keys[4]!]: 'volume' } })
  same(values(volume), bars.map((b) => b.volume), 'volume')
})

test('colours, shapes, candles, fills and drawings', () => {
  const r = result(v6(`up = close > open
plot(close, "p", up ? color.green : na)
plotshape(up, "s", shape.triangleup, location.belowbar, color.green, text = "hi", textcolor = color.white)
plotshape(up ? 0.0 : na, "z", shape.circle, location.absolute)
plotshape(up, "bool", shape.circle, location.absolute)
plotchar(up, "c", "★")
plotcandle(open, high, low, close, "k", up ? color.green : color.red, wickcolor = color.gray)
bgcolor(up ? color.new(color.blue, 90) : na)
barcolor(up ? color.lime : na)
a = plot(high, display = display.none)
b = plot(low, "low", linewidth = 3, linestyle = plot.linestyle_dashed, offset = 2)
fill(a, b, high, low, color.red, color.blue)
fill(a, b, up ? color.red : na)
hline(1.1, "h", color.gray, hline.style_dotted, 2)
if barstate.islast
    label.new(bar_index, high, "L", color = color.red, tooltip = "tip")
    line.new(bar_index - 5, low, bar_index + 5, high, extend = extend.right, style = line.style_arrow_right)
    box.new(time[3], high, time, low, xloc = xloc.bar_time, text = "B")
    t = table.new(position.top_right, 2, 1)
    table.cell(t, 1, 0, "cell")
    polyline.new(array.from(chart.point.from_index(1, 1.0), chart.point.from_index(4, 2.0)))`, 'indicator("t", overlay = true)'), bars)
  const up = bars.flatMap((b, i) => (b.close > b.open ? [i] : []))
  const [p, s, z, , c, k] = r.plots as [LinePlot, ShapePlot, ShapePlot, ShapePlot, ShapePlot, CandlePlot]
  assert.deepEqual(p.colors!.at.flatMap((x, i) => (p.colors!.palette[x]!.endsWith('00') ? [] : [i])), up)
  assert.deepEqual(s.marks.map((m) => [m.bar, m.price]), up.map((i) => [i, bars[i]!.low]))
  assert.deepEqual([s.shape, s.location, s.text, s.marks[0]!.textColor], ['triangleup', 'belowbar', 'hi', '#ffffffff'])
  assert.deepEqual(z.marks.map((m) => [m.bar, m.price]), up.map((i) => [i, 0]))
  assert.deepEqual([c.shape, c.text], ['none', '★'])
  same(k.high, bars.map((b) => b.high), 'candle')
  assert.equal(k.wicks!.palette.length, 1)
  assert.deepEqual([r.backgrounds.length, r.barColors.length], [1, 1])
  assert.deepEqual(r.barColors[0]!.colors.at.flatMap((x, i) => (x < 0 ? [] : [i])), up)
  const [hidden, low] = r.plots.slice(-2) as LinePlot[]
  assert.deepEqual([hidden!.pane, hidden!.legend, low!.width, low!.dash, low!.offset], [false, false, 3, 'dashed', 2])
  assert.equal(r.fills.length, 2)
  same(r.fills[0]!.gradient!.top, bars.map((b) => b.high), 'gradient')
  assert.deepEqual(r.fills[1]!.colors!.at.flatMap((x, i) => (x < 0 ? [] : [i])), up)
  assert.deepEqual([r.levels[0]!.price, r.levels[0]!.dash, r.levels[0]!.width], [1.1, 'dotted', 2])
  assert.deepEqual([r.labels[0]!.x, r.labels[0]!.bars, r.labels[0]!.tooltip], [399, true, 'tip'])
  assert.deepEqual([r.lines[0]!.x1, r.lines[0]!.extend, r.lines[0]!.style], [394, 'right', 'arrow_right'])
  assert.deepEqual([r.boxes[0]!.left, r.boxes[0]!.bars], [bars[396]!.time, false])
  assert.deepEqual([r.tables[0]!.columns, r.tables[0]!.cells[1]!.text], [2, 'cell'])
  assert.deepEqual(r.polylines[0]!.points, [[1, 1], [4, 2]])
})

test('mistakes name their line', () => {
  const fault = (o: Outcome) => (o.kind === 'fault' ? o.fault.line : `${o.kind}, no fault`)
  assert.equal(fault(host.answer({ kind: 'prepare', source: v6('plot(clse)'), market: null })), 3)
  assert.equal(fault(run(v6('x = array.new<float>(2)\nplot(array.get(x, 5))'), bars)), 4)
})

test('greedy scripts end, and the next one still runs', () => {
  const loop = run(v6('x = 0\nwhile true\n    x += 1\nplot(x)'), bars)
  assert.ok(loop.kind === 'fault' && loop.fault.line === 5, JSON.stringify(loop))
  const nested = run(v6(`plot(${'('.repeat(20_000)}1${')'.repeat(20_000)})`), bars)
  assert.ok(nested.kind === 'fault' && nested.fault.line === 3, JSON.stringify(nested))
  const memory = `var a = array.new<matrix<float>>()\nfor i = 0 to 50\n    a.push(matrix.new<float>(300, 300, 1.0))\nplot(a.size())`
  assert.equal(run(v6(memory), bars).kind, 'crashed')
  same(values(result(builtin('sma'), bars)), sma(close, 20), 'SMA')
})

// Strategies. The last candle is still forming: nothing is decided on it.

const near = (got: number | null, want: number, what: string) =>
  assert.ok(got !== null && Math.abs(got - want) <= 1e-6 * Math.max(1, Math.abs(want)), `${what}: ${got} instead of ${want}`)
const testedOf = (r: Result) => r.tested!

/** Buys and sells at the next open when the averages cross, always holding one side. */
function crossing(bars: Candle[], fast: number, slow: number, capital: number, size: (equity: number, close: number) => number, fee: number) {
  const [a, b] = [fast, slow].map((n) => sma(bars.map((x) => x.close), n)) as [Series, Series]
  let [cash, position, entry, feeIn] = [capital, 0, 0, 0]
  const trades: { long: boolean; qty: number; from: number; to: number; profit: number }[] = []
  const equity: number[] = []
  let from = 0
  let order: { side: number; qty: number } | null = null
  bars.forEach((bar, i) => {
    if (order) {
      const { side, qty } = order
      if (position) {
        const fees = feeIn + Math.abs(position) * bar.open * fee
        const profit = position * (bar.open - entry) - fees
        trades.push({ long: position > 0, qty: Math.abs(position), from, to: bar.time, profit })
        cash += position * (bar.open - entry) - (fees - feeIn)
      }
      position = side * qty
      entry = bar.open
      from = bar.time
      feeIn = qty * bar.open * fee
      cash -= feeIn
      order = null
    }
    const worth = cash + position * (bar.close - entry)
    // As in Pine, the fee of an entry only counts once its trade is closed.
    equity.push(worth + (position ? feeIn : 0))
    const [a0, b0, a1, b1] = [a[i - 1], b[i - 1], a[i], b[i]]
    if (i === bars.length - 1 || a0 == null || b0 == null || a1 == null || b1 == null) return
    if (a1 > b1 && a0 <= b0 && position <= 0) order = { side: 1, qty: size(worth, bar.close) }
    if (a1 < b1 && a0 >= b0 && position >= 0) order = { side: -1, qty: size(worth, bar.close) }
  })
  return { trades, equity, cash, position, entry }
}

const cross = (head: string) => v6(`a = ta.sma(close, 5)
b = ta.sma(close, 12)
if ta.crossover(a, b)
    strategy.entry("Long", strategy.long)
if ta.crossunder(a, b)
    strategy.entry("Short", strategy.short)`, `strategy("t", ${head})`)

test('a crossing strategy trades as computed by hand', () => {
  const bars = candles(900)
  const got = testedOf(result(cross('initial_capital = 10000, default_qty_type = strategy.fixed, default_qty_value = 1000, commission_type = strategy.commission.percent, commission_value = 0.01'), bars))
  const want = crossing(bars, 5, 12, 10000, () => 1000, 0.0001)
  assert.ok(want.trades.length > 40)
  const closed = got.trades.filter((x) => x.exit)
  assert.deepEqual(closed.map((x) => [x.long, x.qty, x.entryTime, x.exit!.time]), want.trades.map((x) => [x.long, x.qty, x.from, x.to]))
  want.trades.forEach((x, i) => near(closed[i]!.profit, x.profit, `trade ${i}`))
  want.equity.forEach((x, i) => near(got.equity[i]!, x, `equity ${i}`))
  const { summary: s } = got
  const profits = want.trades.map((x) => x.profit)
  const sum = (x: number[]) => x.reduce((p, q) => p + q, 0)
  const [won, lost] = [profits.filter((x) => x > 0), profits.filter((x) => x < 0)]
  near(s.netProfit, sum(profits), 'net profit')
  near(s.grossProfit, sum(won), 'gross profit')
  near(Math.abs(s.grossLoss), -sum(lost), 'gross loss')
  near(s.profitFactor, sum(won) / -sum(lost), 'profit factor')
  near(s.winPct, (won.length / profits.length) * 100, 'winners')
  assert.deepEqual([s.trades, s.wins, s.losses, s.position], [profits.length, won.length, lost.length, want.position])
  assert.equal(got.fills.length, 2 * closed.length + 1)
})

test('orders sized in percent follow the account', () => {
  const bars = candles(600)
  const got = testedOf(result(cross('initial_capital = 10000, default_qty_type = strategy.percent_of_equity, default_qty_value = 50'), bars))
  const want = crossing(bars, 5, 12, 10000, (equity, close) => Math.floor(((equity * 0.5) / close) * 1e6 + 1e-6) / 1e6, 0)
  const closed = got.trades.filter((x) => x.exit)
  assert.equal(closed.length, want.trades.length)
  want.trades.forEach((x, i) => {
    near(closed[i]!.qty, x.qty, `quantity ${i}`)
    near(closed[i]!.profit, x.profit, `trade ${i}`)
  })
})

test('the user changes the properties of a strategy', () => {
  const bars = candles(400)
  const source = cross('initial_capital = 10000')
  const outcome = host.answer({ kind: 'prepare', source, market: null })
  assert.equal(outcome.kind, 'prepared')
  const { properties } = (outcome as Outcome & { kind: 'prepared' }).prepared
  assert.deepEqual([properties!.initial_capital, properties!.default_qty_type, properties!.default_qty_value], [10000, 'fixed', 1])
  const changes: Record<string, Value>[] = [{}, { initial_capital: 500, default_qty_value: 100 }]
  const [one, many] = changes.map((properties) => testedOf(result(source, bars, { properties })).summary)
  assert.equal(many!.initialCapital, 500)
  near(many!.netProfit, one!.netProfit * 100, 'profit')
})

test('stop and target close a position at their price, or at the open beyond it', () => {
  const at = Date.UTC(2026, 2, 2)
  const bar = (i: number, open: number, high: number, low: number, close: number): Candle => ({ time: at + i * hour, open, high, low, close, volume: 1 })
  const source = v6(`if bar_index == 1
    strategy.entry("L", strategy.long)
strategy.exit("X", "L", stop = 95, limit = 110)`, 'strategy("t", overlay = true)')
  const until = (...rest: Candle[]) => testedOf(result(source, [bar(0, 100, 101, 99, 100), bar(1, 100, 101, 99, 100), bar(2, 100, 102, 98, 101), ...rest, bar(9, 100, 100, 100, 100)])).trades[0]!.exit
  assert.equal(until(bar(3, 101, 112, 100, 111))!.price, 110)
  assert.equal(until(bar(3, 101, 102, 94, 96))!.price, 95)
  assert.equal(until(bar(3, 90, 92, 88, 91))!.price, 90)
  assert.equal(until(bar(3, 101, 102, 100, 101)), null)
})

test('the supplied strategies trade', () => {
  for (const id of ['cross', 'rsi-turn']) assert.ok(testedOf(result(builtin(id), candles(2000))).summary.trades > 5, id)
})

test('an indicator has no test', () => assert.equal(result(builtin('rsi'), candles(100)).tested, null))

test('alerts name their candle, and whether it is complete', () => {
  const bars = candles(200)
  const source = v6(`if bar_index >= 198
    alert("Kurs " + str.tostring(bar_index), alert.freq_once_per_bar)
alertcondition(bar_index == 198, "Titel", "{{ticker}} {{close}}")`)
  const alerts = result(source, bars).alerts
  assert.deepEqual(alerts.filter((a) => !a.condition).map((a) => [a.time, a.closed, a.line, a.message, a.freq]),
    [[bars[198]!.time, true, 4, 'Kurs 198', 'once_per_bar'], [bars[199]!.time, false, 4, 'Kurs 199', 'once_per_bar']])
  const [condition, ...more] = alerts.filter((a) => a.condition)
  assert.deepEqual([more.length, condition!.time, condition!.closed, condition!.title], [0, bars[198]!.time, true, 'Titel'])
  assert.match(condition!.message, /^EURUSD 1\.\d+$/)
})

test('the engine tells its names, and what a script holds at a candle', () => {
  const outcome = host.answer({ kind: 'names' })
  assert.ok(outcome.kind === 'names')
  assert.deepEqual(outcome.names.find((n) => n.name === 'ta.sma'), { name: 'ta.sma', params: ['source', 'length'] })
  assert.deepEqual(outcome.names.find((n) => n.name === 'close'), { name: 'close' })
  const bars = candles(300)
  const run = { kind: 'run' as const, source: v6('average = ta.sma(close, 5)\nplot(average)'), inputs: {}, properties: {}, now: 0, series: [], market: { symbol: 'X', description: '', mintick: 0.00001, timeframe: '60' } }
  const all = result(run.source, bars).plots[0] as LinePlot
  const inside = host.answer({ ...run, bars: pack(bars), inspect: bars[200]!.time })
  assert.ok(inside.kind === 'inspected')
  const [value] = inside.inspected.variables
  near(Number(value!.value), all.values[200]!, 'value')
  near(Number(value!.before), all.values[199]!, 'before')
})
