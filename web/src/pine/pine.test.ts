import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bars, Chart, ChartEvents, Study, StudyContent, StudyOptions } from '../chart/api'
import { highlight } from './highlight'
import { AlertWatch, type Fired } from './alerts'
import { PineClient, ScriptTimeout, type WorkerLike } from './client'
import { toContent } from './content'
import { barFields, type Job, type LinePlot, type Outcome, type Prepared, type Request, type Alert, type Result, type Tested, type Value } from './protocol'
import type { Terms } from './properties'
import { Session, testedBars, type Settings } from './session'
import { ownLibrary } from '../analysis/own'
import { cardIds } from '../analysis/views'
import { about, categories, groups, inCategory, inGroup, isLocked, strategies, supplied, tools } from './shelf'
import { library } from './library'
import { PineStore, readSaved, type Notice } from './store'

const script: Prepared = { title: 'T', shorttitle: '', overlay: true, precision: null, strategy: false, properties: null, inputs: [
  { key: 'len', title: 'Länge', type: 'int', defval: 3 },
] }
const nothing: Result = {
  plots: [], levels: [], fills: [], backgrounds: [], barColors: [], lines: [], boxes: [], labels: [],
  polylines: [], linefills: [], tables: [], warnings: [], tested: null, alerts: [], logs: [],
}
const line: LinePlot = { kind: 'line', title: 'a', offset: 0, pane: true, priceScale: true, legend: true, dataWindow: true, overlay: false,
  values: [1, null, 3], bridged: false, color: '#ffffffff', colors: null, width: 1, dash: 'solid', base: 0 }
const wait = (ms = 0) => new Promise((r) => setTimeout(r, ms))

/** Answers like the worker; `null` never answers. */
function fakes(answer: (job: Job) => Outcome | null) {
  const spawned: { terminated: boolean }[] = []
  const spawn = (): WorkerLike => {
    const worker: WorkerLike & { terminated: boolean } = {
      terminated: false, onmessage: null, onerror: null,
      terminate() { this.terminated = true },
      postMessage(message) {
        const { id, job } = message as Request
        const outcome = answer(job)
        if (outcome) setTimeout(() => worker.onmessage?.({ data: { id, outcome } } as MessageEvent))
      },
    }
    spawned.push(worker)
    return worker
  }
  return { spawn, spawned }
}

test('an endless script loses its worker and the next one runs', async () => {
  const { spawn, spawned } = fakes((job) => ('source' in job && job.source === 'loop' ? null : { kind: 'prepared', prepared: script }))
  const client = new PineClient(spawn, 20)
  const loop = assert.rejects(client.request({ kind: 'prepare', source: 'loop', market: null }), ScriptTimeout)
  const next = client.request({ kind: 'prepare', source: 'ok', market: null })
  await loop
  assert.equal((await next).kind, 'prepared')
  assert.deepEqual(spawned.map((w) => w.terminated), [true, false])
})

const hour = 3_600_000
const bars = (times: number[]): Bars => ({
  length: times.length, time: (i) => times[i]!, open: () => 1, high: () => 2, low: () => 0, close: () => 1, volume: () => 5,
  find: (time) => times.findLastIndex((x) => x <= time),
  packed: () => Float64Array.from(times.flatMap((x) => [x, 1, 2, 0, 1, 5])),
})

