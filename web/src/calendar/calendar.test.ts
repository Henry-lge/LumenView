import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Chart } from '../chart/api'
import { linesOf } from './draw'
import { canTell, currenciesOf, newsNear, readNews, type Release } from './news'
import { CalendarStore } from './store'

const release = (at: number, part: Partial<Release> = {}): Release => ({ at, title: 'CPI', currency: 'USD', impact: 'high', forecast: null, previous: null, ...part })

test('which currencies move a symbol', () => {
  const of = (all: string[]) => all.map((s) => currenciesOf(s).join('+'))
  assert.deepEqual(of(['EURUSD', 'GBPJPY.a', 'USDCNH', 'XAUUSD', 'XAUEUR', 'BTCUSD', 'EURSEK']), ['EUR+USD', 'GBP+JPY', 'USD+CNY', 'USD', 'EUR', 'USD', 'EUR'])
  assert.deepEqual(of(['GER40', 'UK100', 'JP225', 'US500', 'NAS100', '#AAPL.US', 'BMW.DE', 'SpotBrent']), ['EUR', 'GBP', 'JPY', 'USD', 'USD', 'USD', 'EUR', 'USD'])
})

test('warns before important releases and shortly after', () => {
  const m = 60_000
  const at = 1000 * m
  const near = (now: number, warn = 30, symbol = 'EURUSD') => newsNear(symbol, [release(at), release(at + 20 * m, { title: 'Next' }), release(at, { impact: 'medium', title: 'x' })], warn, now)?.title
  assert.deepEqual([near(at - 31 * m), near(at - 30 * m), near(at + m), near(at + 20 * m), near(at + 31 * m)], [undefined, 'CPI', 'Next', 'Next', undefined])
  assert.deepEqual([near(at, 0), near(at, 30, 'GBPJPY'), newsNear('GBPJPY', [release(at, { currency: 'ALL' })], 15, at)?.title], [undefined, undefined, 'CPI'])
})

test('lines stand at the candle of the release on the clock of the broker', () => {
  const hour = 3_600_000
  // Friday, 9 January 2026, 0:00 to 19:00.
  const friday = Date.UTC(2026, 0, 9)
  const bars = { length: 20, time: (i: number) => friday + i * hour, close: () => 5, low: () => 4, find: (t: number) => Math.min(19, Math.floor((t - friday) / hour)) } as unknown as Chart['bars']
  const chart = (timeframe: 'H1' | 'D1') => ({ market: { symbol: 'EURUSD', timeframe, digits: 5 }, bars })
  const all = [
    release(friday - 3 * hour), release(friday + 8.5 * hour), release(friday + 8.6 * hour, { title: 'Two' }), release(friday + 9 * hour, { currency: 'JPY' }),
    release(friday + 20 * hour), release(friday + 72 * hour), release(friday + hour, { impact: 'medium' }),
  ]
  const at = (lines: 'high' | 'medium' | 'off', offset: number | null, tf: 'H1' | 'D1' = 'H1') => linesOf(all, chart(tf), lines, offset).lines?.map((l) => (l.x1 - friday) / hour)
  assert.deepEqual(at('high', 7200), [10, 22], 'not beyond the weekend')
  assert.deepEqual(at('medium', 7200), [10, 22, 3])
  assert.deepEqual([at('off', 0), at('high', null), at('high', 0, 'D1')], [undefined, undefined, undefined])
  assert.equal(linesOf(all, chart('H1'), 'high', 7200).labels![0]!.text, 'USD CPI +1')
})

test('only a calendar that is on and new can tell that nothing is near', () => {
  const day = 86_400_000
  const agenda = { on: true, ask: false, read: 5 * day, failed: false, releases: [] }
  assert.deepEqual([canTell(agenda, 5.5 * day), canTell(agenda, 6 * day), canTell({ ...agenda, on: false }, 5.5 * day), canTell({ ...agenda, read: null }, 5.5 * day)], [true, false, false, false])
})

test('settings keep only what is understood', () => {
  assert.deepEqual(readNews({ lines: 'x', warn: 7, own: 1 }), { lines: 'high', warn: 30, own: false, all: false })
  assert.deepEqual(readNews({ lines: 'off', warn: 0, own: true }), { lines: 'off', warn: 0, own: true, all: false })
})

test('the last important release is told on the clock of the broker, to the minute', async () => {
  const at = Date.UTC(2026, 11, 29, 13, 30)
  const release = (part: Partial<Release>): Release => ({ at, title: 'CPI', currency: 'USD', impact: 'high', forecast: null, previous: null, ...part })
  const offset = 7202
  const releases = [release({}), release({ at: at - 1, title: 'old' }), release({ at: at + 10, title: 'later' }), release({ at: at + 5, impact: 'low' }), release({ at: at + 5, currency: 'JPY' })]
  const store = new CalendarStore({ read: async () => ({ on: true, ask: false, read: 1, failed: false, releases }), choose: async () => {}, offset: () => offset })
  await store.read()
  assert.equal(store.last('EURUSD', at + 8), null)
  store.follow(readNews(null))
  assert.deepEqual([store.last('EURUSD', at + 8)?.release.title, store.last('EURUSD', at + 8)?.time], ['CPI', at + 7_200_000])
  assert.equal(store.last('EURUSD', at - 5), null)
})
