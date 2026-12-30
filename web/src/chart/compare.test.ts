import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bar } from '../api'
import { csvOf, fileName } from '../share'
import { readTimes } from '../desk'
import { BarStore } from './bars'
import { countdown } from './engine'
import { clockFor, readZone, serverTime } from './zone'

const bar = (time: number, close = 1): Bar => ({ time, open: 1, high: 2, low: 0.5, close, volume: 3 })

test('the axis can show another clock, also across summer time', () => {
  const summer = Date.UTC(2026, 6, 1, 15)
  const winter = Date.UTC(2026, 11, 1, 15)
  // Closes with New York: UTC+2 in winter, UTC+3 in summer.
  const berlin = clockFor('Europe/Berlin', 2 * 3600 - 4, winter)
  assert.equal(berlin(winter), winter - 3_600_000)
  assert.equal(berlin(summer), summer - 3_600_000)
  // Between the changes in America and in Europe the server is two hours ahead.
  const between = Date.UTC(2026, 2, 18, 15)
  assert.equal(berlin(between), between - 2 * 3_600_000)
  assert.equal(serverTime(berlin, berlin(between)), between)
  // Any other offset is taken as it is.
  assert.equal(clockFor('UTC', 5 * 3600, winter)(summer), summer - 5 * 3_600_000)
  assert.equal(clockFor('server', 7200)(summer), summer)
  assert.equal(clockFor('UTC', null)(summer), summer)
  assert.equal(readZone('Mars/Base'), 'server')
  assert.equal(readZone('Asia/Tokyo'), 'Asia/Tokyo')
})

test('the rest of a candle', () => {
  assert.equal(countdown(271_900), '04:31')
  assert.equal(countdown(7_147_000), '1:59:07')
  assert.equal(countdown(2 * 86_400_000 + 3 * 3_600_000), '2 T 03 h')
  assert.equal(countdown(0), '')
})

test('candles as a table', () => {
  const bars = new BarStore()
  bars.merge([bar(Date.UTC(2026, 11, 29, 8) / 1000, 1.5)])
  assert.equal(csvOf(bars), 'time,open,high,low,close,tick_volume\n2026-12-29 08:00,1,2,0.5,1.5,3\n')
  assert.equal(fileName({ market: { symbol: 'US/500 x', timeframe: 'H2', digits: 1 }, bars }, 'csv'), 'US_500_x_H2_2026-12-29_0800.csv')
})

test('stored settings for times', () => {
  assert.deepEqual(readTimes({ zone: 'x y', frames: ['M10', 'M10', 'H1', 'no', 'M120'], countdown: false }), { zone: 'server', countdown: false, frames: ['M10', 'H2'] })
  assert.deepEqual(readTimes(null), { zone: 'server', countdown: true, frames: [] })
})
