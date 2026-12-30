import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bars } from '../chart/api'
import { begun, inputsFor, moved, ranges, readSpans, shiftOf, spansOf, usual, usualText, writeSpans, zoned } from './windows'
import { inputsOf, own, toShown, withShown } from './own'

const [minute, hour, day] = [60_000, 3_600_000, 86_400_000]
const at = (text: string) => Date.parse(`${text}Z`)
/** Candles of 15 minutes. The high of each is its number, so that a window tells where it looked. */
const bars = (from: number, count: number): Bars => ({
  length: count, time: (i: number) => from + i * 15 * minute, high: (i: number) => i, low: (i: number) => -i,
  find: (t: number) => Math.max(-1, Math.min(count - 1, Math.floor((t - from) / (15 * minute)))),
}) as unknown as Bars
// A broker that follows New York, 7 hours ahead.
const winter = zoned('America/New_York', 2 * 3600, at('2026-12-16T12:00'))

test('the text of the windows can be read again, and nonsense is left out', () => {
  assert.equal(writeSpans(readSpans(usualText)), usualText)
  assert.deepEqual(readSpans(''), usual)
  const own = readSpans('london 03:00-06:00 strip #AABBCC; Lunch time 12:00-13:00 box; bad 25:00-26:00 box; same 5:00-5:00 box; x')
  assert.deepEqual(own.slice(4), [{ name: 'Lunch time', from: 720, to: 780, draw: 'box' }])
  assert.deepEqual(own[1], { name: 'london', from: 180, to: 360, draw: 'strip', color: '#aabbcc' })
})

test('the three old switches still count', () => {
  const inputs = inputsOf(own('sessions', { london: false }))
  assert.deepEqual(spansOf(inputs).map((s) => s.draw), ['strip', 'off', 'box', 'off'])
  assert.deepEqual(inputsFor(spansOf(inputs)).london, false)
  // Turned on again they are drawn as usual.
  assert.equal(spansOf({ ...inputsFor(spansOf(inputs)), london: true })[1]!.draw, 'box')
  assert.equal(own('sessions', inputsFor(usual)).inputs, undefined, 'nothing differs from the standard')
  assert.deepEqual(own('sessions', { zone: 'Mars' }).inputs, undefined)
  assert.equal(toShown([own('sessions', inputsFor(usual.map((s) => ({ ...s, draw: 'off' }))))]).shown.sessions, false)
  assert.deepEqual(withShown([own('sessions')], { asia: false, sessions: false }), [])
})

test('windows lie on the hours of New York, on the clock of the server', () => {
  // From Monday 0:00 of the server to Wednesday 12:00.
  const list = ranges(bars(at('2026-12-14T00:00'), 4 * 60), usual, winter, true)
  const seen = list.map((r) => [r.span.name, new Date(r.from).toISOString().slice(5, 16), r.first, r.last, r.complete])
  assert.deepEqual(seen, [
    ['asia', '12-14T03:00', 12, 27, true], ['london', '12-14T09:00', 36, 47, true], ['newYork', '12-14T14:00', 56, 67, true],
    ['asia', '12-15T03:00', 108, 123, true], ['london', '12-15T09:00', 132, 143, true], ['newYork', '12-15T14:00', 152, 163, true],
    ['asia', '12-16T03:00', 204, 219, true], ['london', '12-16T09:00', 228, 239, false],
  ])
  assert.deepEqual([list[1]!.high, list[1]!.low], [47, -47])
})

test('what comes later changes no finished window', () => {
  const from = at('2026-12-14T00:00')
  const all = ranges(bars(from, 4 * 100), usual, winter, false)
  for (const count of [100, 200, 300]) {
    const cut = ranges(bars(from, count), usual, winter, false).filter((r) => r.complete)
    assert.deepEqual(cut, all.slice(0, cut.length))
  }
})

test('only the last three days, and a weekend is not one of them', () => {
  // Five days, a weekend of nothing, one more day.
  const times = [...Array(5 * 24).keys()].map((h) => at('2026-12-07T00:00') + h * hour).concat([...Array(24).keys()].map((h) => at('2026-12-14T00:00') + h * hour))
  const some = {
    length: times.length, time: (i: number) => times[i], high: () => 2, low: () => 1, find: (t: number) => times.findLastIndex((x) => x <= t),
  } as unknown as Bars
  const days = (recent: boolean) => [...new Set(ranges(some, usual, winter, recent).map((r) => new Date(r.from).getUTCDate()))]
  assert.deepEqual(days(true), [10, 11, 14])
  assert.deepEqual(days(false), [7, 8, 9, 10, 11, 14])
})

test('summer time of the zone and not a fixed distance', () => {
  // The broker follows New York: always 7 hours. London changes three weeks later.
  assert.deepEqual(shiftOf(winter, at('2026-12-16T14:00')), { minutes: 420, follows: true })
  assert.equal(shiftOf(zoned('UTC', 2 * 3600, at('2026-12-16T12:00')), at('2026-12-16T14:00')).follows, false)
  const london = zoned('Europe/London', 2 * 3600, at('2026-12-16T12:00'))
  const one = [{ name: 'x', from: 480, to: 540, draw: 'box' as const }]
  const begin = (day: string) => new Date(ranges(bars(at(`${day}T00:00`), 96), one, london, false)[0]!.from).toISOString().slice(11, 16)
  assert.deepEqual([begin('2026-03-04'), begin('2026-03-18'), begin('2026-04-08')], ['10:00', '11:00', '10:00'])
  assert.deepEqual(moved(one, 'Europe/London', 'America/New_York', at('2026-12-16T12:00')).map((s) => [s.from, s.to]), [[180, 240]])
})

test('a window is told once when it begins, and not at the weekend', () => {
  const tell = (from: string, to: string) => begun(usual, winter, at(from), at(to)).map((b) => b.span.name)
  assert.deepEqual(tell('2026-12-16T08:59', '2026-12-16T09:00'), ['london'])
  assert.deepEqual(tell('2026-12-16T09:00', '2026-12-16T09:01'), [])
  assert.deepEqual(tell('2026-12-19T08:59', '2026-12-19T09:01'), [], 'Saturday')
  assert.deepEqual(tell('2026-12-21T02:59', '2026-12-21T03:01'), ['asia'], 'Sunday evening there')
  assert.equal(day, 24 * hour)
})
