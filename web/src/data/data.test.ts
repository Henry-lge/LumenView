import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Recorded, Recording, RecordedTick } from '../api'
import { barsOf, DAY, DAYS } from './days'
import { csvOf } from './export'
import { isThere, symbolFor, symbolIn, tablesOf } from './files'
import { ofFiles, ofGauges, ofSource } from './standing'

const monday = Date.UTC(2026, 11, 28)

test('every day shows what there is of it', () => {
  const gap = (from: number, to: number) => ({ from, to, kind: { notRecorded: 'closed' as const } })
  const at = (h: number, day = 0) => monday + day * DAY + h * 3_600_000
  // The program was closed from Monday 18:00 to Wednesday 6:00.
  const days = [
    { day: monday, count: 9, first: at(0), last: at(18), gaps: [], damaged: false },
    { day: at(0, 2), count: 5, first: at(6, 2), last: at(12, 2), gaps: [gap(at(18), at(6, 2))], damaged: false },
  ]
  const bars = barsOf(days, monday - 10 * DAY, at(13, 2))
  assert.equal(bars.length, DAYS)
  assert.deepEqual(bars.slice(-3).map((b) => [b.kind, b.gaps]), [['ticks', [[0.75, 1]]], ['candles', []], ['ticks', [[0, 0.25]]]])
  assert.deepEqual(bars.slice(-5, -3).map((b) => b.kind), ['closed', 'closed'])
  assert.equal(bars.at(-20)!.kind, 'none')
})

const tick = (time: number): RecordedTick => ({ time, at: time, bid: 1.1, ask: 1.2, last: null, volume: null, gap: null })

test('an export has every tick once, also when it needs several answers', async () => {
  const all = [...Array(25)].map((_, i) => tick(monday + Math.floor(i / 2) * 1000)).concat(tick(monday + DAY))
  const read = async (_: string, from: number, to: number): Promise<Recording> => {
    const inside = all.filter((t) => t.time >= from && t.time < to)
    return { ticks: inside.slice(-7), more: inside.length > 7, damaged: false }
  }
  const lines = (await (await csvOf('EURUSD', monday, monday + 2 * DAY, read)).text()).trim().split('\n')
  assert.equal(lines[0], 'time,bid,ask,last,volume')
  assert.deepEqual(lines.slice(1), all.map((t) => `${new Date(t.time).toISOString().slice(0, 23).replace('T', ' ')},1.1,1.2,,`))
})

test('finds the symbol of a file', () => {
  assert.equal(symbolIn('DAT_ASCII_EURUSD_T_202610.csv'), 'EURUSD')
  assert.equal(symbolIn('ticks.csv'), null)
  assert.equal(symbolFor('EURUSD', ['GBPUSD', 'EURUSD.raw', 'EURUSD.a']), 'EURUSD.a')
  assert.equal(symbolFor(null, ['EURUSD']), null)
  const file = { ticks: 10, first: 0, last: 1, broken: 0, brokenLines: [], gaps: [], moreGaps: false, already: 9 }
  assert.deepEqual([isThere(file), isThere({ ...file, already: 10 }), isThere({ ...file, ticks: 0, already: 0 })], [false, true, false])
})

/** A zip file as programs write it, with one packed table and a text beside it. */
async function zipOf(files: [name: string, text: string][]): Promise<File> {
  const parts: Uint8Array<ArrayBuffer>[] = []
  const directory: Uint8Array<ArrayBuffer>[] = []
  let at = 0
  const head = (signature: number, fields: [size: 2 | 4, value: number][], name: Uint8Array) => {
    const out = new Uint8Array(4 + fields.reduce((n, [s]) => n + s, 0) + name.length)
    const v = new DataView(out.buffer)
    v.setUint32(0, signature, true)
    let p = 4
    for (const [s, value] of fields) {
      if (s === 2) v.setUint16(p, value, true)
      else v.setUint32(p, value, true)
      p += s
    }
    out.set(name, p)
    return out
  }
  for (const [name, text] of files) {
    const n = new TextEncoder().encode(name)
    const packed = new Uint8Array(await new Response(new Blob([text]).stream().pipeThrough(new CompressionStream('deflate-raw'))).arrayBuffer())
    const common: [2 | 4, number][] = [[2, 20], [2, 0], [2, 8], [4, 0], [4, 0], [4, packed.length], [4, text.length], [2, n.length], [2, 0]]
    const local = head(0x04034b50, common, n)
    directory.push(head(0x02014b50, [[2, 20], ...common, [2, 0], [2, 0], [2, 0], [4, 0], [4, at]], n))
    parts.push(local, packed)
    at += local.length + packed.length
  }
  const size = directory.reduce((s, d) => s + d.length, 0)
  const end = head(0x06054b50, [[2, 0], [2, 0], [2, files.length], [2, files.length], [4, size], [4, at], [2, 0]], new Uint8Array())
  return new File([...parts, ...directory, end], 'HISTDATA_COM_ASCII_EURUSD_T202610.zip')
}