/** A chart that only remembers what it is told. */
function fakeChart(times: number[]) {
  const seen = { studies: [] as StudyOptions[], removed: 0, contents: [] as StudyContent[], statuses: [] as string[], loads: [] as unknown[][] }
  const listeners: { event: keyof ChartEvents; fn: (value: never) => void }[] = []
  const chart = {
    market: { symbol: 'EURUSD', timeframe: 'H1', digits: 5 } as Chart['market'],
    bars: bars(times), complete: false,
    on(event: keyof ChartEvents, fn: (value: never) => void) {
      const mine = { event, fn }
      listeners.push(mine)
      return () => void listeners.splice(listeners.indexOf(mine), 1)
    },
    async load(...args: Parameters<Chart['load']>) {
      seen.loads.push(args)
      return bars([-3 * hour, -2 * hour, -hour, 0, hour])
    },
    addStudy(options: StudyOptions): Study {
      seen.studies.push(options)
      return {
        id: options.id, draw: (c) => seen.contents.push(c), setStatus: (x) => seen.statuses.push(x.kind === 'error' ? x.message : x.kind),
        setTitle() {}, setVisible() {}, remove: () => void seen.removed++,
      }
    },
    addLine: () => ({ set() {}, remove() {} }),
  }
  const tell = (event: keyof ChartEvents) => listeners.filter((l) => l.event === event).forEach((l) => l.fn('live' as never))
  return { chart: chart as typeof chart & Chart, seen, tell, listeners }
}
const run = (jobs: (Job & { kind: 'run' })[], outcome: (job: Job & { kind: 'run' }) => Outcome, prepared = script) => (job: Job): Outcome => {
  if (job.kind === 'prepare') return job.source === 'bad' ? { kind: 'fault', fault: { line: 7, message: 'kaputt' } } : { kind: 'prepared', prepared }
  if (job.kind !== 'run') return { kind: 'names', names: [] }
  jobs.push(job)
  return outcome(job)
}
const done = (): Outcome => ({ kind: 'result', result: nothing })
function start(answer: (job: Job) => Outcome | null, times = [0, hour], part: Partial<Settings> = {}) {
  const fake = fakeChart(times)
  const errors: string[] = []
  const fired: Fired[][] = []
  const session = new Session('my-id', new PineClient(fakes(answer).spawn), Date.now, fake.chart,
    { source: 'x', inputs: {}, properties: {}, hidden: false, ...part },
    { prepared() {}, result() {}, error: (m) => errors.push(m), alerts: (f) => fired.push(f), settings() {}, visible() {}, removed() {} })
  return { session, errors, fired, ...fake }
}

test('a script waits for the candles', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const { chart, seen, tell } = start(run(jobs, done), [])
  await wait(20)
  assert.equal(jobs.length, 0)
  chart.bars = bars([0, hour])
  tell('bars')
  await wait(20)
  assert.deepEqual([jobs.length, seen.contents.length, seen.contents[0]!.start], [1, 1, 0])
  assert.deepEqual([seen.studies[0]!.id, seen.studies[0]!.area, jobs[0]!.market.timeframe, jobs[0]!.market.mintick], ['my-id', 'price', '60', 0.00001])
})

test('many ticks cause few runs, and none after the stop', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const { session, tell, listeners, seen } = start(run(jobs, done))
  await wait(20)
  for (let i = 0; i < 50; i++) tell('bars')
  await wait(400)
  assert.equal(jobs.length, 2)
  tell('bars')
  session.stop()
  await wait(400)
  assert.deepEqual([jobs.length, listeners.length, seen.removed], [2, 0, 1])
})

test('a hidden script does not compute', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const { session, tell } = start(run(jobs, done), undefined, { hidden: true })
  await wait(20)
  tell('bars')
  await wait(20)
  assert.equal(jobs.length, 0)
  session.update({ hidden: false })
  await wait(20)
  assert.equal(jobs.length, 1)
})

test('a script that hangs or crashes is not tried again until its inputs change', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const { session, errors, tell } = start(run(jobs, () => ({ kind: 'crashed', why: 'memory' })))
  await wait(20)
  tell('bars')
  await wait(300)
  assert.deepEqual([jobs.length, errors.length], [1, 1])
  session.update({ inputs: { len: 4 } })
  await wait(20)
  assert.deepEqual([jobs.length, jobs[1]!.inputs.len], [2, 4])
})

test('a result for another symbol is thrown away', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const { chart, seen, tell } = start(run(jobs, (job) => {
    if (jobs.length === 1) {
      chart.market = { ...chart.market, symbol: 'XAUUSD', digits: 2 }
      tell('market')
    }
    return { kind: 'result', result: { ...nothing, warnings: [job.market.symbol] } }
  }))
  await wait(50)
  assert.deepEqual([jobs.map((j) => j.market.symbol), seen.contents.length], [['EURUSD', 'XAUUSD'], 1])
})

