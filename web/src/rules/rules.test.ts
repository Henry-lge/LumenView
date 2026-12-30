import assert from 'node:assert/strict'
import test from 'node:test'
import { curveOf, endOf } from './curve'
import { copyOf, draftOf, emptyDraft, readDraft, takeOver } from './form'
import { LockWatch } from './lock'
import type { Day, Profile, Status, Verdict } from './model'
import { beginOf, checkRows, dayOf, fitting, gainSays, mood, notCompared, readMoney, rowsOf, sentence } from './text'

const now = Date.UTC(2026, 11, 29, 15, 33)
const day = 86_400_000
const profile: Profile = {
  name: 'Challenge', startBalance: 10_000, since: now - 11 * day, reset: { minutes: 0, zone: 'broker' },
  daily: { limit: { value: 5, percent: true }, base: 'higher' }, max: { limit: { value: 10, percent: true }, follows: 'equity', stopsAtStart: false },
  target: { value: 8, percent: true }, tradingDays: 5, gainDays: { count: 3, gain: { value: 0.5, percent: true } }, bestDay: 40,
  lots: { perOrder: null, perSymbol: null, total: 5 }, openTrades: null, noHedging: true, news: null, weekend: null, own: [], warnAt: 80, lock: true, early: 0, unlock: 'nextDay',
}
const limit = { level: 'fine' as const, approximate: false }
const days: Day[] = [
  { begin: profile.since, balance: 10_062, result: 62, opened: 1, gained: true, floor: 9062 },
  { begin: now - day * 2, balance: 10_062, result: 0, opened: 0, gained: false, floor: 9062 },
  { begin: now - day, balance: 10_342, result: 280, opened: 2, gained: false, floor: 9410 },
]
const status: Status = {
  at: now, balance: 10_342, equity: 10_342, dayBegin: now - day / 2, nextReset: now + day / 2, today: 44,
  daily: { ...limit, limit: 500, from: 10_298, floor: 9798, left: 544, used: 0 }, max: { ...limit, limit: 1000, from: 10_410, floor: 9410, left: 932, used: 6.8 },
  target: { target: 800, gained: 342, left: 458, reached: false }, tradingDays: { needed: 5, done: 6, today: true, gain: null },
  gainDays: { needed: 3, done: 2, today: false, gain: 50 }, bestDay: { percent: 34.5, limit: 40, kept: true }, lots: { now: 0, limit: 5, kept: true }, tooManyLots: [],
  openTrades: null, hedged: [], openAtWeekend: false, locked: null, lockedUntil: null, mayLift: false, waiting: 0, mismatch: null, days,
}
const plain = (s: string | null) => s?.replaceAll('\u00a0', ' ')

test('the form gives back the rules that it shows', () => {
  assert.deepEqual(readDraft(draftOf(profile, now), profile, now), { profile })
  const more: Profile = { ...profile, daily: { limit: { value: 1234.5, percent: false }, base: 'equity' }, news: 2, weekend: 90, own: [{ name: 'A', text: 'b', done: true }], early: 50, lots: { perOrder: 1, perSymbol: 2, total: null } }
  assert.deepEqual(readDraft(draftOf(more, now), more, now), { profile: more })
})

test('a stop loss is only asked for where the user wants it', () => {
  assert.equal(emptyDraft(10_000, now).on.requireStop, false)
  assert.equal(draftOf(profile, now).on.requireStop, false, 'the answer leaves it out while it is off')
  const off = readDraft(draftOf(profile, now), profile, now)
  assert.ok('profile' in off && !('requireStop' in off.profile))
  const strict: Profile = { ...profile, requireStop: true }
  assert.deepEqual(readDraft(draftOf(strict, now), strict, now), { profile: strict })
  assert.equal(copyOf(strict, emptyDraft(10_000, now), now).on.requireStop, true)
})

test('nothing is on before the user turns it on', () => {
  const read = readDraft(emptyDraft(10_000, now), null, now)
  assert.ok('profile' in read)
  const p = read.profile
  assert.deepEqual([p.daily, p.max, p.target, p.gainDays, p.news, p.lots.total, p.startBalance], [null, null, null, null, null, null, 10_000])
})

test('fields that make no sense are named, but not those of rules that are off', () => {
  const d = draftOf(profile, now)
  const wrong = readDraft({ ...d, on: { ...d.on, news: false }, text: { ...d.text, daily: '0', max: '101', tradingDays: '2,5', news: 'x' }, time: '24:00', own: [{ name: ' ', text: '', done: false }] }, profile, now)
  assert.deepEqual('wrong' in wrong && [...wrong.wrong].sort(), ['daily', 'max', 'own', 'time', 'tradingDays'])
  assert.ok('wrong' in readDraft({ ...d, day: '2020-01-01' }, null, now))
})

test('a copy takes neither the begin nor what was ticked off', () => {
  const copy = copyOf({ ...profile, own: [{ name: 'A', text: '', done: true }] }, { ...emptyDraft(500, now), day: '2026-12-20' }, now)
  assert.deepEqual([copy.day, copy.own[0]!.done, copy.name], ['2026-12-20', false, 'Challenge, Kopie'])
})

test('the former limits are taken over', () => {
  const d = takeOver(emptyDraft(10_342, now), { percent: 1, daily: { value: 5, percent: true }, max: { value: 800, percent: false }, startBalance: 10_000, spreadLimit: null })
  assert.deepEqual([d.on.daily, d.text.daily, d.on.max, d.text.max, d.percent.max, d.text.start], [true, '5', true, '800,00', false, '10.000,00'])
})

test('money is read as people type it', () => {
  assert.deepEqual(['10.000,00', '10000', '10.000', '1.234,5', '99,5', ''].map(readMoney), [10_000, 10_000, 10_000, 1234.5, 99.5, null])
  assert.ok(Number.isNaN(readMoney('abc')))
})