test('reads tables out of zip files and names what it cannot read', async () => {
  const table = '20261001 000003660,1.30,1.31,0\n'.repeat(5000)
  const zip = await zipOf([['DAT_ASCII_EURUSD_T_202610.csv', table], ['DAT_ASCII_EURUSD_T_202610.txt', 'status report']])
  const { tables, refused } = await tablesOf([zip, new File(['x'], 'broken.zip'), new File([table], 'own.csv'), new File([''], 'a.png')])
  assert.deepEqual([tables.map((t) => t.name), refused], [['DAT_ASCII_EURUSD_T_202610.csv', 'own.csv'], ['broken.zip', 'a.png']])
  for (const t of tables) assert.equal(await new Response(t.stream()).text(), table)
})

test('a line about a source says what is known and nothing else', () => {
  const source = { id: 'cot', on: true, origin: '', page: '', read: monday, asOf: Date.UTC(2026, 11, 15), failure: null }
  const of = (part: object) => { const s = ofSource({ ...source, ...part }, 'wöchentlich', monday); return [s.text, s.dot] }
  assert.deepEqual(of({}), ['Stand 15.12., wöchentlich', 'on'])
  assert.deepEqual(of({ failure: 'unreachable' }), ['Stand 15.12., nicht erreichbar', 'bad'])
  assert.deepEqual(of({ asOf: Date.UTC(2025, 0, 7) }), ['Stand 07.01.2025, wöchentlich', 'on'])
  assert.deepEqual(of({ asOf: null, read: null }), ['wird geladen', ''])
  assert.deepEqual(of({ asOf: null }), ['noch keine Werte', ''])
  assert.deepEqual(of({ asOf: null, read: null, failure: 'refused' }), ['nimmt keine Anfragen an', 'bad'])
  assert.deepEqual(of({ on: false }), ['ausgeschaltet', ''])
  assert.deepEqual([undefined, null].map((s) => ofSource(s, '', monday).text), ['wird geladen', 'zurzeit keine Antwort'])

  const symbols = (vix: string | null, dxy: string | null) => ofGauges({ us10y: null, vix, dxy }).text
  assert.deepEqual([symbols('VIX', 'USDX'), symbols(null, 'USDX'), symbols(null, null)], ['VIX und USDX gewählt', 'nur USDX gewählt', 'kein Symbol gewählt'])

  const held = (source: string, symbol: string, ticks: Recorded['ticks']): Recorded => ({ source, symbol, ticks, own: false, recording: false, choice: null, bytes: 1, tickDays: 1, candles: null, timeframes: [] })
  const [june, november] = [Date.UTC(2026, 5, 1), Date.UTC(2026, 10, 30)]
  const own = held('server/1', 'GBPUSD', [june, november])
  assert.equal(ofFiles([own, held('import/histdata', 'EURUSD', [june, november])], monday).text, 'EURUSD, 01.06. bis 30.11.')
  assert.equal(ofFiles([held('import/histdata', 'EURUSD', [june, june]), held('import/histdata', 'GBPUSD', [Date.UTC(2025, 0, 1), november])], monday).text, '2 Symbole, 01.01.2025 bis 30.11.2026')
  assert.equal(ofFiles([own], monday).text, 'noch keine Dateien')
})