test('other series are fetched and handed to the script', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const key = { symbol: 'MT5:EURUSD', timeframe: '1D' }
  const { seen } = start(run(jobs, (job) => (job.series.length ? done() : { kind: 'needs', series: [key] })))
  await wait(30)
  assert.deepEqual([seen.contents.length, seen.loads[0]!.slice(0, 2)], [1, ['EURUSD', 'D1']])
  assert.deepEqual([jobs[1]!.series[0]!.key, jobs[1]!.series[0]!.bars.length], [key, 5 * barFields])
})

test('a mistake names its line and leaves the last good script running', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const { session, errors, seen, tell } = start(run(jobs, done))
  await wait(20)
  session.update({ source: 'bad' })
  await wait(20)
  assert.deepEqual([errors, seen.statuses.at(-1)], [['Zeile 7: kaputt'], 'Zeile 7: kaputt'])
  tell('bars')
  await wait(300)
  assert.deepEqual([jobs.at(-1)!.source, seen.statuses.at(-1)], ['x', 'Zeile 7: kaputt'])
})

test('a mistake in the new source is not hidden by one of the old', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const { session, errors, tell } = start(run(jobs, () => ({ kind: 'fault', fault: { line: 2, message: 'alt' } })))
  await wait(20)
  session.update({ source: 'bad' })
  await wait(20)
  tell('bars')
  await wait(300)
  assert.deepEqual([jobs.length, errors], [2, ['Zeile 2: alt', 'Zeile 7: kaputt']])
})

const strategy: Prepared = { ...script, strategy: true, properties: {} }

test('a strategy is tested on older candles, but drawn from the first one of the chart', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const plot = { ...line, values: [1, 2, 3, 4, 5] }
  const { seen, tell } = start(run(jobs, () => ({ kind: 'result', result: { ...nothing, plots: [plot] } }), strategy))
  await wait(30)
  const times = Array.from({ length: jobs[0]!.bars.length / barFields }, (_, i) => jobs[0]!.bars[i * barFields]! / hour)
  assert.deepEqual(times, [-3, -2, -1, 0, 1])
  assert.ok((seen.loads[0]![2] as number) < -testedBars * hour)
  assert.deepEqual([seen.contents[0]!.start, (seen.contents[0]!.plots![0] as LinePlot).values], [0, [4, 5]])
  tell('bars')
  await wait(300)
  assert.deepEqual([jobs.length, seen.loads.length], [2, 1])
})

test('drawings keep their candle when older ones are cut off', () => {
  const placed = { bars: true, overlay: true }
  const segment = { x1: 4, y1: 1, x2: 1, y2: 1, extend: 'none', color: null, style: 'solid', width: 1 }
  const c = toContent({
    ...nothing, lines: [{ ...segment, ...placed }, { ...segment, ...placed, bars: false }],
    backgrounds: [{ colors: { palette: ['#fff'], at: [-1, 0, -1, 0] }, offset: 0, overlay: true }],
    plots: [{ ...line, kind: 'shape', shape: 'circle', location: 'price', text: '', size: 'small',
      marks: [2, 3].map((bar) => ({ bar, price: 1, color: null, textColor: null })) }],
  }, 0, 3)
  assert.deepEqual(c.lines!.map((l) => [l.x1, l.x2]), [[1, -2], [4, 1]])
  assert.deepEqual(c.backgrounds![0]!.colors.at, [0])
  assert.deepEqual(c.plots!.map((p) => p.kind === 'shape' && p.marks.map((m) => m.bar)), [[0]])
})

const alert = (time: number, part: Partial<Alert> = {}): Alert =>
  ({ time, closed: false, line: 3, condition: false, title: '', message: `m${time}`, freq: 'once_per_bar', ...part })
