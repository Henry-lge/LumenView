import assert from 'node:assert/strict'
import { test } from 'node:test'
import { type Hours, usualHours } from '../analysis/hours'
import { type Deal, groupsOf, sessionAt, toUtc, tradesOf, tradesOfClosed } from './trades'

const at = (text: string) => Date.parse(`${text}Z`)
const deal = (part: Partial<Deal>): Deal => ({
  ticket: '1', position: '7', symbol: 'EURUSD', side: 'buy', entry: 'in', volume: 0.1, price: 1.1, profit: 0, commission: 0, swap: 0, time: at('2026-07-01T10:00'), comment: null, ...part,
})

test('parts of one position are one trade, with all costs', () => {
  const [x, ...rest] = tradesOf([
    deal({ side: 'sell', entry: 'out', volume: 0.06, price: 1.12, profit: 120, swap: -1, time: at('2026-07-02T10:00') }),
    deal({ commission: -3 }),
    deal({ side: 'sell', entry: 'out', volume: 0.04, price: 1.11, profit: 40, commission: -1, time: at('2026-07-01T12:00') }),
    deal({ position: '8' }),
  ], new Set(['8']))
  assert.equal(rest.length, 0, 'nothing of position 8 was closed yet')
  assert.equal(x!.side, 'buy')
  assert.ok(Math.abs(x!.profit - 155) < 1e-9 && Math.abs(x!.costs + 5) < 1e-9)
  assert.ok(Math.abs(x!.closePrice - 1.116) < 1e-9)
  assert.equal(x!.closeTime, at('2026-07-02T10:00'))
  assert.deepEqual(x!.fills.map((f) => f.exit), [false, true, true])
})

test('a trade that began before the period keeps its direction, but no made-up opening', () => {
  const [x] = tradesOf([deal({ side: 'buy', entry: 'out', volume: 0.05, price: 1.2, profit: 5 })])
  assert.equal(x!.side, 'sell')
  assert.equal(x!.openTime, null)
  assert.equal(x!.openPrice, null)
  assert.equal(groupsOf([x!], 'session', (t) => t)[0]!.key, 'unknown')
})

test('an open rest is told', () => assert.equal(tradesOf([deal({}), deal({ entry: 'out', volume: 0.05 })], new Set(['7']))[0]!.open, true))

test('closed parts of the paper account become one trade', () => {
  const part = { ticket: 'P1', symbol: 'EURUSD', side: 'sell' as const, volume: 0.1, openTime: 100, openPrice: 1.2, closeTime: 200, closePrice: 1.1, why: 'tp' as const, profit: 10 }
  const [x, ...rest] = tradesOfClosed([part, { ...part, closeTime: 300, profit: -4 }])
  assert.equal(rest.length, 0)
  assert.deepEqual([x!.volume, x!.profit, x!.openTime, x!.closeTime, x!.fills.length], [0.2, 6, 100_000, 300_000, 3])
})

test('sessions follow the clocks of London and New York', () => {
  const of = (text: string) => sessionAt(at(text))
  assert.deepEqual(['2026-07-01T03:00', '2026-07-01T07:00', '2026-07-01T12:00', '2026-07-01T17:00', '2026-07-01T22:00'].map(of), ['asia', 'london', 'overlap', 'newYork', 'none'])
  assert.deepEqual(['2026-01-14T07:00', '2026-01-14T08:00', '2026-01-14T12:30', '2026-01-14T13:00', '2026-01-14T21:30'].map(of), ['asia', 'london', 'london', 'overlap', 'newYork'])
})

test('sessions with hours of the user, also over midnight', () => {
  const span = (from: number, to: number) => ({ from: from * 60, to: to * 60 })
  const of = (hours: Partial<Hours>, ...times: string[]) => times.map((time) => sessionAt(at(`2026-01-14T${time}`), { ...usualHours, ...hours }))
  // The same cases as in crates/analysis/src/clock.rs.
  assert.deepEqual(of({ newYork: span(22, 6) }, '02:00', '03:00', '07:00', '08:00', '10:00', '11:00', '16:00', '17:00'), ['asia', 'newYork', 'newYork', 'overlap', 'overlap', 'london', 'london', 'none'])
  assert.deepEqual(of({ asia: { from: 23 * 60, to: null } }, '03:00', '07:00', '08:00', '22:00', '23:00'), ['asia', 'asia', 'london', 'none', 'asia'])
  assert.deepEqual(of({ asia: span(1, 5) }, '00:00', '01:00', '04:59', '05:00'), ['none', 'asia', 'asia', 'none'])
  assert.equal(sessionAt(at('2026-07-19T23:00'), { ...usualHours, london: span(0, 9) }), 'london', 'midnight in London')
})

test('a server that follows New York was an hour nearer to UTC in winter', () => {
  const [summer, hour] = [at('2026-07-01T12:00'), 3_600_000]
  assert.equal(toUtc(at('2026-01-14T15:00'), 3 * hour, summer), at('2026-01-14T13:00'))
  assert.equal(toUtc(at('2026-06-14T15:00'), 3 * hour, summer), at('2026-06-14T12:00'))
  assert.equal(toUtc(at('2026-06-14T15:00'), 2 * hour, at('2026-01-14T12:00')), at('2026-06-14T12:00'))
  assert.equal(toUtc(at('2026-01-14T15:00'), 0, summer), at('2026-01-14T15:00'), 'one on UTC never changes')
})

test('weekdays begin with Monday, symbols with the best one', () => {
  const one = (symbol: string, time: string, profit: number) => tradesOf([deal({ symbol, time: at(time) }), deal({ symbol, entry: 'out', profit, time: at(time) + 1 })])[0]!
  const list = [one('A', '2026-07-05T23:00', 1), one('B', '2026-07-01T10:00', 9), one('A', '2026-06-29T10:00', 2)]
  assert.deepEqual(groupsOf(list, 'weekday', (t) => t).map((g) => g.key), ['1', '3', '0'])
  assert.deepEqual(groupsOf(list, 'symbol', (t) => t).map((g) => g.key), ['B', 'A'])
})
