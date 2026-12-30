import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Portfolio, Position } from '../core/trade'
import { foremost, isQuiet, readNotify, waysNow } from './settings'
import type { Trade } from '../journal/trades'
import { Cell } from '../live'
import { ahead, changesOf, closedBy, exitOf, known, LinkWatch, NewsWatch } from './sources'
import { aloudOf, sentenceOf, Voice } from './speech'

const at = (time: string) => new Date(`2026-12-30T${time}:00`)

test('nothing speaks before the user wants it, and nonsense is left out', () => {
  const plain = readNotify(undefined)
  assert.ok(Object.values(plain.ways).every((w) => w.show && !w.voice))
  assert.deepEqual([plain.ways.alarms.phone, plain.ways.orders.phone, plain.quiet.on], [true, false, false])
  const own = readNotify({ ways: { orders: { voice: true, sound: 'yes' }, x: 1 }, quiet: { on: true, from: '25:00', to: '06:30' }, speech: { rate: 900, volume: 20, style: 'long' }, muted: true })
  assert.deepEqual([own.ways.orders.voice, own.ways.orders.sound, own.quiet, own.speech.rate, own.speech.volume, own.speech.style, own.muted], [true, true, { on: true, from: '22:00', to: '06:30' }, 50, 20, 'short', true])
  assert.deepEqual(readNotify(own), own)
})

test('quiet times go over midnight, and orders come through', () => {
  const quiet = { on: true, from: '22:00', to: '07:00' }
  assert.deepEqual(['21:59', '22:00', '03:00', '06:59', '07:00'].map((x) => isQuiet(quiet, at(x))), [false, true, true, true, false])
  assert.deepEqual(['11:59', '12:00', '13:00'].map((x) => isQuiet({ on: true, from: '12:00', to: '13:00' }, at(x))), [false, true, false])
  const all = { ...readNotify(null), quiet }
  assert.equal(waysNow(all, {}, at('23:00')).show, false)
  assert.equal(waysNow(all, { about: 'orders' }, at('23:00')).show, true)
  assert.equal(waysNow(all, { by: { voice: true } }, at('12:00')).voice, true)
  assert.equal(waysNow({ ...all, muted: true }, { by: { voice: true } }, at('12:00')).voice, false)
})

test('a notice is read as a sentence', () => {
  const notice = { symbol: 'EURUSD', text: 'Sweep', detail: '1,06740 · Stärke 4', note: 'Nur mit Trend' }
  assert.deepEqual([sentenceOf(notice), sentenceOf(notice, 'price'), sentenceOf(notice, 'note')], ['EURUSD, Sweep', 'EURUSD, Sweep. 1,06740', 'EURUSD, Sweep. Nur mit Trend'])
  assert.equal(sentenceOf({ ...notice, spoken: 'unter dem Tief' }), 'EURUSD, unter dem Tief')
  assert.equal(sentenceOf({ symbol: 'NAS100', text: 'x'.repeat(500) }).length, 240)
  assert.equal(aloudOf('EURUSD, 1,06740', true), 'EUR USD, 1 Komma 0 6 7 4 0')
  assert.equal(aloudOf('EURUSD, 1,06740', false), 'EUR USD, 1,06740')
  assert.equal(aloudOf('Spread 1,6 Pips um 14:30', true), 'Spread 1,6 Pips um 14:30')
})

test('what comes together is told together, the most important first', async () => {
  assert.equal(foremost([]), null)
  assert.deepEqual(foremost([{ about: 'news' as const }, {}, { about: 'rules' as const }]), { first: { about: 'rules' }, more: 2 })
  const said: string[] = []
  const voice = new Voice(async (text) => {
    said.push(text)
    if (said.length === 1) voice.tell({ symbol: 'C', text: 'later' }, speech)
  }, 5)
  const speech = () => readNotify(null).speech
  voice.tell({ symbol: 'A', text: 'one' }, speech)
  voice.tell({ symbol: 'B', text: 'two', about: 'orders' }, speech)
  await new Promise((r) => setTimeout(r, 60))
  assert.deepEqual(said, ['B, two. Dazu eine weitere Meldung', 'C, later'])
})