const tested = (fills: Tested['fills']) => ({ fills }) as Tested
/** The messages of each run, given the alerts it contains and its newest candle. */
function watch(...runs: [number, Alert[], Tested['fills']?][]) {
  const w = new AlertWatch()
  return runs.map(([newest, alerts, fills]) => w.next({ ...nothing, alerts, tested: fills ? tested(fills) : null }, newest).map((f) => f.fill?.label ?? f.message))
}

test('an alert comes once for its candle, and the past stays silent', () => {
  assert.deepEqual(watch([5, [alert(4), alert(5)]], [5, [alert(4), alert(5)]], [6, [alert(5, { closed: true }), alert(6)]], [6, [alert(6)]]), [[], [], ['m6'], []])
})
test('an alert that flickers within its candle comes once', () => {
  assert.deepEqual(watch([5, []], [5, [alert(5)]], [5, []], [5, [alert(5)]]), [[], ['m5'], [], []])
})
test('older history brings no old alerts', () => {
  assert.deepEqual(watch([5, []], [5, [alert(1, { closed: true }), alert(4, { closed: true })]]), [[], []])
})
test('conditions and once_per_bar_close wait until the candle is complete', () => {
  const c = { condition: true, title: 'c' }
  const late = { freq: 'once_per_bar_close', line: 9 }
  assert.deepEqual(watch([5, []], [5, [alert(5, c), alert(5, late)]], [6, [alert(5, { ...c, closed: true }), alert(5, { ...late, closed: true })]], [6, [alert(5, { ...c, closed: true })]]),
    [[], [], ['m5', 'm5'], []])
})
test('"all" comes on every run while its candle forms', () => {
  const all = { freq: 'all' }
  assert.deepEqual(watch([5, []], [5, [alert(5, all)]], [5, [alert(5, all)]], [6, [alert(5, { ...all, closed: true })]]), [[], ['m5'], ['m5'], []])
})
test('two alerts of one line in one candle both come', () => {
  assert.deepEqual(watch([5, []], [5, [alert(5), alert(5, { message: 'second' })]]), [[], ['m5', 'second']])
})
test('orders a strategy fills come once each', () => {
  const fill = (time: number, label: string) => ({ time, price: 1, qty: 1, label, exit: false })
  assert.deepEqual(watch([5, [], [fill(5, 'a')]], [6, [], [fill(5, 'a'), fill(6, 'b')]], [7, [], [fill(6, 'b')]]), [[], ['b'], []])
})

test('alerts only come when switched on, and a flood switches them off', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const rung: Notice[] = []
  const saved: unknown[] = []
  let count = 0
  const answer = run(jobs, () => ({ kind: 'result', result: { ...nothing, alerts: Array.from({ length: count }, (_, i) => alert(hour, { line: i })) } }))
  const store = new PineStore({ version: 1, scripts: [], active: [{ id: 'a', chart: 'c', script: 'builtin:rsi' }] }, ['c'], {
    client: new PineClient(fakes(answer).spawn), now: Date.now, save: async (x) => void saved.push(x),
    ring: (n) => rung.push(n), describe: (f) => f.message, tooMany: 'too many',
  })
  const { chart, tell } = fakeChart([0, hour])
  store.attach(chart, 'c')
  const next = async (n: number) => {
    count = n
    tell('bars')
    await wait(300)
  }
  await wait(20)
  await next(1)
  assert.equal(rung.length, 0)
  store.setAlerts('a', true)
  await next(2)
  assert.deepEqual(rung.map((n) => [n.symbol, n.text]), [['EURUSD', `m${hour}`]])
  await next(40)
  assert.deepEqual([rung.length, rung.at(-1)!.text, store.snapshot().active[0]!.alerts], [16, 'too many', false])
  store.attach(null, 'c')
})