test('says how the account stands', () => {
  assert.equal(plain(sentence(status)), 'Alles eingehalten, Ziel zu 43 % erreicht.')
  assert.equal(plain(gainSays(status, 'EUR')), '2 von 3, heute fehlen 6 €')
  assert.equal(mood(null), 'unknown')
  const unknown: Status = { ...status, equity: null, daily: { ...status.daily!, level: 'unknown', left: null, used: null } }
  assert.deepEqual([mood(unknown), sentence(unknown)], ['unknown', 'Stand unbekannt.'])
  // Not knowing of hedges is not the same as there being none.
  assert.equal(rowsOf(profile, unknown, 'EUR', 0, false, true).find((r) => r.name === 'Hedging')!.is, 'open')
  const warned: Status = { ...status, daily: { ...status.daily!, level: 'warn', used: 83.9 } }
  assert.equal(plain(sentence(warned)), 'Tagesverlust zu 83 % genutzt.')
})

const contract = { symbol: 'EURUSD', volumeMin: 0.01, volumeStep: 0.01 } as never
const order = { clientOrderId: 'a', symbol: 'EURUSD', side: 'buy' as const, kind: 'market' as const, volume: 6, price: null, stopLimitPrice: null, sl: 1.06, tp: null }
const verdict: Verdict = { loss: 578.47, others: 0, unlimited: false, problems: ['dailyLoss', 'lotsTotal'], refused: true }

test('what an order breaks comes first', () => {
  assert.deepEqual(checkRows(profile, status, verdict, order, 'EUR', true).map((r) => [r.name, plain(r.value), r.is]), [
    ['Heute noch', '544 €, nötig 578 €', 'bad'], ['Lots zusammen', '6,00 von 5,00', 'bad'], ['Insgesamt noch', '932 €', 'ok'], ['Hedging', 'keins', 'ok'],
  ])
})

test('without a stop loss it tells what cannot be compared, and what the others use up', () => {
  const free = { ...order, sl: null }
  assert.deepEqual([notCompared(profile, free), notCompared(profile, order), notCompared({ ...profile, daily: null, max: null }, free)], [true, false, false])
  const today = (v: Partial<Verdict>) => {
    const r = checkRows(profile, status, { loss: null, others: 0, unlimited: false, problems: [], refused: false, ...v }, free, 'EUR', true).find((r) => r.name === 'Heute noch')!
    return [plain(r.value), r.is]
  }
  assert.deepEqual(today({}), ['544 €', 'ok'])
  assert.deepEqual(today({ others: 560, problems: ['dailyLoss'], refused: true }), ['544 €, nötig 560 €', 'bad'])
})

test('without a calendar the rule about news is not told as kept', () => {
  const p = { ...profile, news: 5 }
  const rule = (known: boolean) => rowsOf(p, status, 'EUR', 0, false, known).find((r) => r.name === 'Nachrichten')!
  assert.deepEqual([rule(true).is, rule(false).is, rule(false).value], ['ok', 'open', 'nicht prüfbar, Kalender aus oder alt'])
  const check = (known: boolean) => checkRows(p, status, { ...verdict, problems: ['unknown'] }, order, 'EUR', known).filter((r) => r.name === 'Nachrichten').map((r) => r.is)
  assert.deepEqual([check(true), check(false)], [[], ['bad']])
})

test('offers the lots that keep every rule', () => {
  assert.equal(fitting(profile, status, verdict, order, contract)!.lots, 5)
  const tight = { ...status, daily: { ...status.daily!, left: 100 } }
  const fit = fitting(profile, tight, verdict, order, contract)!
  assert.ok(fit.loss < 100 && fit.lots === 1.03, String(fit.lots))
  assert.equal(fitting(profile, status, { ...verdict, problems: ['hedging', 'lotsTotal'] }, order, contract), null)
  assert.equal(fitting(profile, { ...status, lots: { now: 5, limit: 5, kept: true } }, verdict, order, contract), null)
})

test('the drawing begins below the starting balance and ends now', () => {
  const c = curveOf(profile, status, days)
  assert.deepEqual(c.days.map((d) => d.balance), [10_062, 10_342])
  assert.deepEqual([c.equity, c.max], [[[0, 10_000], [1, 10_062], [2, 10_342]], [[0, 9000], [1, 9062], [2, 9410]]])
  assert.equal(c.gap, -68)
  assert.deepEqual([c.target, c.daily], [10_800, 9798])
})

test('a day has the date on which it ends', () => {
  // It began late in the evening, and so only the end tells.
  assert.equal(dayOf(endOf(days, days[0]!, { ...status, nextReset: 0 }), 'utc', null), '27.')
  assert.equal(dayOf(Date.UTC(2026, 11, 29, 22), 'broker', 7200), '29.')
})

test('finds when the account began with the starting balance', () => {
  const deal = (time: number, profit: number) => ({ time, profit, commission: 0, swap: 0 })
  const deals = [deal(10 * day, 100), deal(20 * day, 50), deal(21 * day, -8)]
  assert.equal(beginOf(10_000, 10_042, deals, 7200), 20 * day - 3_660_000 - 7_200_000)
  assert.equal(beginOf(5000, 10_042, deals, 0), null)
})

test('a lock is told once, and not again after a reload', () => {
  const watch = new LockWatch()
  assert.deepEqual([null, 'daily', 'daily', null, 'max'].map((locked) => watch.next('a', { locked: locked as Status['locked'] })), [null, 'daily', null, null, 'max'])
  assert.equal(watch.next('b', { locked: 'daily' }), null, 'another account was locked before')
  assert.equal(new LockWatch().next('a', { locked: 'max' }), null)
})
