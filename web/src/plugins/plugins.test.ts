import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Chart, StudyContent } from '../chart/api'
import { barsOf, mostBars, PluginStudy, type Tools } from './run'
import { drawnLines } from './PluginCard'
import type { Manifest, Outcome, Work } from './types'

const bars = (length: number) => ({ length, time: (i: number) => i * 10, open: () => 1, high: () => 2, low: () => 0, close: (i: number) => i, volume: () => 5 }) as unknown as Chart['bars']
const manifest = (rights: Manifest['rights']): Manifest => ({ id: 'x', title: 'X', version: '1', author: '', about: '', license: '', overlay: true, card: false, draws: true, rights, inputs: [] })
const pause = () => new Promise((r) => setTimeout(r, 5))
const drawn = (value: number): Outcome => ({ kind: 'drawn', notes: 'n', drawn: { plots: [{ title: 'P', style: 'line', color: null, values: [value] }], levels: [] } })

function open(run: (work: Work, call: number) => Promise<Outcome>, rights: Manifest['rights'] = ['candles']) {
  const listeners: Record<string, (x: never) => void> = {}
  const seen = { contents: [] as StudyContent[], status: [] as string[], work: [] as Work[], removed: false }
  const chart = {
    market: { symbol: 'EURUSD', timeframe: 'H1', digits: 5 }, bars: bars(3),
    on: (event: string, f: (x: never) => void) => { listeners[event] = f; return () => { delete listeners[event] } },
    addStudy: () => ({ id: 'x', draw: (c: StudyContent) => seen.contents.push(c), setStatus: (s: { kind: string; message?: string }) => seen.status.push(s.message ?? s.kind), setTitle() {}, setVisible() {}, remove: () => { seen.removed = true } }),
  }
  const tools: Tools = { run: (_, work) => run(work, seen.work.push(work)), explain: (err) => `why: ${(err as Error).message}`, trades: () => [{ profit: 1 }] }
  const study = new PluginStudy('x', manifest(rights), { length: 2 }, chart as unknown as Chart, tools)
  const say = (event: string, what?: string) => listeners[event]?.(what as never)
  return { study, seen, say, chart, listeners }
}

test('only the newest candles are sent, in lists of the same length', () => {
  const b = barsOf(bars(mostBars + 7))
  assert.deepEqual([b.time.length, b.volume.length, b.time[0], b.close.at(-1)], [mostBars, mostBars, 70, mostBars + 6])
})

test('it draws what comes back, from the first candle on', async () => {
  const { seen, study, listeners } = open(async () => drawn(1))
  await pause()
  assert.deepEqual([seen.contents[0]!.start, seen.contents[0]!.plots![0]!.title, seen.status.at(-1)], [0, 'P', 'ready'])
  assert.deepEqual([seen.work[0]!.inputs, seen.work[0]!.trades], [{ length: 2 }, []])
  study.stop()
  assert.deepEqual([seen.removed, Object.keys(listeners)], [true, []])
})

test('an answer for another market is not drawn', async () => {
  let finish = (_: Outcome) => {}
  const { seen, say, study } = open((_, call) => (call === 1 ? new Promise((r) => void (finish = r)) : Promise.resolve(drawn(2))))
  await pause()
  say('market')
  finish(drawn(1))
  await pause()
  await pause()
  assert.deepEqual(seen.contents.map((c) => (c.plots![0] as { values: unknown }).values), [[2]])
  study.stop()
})

test('after a failure it waits for another candle', async () => {
  const { seen, say, chart, study } = open(async (_, call) => { if (call === 1) throw new Error('slow'); return { kind: 'failed', message: 'bad', line: 3, notes: '' } }, ['candles', 'trades'])
  await pause()
  assert.equal(seen.status.at(-1), 'why: slow')
  assert.equal(seen.work[0]!.trades.length, 1)
  say('bars', 'live')
  await pause()
  assert.equal(seen.work.length, 1)
  chart.bars = bars(4)
  say('bars', 'loaded')
  await pause()
  assert.equal(seen.status.at(-1), '3: bad')
  study.stop()
})

test('a plugin with only a card draws nothing in the chart, and its card is about one market', async () => {
  const cards: (string | null)[] = []
  const listeners: Record<string, (x: never) => void> = {}
  const chart = {
    market: { symbol: 'EURUSD', timeframe: 'H1', digits: 5 }, bars: bars(3), on: (event: string, f: (x: never) => void) => { listeners[event] = f; return () => {} },
    addStudy: () => assert.fail('it wanted into the chart'),
  } as unknown as Chart
  const answer: Outcome = { kind: 'drawn', notes: '', drawn: { plots: [], levels: [], card: { says: 'Ruhig', rows: [], lines: [] } } }
  const study = new PluginStudy('x', { ...manifest(['candles']), card: true, draws: false }, {}, chart, { run: async () => answer, explain: String, trades: () => [], onCard: (c) => cards.push(c && c.says) })
  await pause()
  assert.deepEqual(cards, ['Ruhig'])
  listeners.market!(undefined as never)
  assert.equal(cards.at(-1), null)
  study.stop()
})

test('lines of a card share a scale, and gaps stay gaps', () => {
  const [a, b] = drawnLines([{ title: 'a', values: [0, null, 10], color: null }, { title: 'b', values: [5, 5], color: null }])
  assert.deepEqual([a, b], ['M0.0 68.0M328.0 4.0', 'M0.0 36.0L328.0 36.0'])
  assert.deepEqual(drawnLines([{ title: 'a', values: [null, null], color: null }]), [''])
})