const position = (ticket: string, part: Partial<Position> = {}): Position => ({
  ticket, symbol: 'EURUSD', side: 'buy', volume: 0.1, openPrice: 1.1, sl: null, tp: null, unknown: { sl: false, tp: false }, profit: 0, swap: 0, comment: null, unitValue: 1, ...part,
})
const list = (positions: Position[], part: Partial<Portfolio> = {}): Portfolio => ({ accountId: 'a', currency: 'EUR', balance: 0, credit: 0, kind: 'demo', blocked: null, positions, orders: [], unclear: [], checking: [], problem: null, ...part })

test('the account tells what opened and why it closed', () => {
  const price = () => 1.09
  const of = (before: Portfolio | null, now: Portfolio) => changesOf(before, now, price)
  assert.deepEqual(of(null, list([position('1')])), [], 'the first list is no news')
  assert.deepEqual(of(list([]), list([position('1')])).map((x) => x.is), ['filled'])
  const closed = (part: Partial<Position>) => of(list([position('1', part)]), list([])).map((x) => x.is === 'closed' && x.by)
  assert.deepEqual([closed({ sl: 1.0901 }), closed({ sl: 1.08, tp: 1.2 }), closed({ side: 'sell', tp: 1.0899 }), closed({ side: 'sell', sl: 1.08 })], [['stop'], [null], ['target'], ['stop']])
  assert.deepEqual(of(list([position('1')]), list([], { problem: 'timeout' })), [])
  assert.deepEqual(of(list([position('1')]), list([], { accountId: 'b' })), [])
})

test('the price of a closing is that of its deals', async () => {
  const fill = (exit: boolean, volume: number, price: number) => ({ time: 0, price, volume, exit, side: 'buy' as const, profit: null })
  const trade = (part: Partial<Trade>): Trade => ({ position: '1', symbol: 'A', side: 'buy', volume: 2, openTime: 0, openPrice: 1, closeTime: 0, closePrice: 1.05968, open: false, profit: 0, costs: 0, comment: null, fills: [fill(false, 2, 1), fill(true, 2, 1.05968)], ...part })
  assert.equal(exitOf([trade({})], '1'), 1.05968)
  assert.equal(exitOf([trade({ fills: [fill(false, 2, 1), fill(true, 1, 1.1)] })], '1'), null, 'the deal of the last part is missing')
  assert.deepEqual([exitOf(null, '1'), exitOf([trade({ open: true })], '1'), exitOf([trade({})], '2')], [null, null, null])

  // Half of it at a target, the rest at the stop loss where it was opened. The average would be neither.
  const inParts = trade({ volume: 0.02, openPrice: 1.1, closePrice: 1.1025, fills: [fill(false, 0.02, 1.1), fill(true, 0.01, 1.105), fill(true, 0.01, 1.1)] })
  const last = exitOf([inParts], '1')
  assert.equal(last, 1.1)
  assert.equal(closedBy(position('1', { sl: 1.1, tp: 1.11 }), last), 'stop')

  const cell = new Cell<Trade[] | null>(null)
  const read = () => exitOf(cell.value, '1')
  const later = known(cell, read, 1000)
  cell.set([])
  cell.set([trade({})])
  assert.equal(await later, 1.05968)
  assert.equal(await known(cell, read, 1000), 1.05968, 'known already')
  assert.equal(await known(new Cell(null), () => null, 5), null)
})

test('news is told once, shortly before', () => {
  const watch = new NewsWatch()
  const release = { at: 10 * ahead, title: 'CPI', currency: 'USD', impact: 'high' as const, forecast: null, previous: null }
  const next = (now: number, matters = true) => watch.next([release, { ...release, title: 'x', impact: 'low' }], () => matters, now).length
  assert.deepEqual([next(8 * ahead), next(9.5 * ahead, false), next(9.5 * ahead), next(9.6 * ahead), next(11 * ahead)], [0, 0, 1, 0, 0])
})

test('a short break of the connection is no news', async () => {
  const told: boolean[] = []
  const link = new LinkWatch((up) => told.push(up), 10)
  for (const phase of ['reconnecting', 'online', 'reconnecting', 'online']) link.next(phase)
  await new Promise((r) => setTimeout(r, 30))
  assert.deepEqual(told, [])
  link.next('reconnecting')
  await new Promise((r) => setTimeout(r, 30))
  link.next('online')
  link.next('loggedOut')
  link.next('reconnecting')
  await new Promise((r) => setTimeout(r, 30))
  assert.deepEqual(told, [false, true])
})