test('each chart has its own scripts, and they come back when it opens again', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const saved: unknown[] = []
  const store = new PineStore(null, [], {
    client: new PineClient(fakes(run(jobs, done)).spawn), now: Date.now, save: async (x) => void saved.push(x), ring() {}, describe: () => '', tooMany: '',
  })
  const [one, two] = [fakeChart([0]), fakeChart([0])]
  store.attach(one.chart, 'one')
  store.attach(two.chart, 'two')
  store.add('builtin:rsi', 'one')
  store.add('builtin:macd', 'two')
  await wait(30)
  assert.deepEqual([one.seen.studies.length, two.seen.studies.length, one.seen.contents.length, two.seen.contents.length], [1, 1, 1, 1])
  store.attach(null, 'one')
  assert.deepEqual([one.seen.removed, two.seen.removed, one.listeners.length], [1, 0, 0])
  const again = fakeChart([0])
  store.attach(again.chart, 'one')
  await wait(30)
  assert.equal(again.seen.contents.length, 1)
  store.flush()
  assert.deepEqual(readSaved(saved[0], ['two']).active.map((a) => [a.chart, a.script]), [['two', 'builtin:macd']])
  store.attach(null, 'one')
  store.attach(null, 'two')
})

test('templates are stored, and forget scripts that are gone only when used', async () => {
  const saved: unknown[] = []
  const store = new PineStore(null, ['one'], { client: {} as never, now: () => 0, save: async (x) => void saved.push(x), ring: () => {}, describe: () => '', tooMany: '' })
  store.create('Meins')
  const own = store.snapshot().open!
  assert.equal(store.keepTemplate('leer', 'one'), null)
  store.add('builtin:rsi', 'one')
  store.add(own, 'one')
  store.configure(store.snapshot().active[0]!.id, { len: 7 }, {})
  const kept = store.keepTemplate('A', 'one')!
  store.delete(own)
  store.applyTemplate(kept.id, 'one')
  assert.deepEqual(store.snapshot().active.map((a) => [a.script, a.inputs]), [['builtin:rsi', { len: 7 }]])
  store.flush()
  await wait()
  const read = readSaved(JSON.parse(JSON.stringify(saved.at(-1))), ['one']).templates
  assert.deepEqual(read, [kept])
  assert.deepEqual(readSaved({ version: 1, templates: [3, { id: 'x', name: 'x' }, { id: 'y', name: 'y', items: [1] }] }, []).templates, [{ id: 'y', name: 'y', items: [] }])
})

test('stored settings are read with care', () => {
  assert.deepEqual(readSaved(null, []).active, [])
  assert.deepEqual(readSaved({ version: 2, scripts: [{ id: 'a', name: 'a', source: '' }] }, []).scripts, [])
  const active = [{ id: '1', chart: 'c', script: 'builtin:rsi' }, { id: '2', chart: 'c', script: 'gone' }, { id: '3', chart: 'gone', script: 'builtin:rsi' }, 3]
  assert.deepEqual(readSaved({ version: 1, scripts: [], active }, ['c']).active,
    [{ id: '1', chart: 'c', script: 'builtin:rsi', inputs: {}, properties: {}, visible: true, alerts: false }])
})

test('colours of code leave every character where it is', () => {
  const source = 'x = ta.sma(close, 14) // "no"\nif not na(x) and x > 1.5\n    label.new(bar_index, x, "a\\"b", color = #ff0000) // end\n"open'
  const pieces = highlight(source)
  assert.equal(pieces.map(([, text]) => text).join(''), source)
  const of = (kind: string) => pieces.filter(([k]) => k === kind).map(([, text]) => text)
  assert.deepEqual(of('call'), ['ta.sma', 'na', 'label.new'])
  assert.deepEqual(of('comment'), ['// "no"', '// end'])
  assert.deepEqual(of('string'), ['"a\\"b"', '#ff0000', '"open'])
  assert.deepEqual(of('number'), ['14', '1.5'])
  assert.deepEqual(of('word'), ['if', 'not', 'and'])
})

