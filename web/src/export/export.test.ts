import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { RecordedTick } from '../api'
import type { Dataset, Row, SetupTrade } from '../analysis/studies'
import { candleTable, datasetTable, fileOf, pages, periods, readTicks, setupTable, shownColumns, shownRows, tickTable } from './data'

const time = Date.UTC(2026, 11, 29, 16)
const row = (i: number, label: number | null = 1): Row => ({ time: time + i * 900_000, utc: time + i * 900_000 - 7_200_000, values: [0.0005, null], label, known: label === null ? null : time + (i + 1) * 900_000, weight: null, part: 'train' })

test('a file for programs: a point, UTC, and nothing where nothing is known', () => {
  const text = fileOf(datasetTable(['atr', 'vol_rel'], [row(0), row(1, null)]), 'csv', {})
  assert.deepEqual(text.split('\n'), [
    'time_utc,atr,vol_rel,label,label_known_utc,label_weight,part',
    '2026-12-29T14:00:00Z,0.0005,,1,2026-12-29T14:15:00Z,,train',
    '2026-12-29T14:15:00Z,0.0005,,,,,train', '',
  ])
  const json = JSON.parse(fileOf(datasetTable(['atr', 'vol_rel'], [{ ...row(0), utc: null }]), 'json', { symbol: 'EURUSD' }))
  assert.deepEqual([json.symbol, json.columns[0], json.rows[0].slice(0, 3)], ['EURUSD', 'time_server', ['2026-12-29T16:00:00', 0.0005, null]])
})

test('candles tell their zone', () => {
  const candle = { time, open: 1, high: 2, low: 0.5, close: 1.5, tickVolume: 7, closed: true }
  assert.deepEqual(candleTable([candle], (t) => t - 7_200_000).rows[0], ['2026-12-29T14:00:00Z', 1, 2, 0.5, 1.5, 7])
  assert.equal(candleTable([candle], null).names[0], 'time_server')
})

test('a setup that still runs has no result, not 0', () => {
  const one: SetupTrade = { time, triggers: ['bos', 'gapRetest'], side: 'buy', entry: 1.1, stop: 1, target: 1.3, barrier: 'profit', decided: time + 900_000, result: 2, until: time }
  const { names, rows } = setupTable([{ ...one, time: time + 1_800_000, barrier: null, decided: null, result: null }, one], (t) => t - 7_200_000)
  assert.equal(names[0], 'time_utc')
  assert.deepEqual(rows[0], ['2026-12-29T14:00:00Z', 'bos gapRetest', 'buy', 1.1, 1, 1.3, 'profit', '2026-12-29T14:15:00Z', 2])
  assert.deepEqual(rows[1]!.slice(6), [null, null, null])
})

test('ticks come back in time, each one once', async () => {
  // Several share a second, and an answer has four at most.
  const all = [0, 0, 1, 2, 2, 2, 3, 4, 4, 5].map((s, i): RecordedTick => ({ time: s * 1000, at: i, bid: 1, ask: 1.1, last: null, volume: null, gap: i === 0 ? 'closed' : null }))
  const read = async (from: number, to: number) => {
    const inside = all.filter((t) => t.time >= from && t.time < to)
    return { ticks: inside.slice(-4), more: inside.length > 4, damaged: false }
  }
  const at = (list: RecordedTick[] | null) => list!.map((t) => t.at)
  assert.deepEqual(at(await readTicks(read, { from: 0, to: 9000 }, 100, () => true)), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9])
  assert.deepEqual(at(await readTicks(read, { from: 0, to: 9000 }, 5, () => true)), [5, 6, 7, 8, 9])
  assert.equal(await readTicks(read, { from: 0, to: 9000 }, 100, () => false), null)
  assert.deepEqual(tickTable(all.slice(0, 1), null).rows, [['1970-01-01T00:00:00', '1970-01-01T00:00:00.000Z', 1, 1.1, null, null, 'closed']])
})

test('all pages come together, and nothing if nobody waits any more', async () => {
  const read = (total: number) => async (start: number) => ({ rows: [0, 1].map((i) => row(start + i)).slice(0, total - start), total, start }) as Dataset
  const seen: number[] = []
  const all = await pages(read(5), (part) => seen.push(part) > 0)
  assert.deepEqual([all!.rows.length, all!.rows[4]!.time, seen], [5, row(4).time, [0.4, 0.8, 1]])
  assert.equal(await pages(read(5), () => false), null)
  assert.equal(await pages(async () => null, () => true), null)
  let total = 4
  await assert.rejects(pages(async (start) => read(total++)(start), () => true))
})

test('what the window begins with', () => {
  const all = periods(time)
  assert.equal(all[0]!.from, Date.UTC(2026, 0, 1))
  assert.equal(all[0]!.to, Date.UTC(2026, 11, 30) - 1)
  assert.deepEqual(shownColumns(['bias', 'bos', 'atr', 'x', 'y']), ['atr', 'bias', 'bos', 'x'])
  const rows = [row(0), row(1), row(2), row(3), row(4, null)]
  assert.deepEqual(shownRows(rows).map((r) => rows.indexOf(r)), [1, 2, 3, 4])
  assert.deepEqual(shownRows([]), [])
})
