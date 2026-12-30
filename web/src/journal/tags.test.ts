import assert from 'node:assert/strict'
import { test } from 'node:test'
import { exported } from './export'
import { goodLimits, readLimits, usualLimits } from './limits'
import { contextOf, ownTag, tagger } from './tags'
import { type Deal, groupsOf, tradesOf } from './trades'

const at = (text: string) => Date.parse(`2026-07-0${text}Z`)
const deal = (position: string, entry: 'in' | 'out', time: number, part: Partial<Deal> = {}): Deal => ({
  ticket: '1', position, symbol: 'EURUSD', side: entry === 'in' ? 'buy' : 'sell', entry, volume: 0.1, price: 1.1, profit: entry === 'out' ? 5 : 0, commission: 0, swap: 0, time, comment: null, ...part,
})
const tags = (deals: Deal[], stored?: Parameters<typeof tagger>[2]) => {
  const trades = tradesOf(deals)
  const of = tagger(trades, (t) => t, stored)
  return Object.fromEntries(trades.map((x) => [x.position, of(x)]))
}

test('a trade tells how long, when and in how many steps', () => {
  assert.deepEqual(tags([
    deal('1', 'in', at('1T07:00')), deal('1', 'out', at('1T07:14')),
    deal('2', 'in', at('1T22:00'), { comment: 'TA0123456789' }), deal('2', 'in', at('1T22:30')), deal('2', 'out', at('2T01:00')), deal('2', 'out', at('2T02:00')),
    // One order that was filled twice.
    deal('3', 'in', at('1T12:00')), deal('3', 'in', at('1T12:00') + 900), deal('3', 'out', at('1T13:00')),
  ]), { 1: ['london', 'scalp'], 2: ['overnight', 'inParts', 'addedTo', 'ai'], 3: ['overlap'] })
})

test('soon after a loss counts for the same symbol only', () => {
  const found = tags([
    deal('1', 'in', at('1T07:00')), deal('1', 'out', at('1T08:00'), { profit: -5 }),
    deal('2', 'in', at('1T08:04')), deal('2', 'out', at('1T09:00')),
    deal('3', 'in', at('1T08:04'), { symbol: 'GBPUSD' }), deal('3', 'out', at('1T09:00'), { symbol: 'GBPUSD' }),
    deal('4', 'in', at('1T08:06')), deal('4', 'out', at('1T09:00')),
    // After a win.
    deal('5', 'in', at('1T09:01')), deal('5', 'out', at('1T10:00')),
  ])
  assert.deepEqual(Object.keys(found).filter((p) => found[p]!.includes('quickReentry')), ['2'])
})

test('nothing is made up without an opening, and stored codes have to be known', () => {
  assert.deepEqual(tags([deal('1', 'out', at('1T07:00'))], () => ({ tags: ['news', 'other', 'scalp'], own: [], hidden: [] })), { 1: ['news'] })
})

test('the user adds tags and takes automatic ones away', () => {
  const deals = [deal('1', 'in', at('1T07:00')), deal('1', 'out', at('1T07:10'))]
  assert.deepEqual(tags(deals, () => ({ tags: ['news'], own: ['Plan A'], hidden: ['scalp', 'news'] })), { 1: ['london', 'Plan A'] })
  assert.deepEqual([ownTag('  Plan   A '), ownTag(' '), ownTag('scalp'), ownTag('x'.repeat(41))], ['Plan A', null, null, null])
})

test('a trade is in the group of each of its tags', () => {
  const trades = tradesOf([deal('1', 'in', at('1T07:00')), deal('1', 'out', at('1T07:10'))])
  assert.deepEqual(groupsOf(trades, 'tag', (t) => t, tagger(trades, (t) => t)).map((g) => [g.key, g.trades.length]), [['london', 1], ['scalp', 1]])
})