test('lots wait for the terms of the broker, and say so if they never come', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  let terms: Terms | null = null
  const make = (properties: Record<string, Value>) => {
    const fake = fakeChart([0, hour])
    const errors: string[] = []
    const session = new Session('s', new PineClient(fakes(run(jobs, done, { ...strategy, properties: { default_qty_type: 'fixed', default_qty_value: 1, margin_long: 100, margin_short: 100 } })).spawn), Date.now, fake.chart,
      { source: 'x', inputs: {}, properties, hidden: false },
      { prepared() {}, result() {}, error: (m) => errors.push(m), alerts() {}, settings() {}, visible() {}, removed() {} }, () => terms)
    return { session, errors }
  }
  const { session, errors } = make({ default_qty_type: 'lots', default_qty_value: 0.5, spread: 10 })
  await wait(50)
  assert.equal(jobs.length, 0)
  terms = { contractSize: 100_000, unitValue: 90_000, leverage: 30 }
  await wait(300)
  assert.equal(jobs.length, 1)
  assert.deepEqual([jobs[0]!.properties.default_qty_type, jobs[0]!.properties.default_qty_value, jobs[0]!.properties.margin_long], ['fixed', 50_000, 3.3333])
  assert.ok(Math.abs(Number(jobs[0]!.properties.spread) - 0.0001) < 1e-12)
  // The candles of the last run stay, for a search.
  assert.equal(session.last!().bars.length, 5 * barFields)
  assert.deepEqual(errors, [])
  session.stop()
})

test('a look inside uses the candles of the last run', async () => {
  const jobs: (Job & { kind: 'run' })[] = []
  const inside = { time: 0, variables: [{ name: 'a', line: 3, value: '1', before: null }], fault: null }
  const { session } = start(run(jobs, (job) => (job.inspect === undefined ? { kind: 'fault', fault: { line: 4, message: 'kaputt' } } : { kind: 'inspected', inspected: inside })))
  assert.equal(await session.inspect(null), null)
  await wait(30)
  // Most useful of all with a script that stops.
  assert.deepEqual(await session.inspect(null), inside)
  assert.deepEqual(await session.inspect(0), inside)
  assert.deepEqual(jobs.map((j) => [j.inspect, j.bars.length / barFields]), [[undefined, 2], [hour, 2], [0, 2]])
  session.stop()
})

test('the library has everything once, and says something about each', () => {
  const ids = supplied.map((x) => x.id)
  assert.equal(new Set(ids).size, ids.length)
  assert.deepEqual([...ids.filter((id) => !isLocked(id)), ...strategies.map((x) => x.id)].sort(), [...ownLibrary, ...library].map((x) => x.id).sort())
  for (const x of [...supplied, ...strategies]) assert.ok(isLocked(x.id) ? x.hint : about[x.id], x.id)
  assert.ok(categories.every((c) => inCategory(c).length > 0))
  assert.deepEqual(groups.flatMap((g) => inGroup(g).map((x) => x.id)).sort(), cardIds.map((c) => `card:${c}`).sort())
  assert.ok(tools.every((x) => x.name && x.hint))
})

test('favourites and the own indicators of a template are stored', async () => {
  const saved: unknown[] = []
  const store = new PineStore(null, ['one'], { client: {} as never, now: () => 0, save: async (x) => void saved.push(x), ring: () => {}, describe: () => '', tooMany: '' })
  store.mark('builtin:rsi', true)
  store.mark('card:setup', true)
  store.mark('builtin:rsi', false)
  store.keepTemplate('A', 'one', [{ id: 'volume', inputs: { height: 30 } }])
  store.flush()
  await wait()
  const read = readSaved(JSON.parse(JSON.stringify(saved.at(-1))), ['one'])
  assert.deepEqual(read.favorites, ['card:setup'])
  assert.deepEqual(read.templates[0]!.own, [{ id: 'volume', inputs: { height: 30 } }])
  assert.deepEqual(readSaved({ version: 1, favorites: ['a', 3, 'a'] }, []).favorites, ['a'])
  assert.equal(readSaved({ version: 1, templates: [{ id: 'y', name: 'y', items: [] }] }, []).templates[0]!.own, undefined)
})