test('the market at the opening, seen from the side of the trade', () => {
  const now = at('1T12:00')
  const a = {
    setup: { state: 'active', side: 'buy', kind: 'fvgRetest', checks: [{ check: 'sweep', met: true }, { check: 'choch', met: false }, { check: 'zone', met: true }] }, bias: { bias: 'neutral', location: 'discount' },
    matrix: [{ timeframe: 'H1', bias: 'bearish', structure: 'ranging' }, { timeframe: 'H4', bias: 'bullish', structure: 'bullish' }], volatility: { regime: 'high' }, data: { spreadRatio: 1.6 },
  } as Parameters<typeof contextOf>[2]
  const release = { at: now + 4 * 60_000, title: 'CPI', currency: 'USD', impact: 'high' as const, forecast: null, previous: null }
  assert.deepEqual(contextOf('EURUSD', 'buy', a, [release], now), ['fvgRetest', 'sweep', 'withTrend', 'trending', 'discount', 'wideSpread', 'news', 'highVolatility'])
  assert.deepEqual(contextOf('EURJPY', 'sell', a, [release], now), ['againstTrend', 'trending', 'discount', 'wideSpread', 'highVolatility'])
  assert.ok(!contextOf('EURUSD', 'buy', a, [release], now - 2 * 60_000).includes('news'))
  const quiet = { ...a, matrix: [], setup: { ...a.setup, side: null, state: 'none' }, bias: { ...a.bias, location: null }, volatility: { ...a.volatility, regime: 'normal' }, data: { spreadRatio: null } } as typeof a
  assert.deepEqual(contextOf('EURUSD', 'buy', quiet, [], now), [])
})

test('a file has every trade, and no text in it becomes a formula', () => {
  const trades = tradesOf([deal('1', 'in', at('1T07:00'), { comment: '=1+1' }), deal('1', 'out', at('1T07:10'), { profit: -5 })])
  const of = { entries: { 1: { note: 'Zu "früh",\nleider', picture: false, tags: [], own: [], hidden: [] } }, tags: () => ['london', 'scalp'], currency: 'EUR' }
  assert.equal(exported(trades, 'csv', of),
    'position,symbol,side,volume,open_time,open_price,close_time,close_price,partly_open,profit,costs,tags,note,comment\n'
    + `1,EURUSD,buy,0.1,2026-07-01T07:00:00,1.1,2026-07-01T07:10:00,1.1,false,-5,0,london scalp,"Zu ""früh"",\nleider",'=1+1\n`)
  const file = JSON.parse(exported(trades, 'json', of))
  assert.deepEqual([file.currency, file.trades[0].tags, file.trades[0].comment], ['EUR', ['london', 'scalp'], '=1+1'])
})

test('the user says from when on a trade gets a tag', () => {
  const trades = tradesOf([
    deal('1', 'in', at('1T07:00')), deal('1', 'out', at('1T07:20'), { profit: -5 }), deal('2', 'in', at('1T07:30')), deal('2', 'out', at('1T09:00')),
  ])
  const found = (limits = usualLimits) => trades.map(tagger(trades, (t) => t, undefined, undefined, limits))
  assert.deepEqual(found(), [['london'], ['london']])
  assert.deepEqual(found({ ...usualLimits, scalp: 30, reentry: 10 }), [['london', 'scalp'], ['london', 'quickReentry']])
  const now = at('1T12:00')
  const a = {
    setup: { state: 'none', side: null, kind: null, checks: [] }, bias: { bias: 'neutral', location: null }, matrix: [{ timeframe: 'H1', bias: 'bearish', structure: 'ranging' }, { timeframe: 'H4', bias: 'bullish', structure: 'bullish' }],
    volatility: { regime: 'normal' }, data: { spreadRatio: 1.6 },
  } as unknown as Parameters<typeof contextOf>[2]
  const release = { at: now + 20 * 60_000, title: 'CPI', currency: 'USD', impact: 'high' as const, forecast: null, previous: null }
  assert.deepEqual(contextOf('EURUSD', 'buy', a, [release], now, { ...usualLimits, trend: 'H1', spread: 2, news: 30 }), ['againstTrend', 'ranging', 'news'])
})

test('limits are taken whole or not at all', () => {
  assert.deepEqual(readLimits({ scalp: 5, trend: 'D1' }), { ...usualLimits, scalp: 5, trend: 'D1' })
  for (const bad of [{ scalp: 0 }, { trend: 'W1' }, { scalp: 5, news: '5' }, null]) assert.deepEqual(readLimits(bad), usualLimits)
  assert.ok(goodLimits(usualLimits))
})
