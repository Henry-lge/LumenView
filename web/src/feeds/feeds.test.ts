import assert from 'node:assert/strict'
import { test } from 'node:test'
import { ApiError } from '../api'
import { type Abilities, type Entered, FeedStore, stale, type Tools } from './store'
import { clock, sentence, shares, w } from './words'

const can: Abilities = { quotes: 'no', candles: 'no', volume: 'no', book: 'no', orders: 'no', sides: 'no', sentiment: 'yes' }
const wait = () => new Promise((done) => setTimeout(done, 5))

/** A program that remembers what it was asked. */
function open(state: 'off' | 'ready' = 'ready') {
  const asked: string[] = []
  const now = { state, sentiment: true, waiting: false, fails: null as string | null }
  const refuse = () => { if (now.fails) throw new ApiError(now.fails as never) }
  const tools: Tools = {
    state: async () => ({ waiting: now.waiting, mt5: can, capital: { state: now.state, kept: 'system', account: 'a…', since: 1, read: 2, sentiment: now.sentiment, abilities: can } }),
    test: async () => { refuse(); return { price: 1, reading: { shares: [], missing: [], unknown: [] } } },
    connect: async () => { refuse(); now.state = 'ready'; return 'system' },
    turn: async (on) => void (now.sentiment = on),
    remove: async () => { now.state = 'off' },
    sentiment: async (symbols) => {
      asked.push(symbols.join())
      refuse()
      return { at: 5, shares: symbols.map((symbol) => ({ symbol, instrument: symbol, long: 27, short: 73 })), missing: [], unknown: [] }
    },
  }
  return { store: new FeedStore(tools, 1), asked, now }
}

test('without an access nothing is asked', async () => {
  const { store, asked, now } = open('off')
  const end = store.follow(['EURUSD'])
  await wait()
  assert.deepEqual(asked, [])
  await store.connect({} as Entered)
  await wait()
  assert.deepEqual(asked, ['EURUSD'])
  now.sentiment = false
  await store.turn(false)
  await wait()
  assert.equal(asked.length, 1, 'turned off')
  assert.equal(store.snapshot().mood.reading, null)
  end()
})

test('nobody asks while the card is closed', async () => {
  const { store, asked } = open()
  store.follow(['EURUSD'])()
  await wait()
  assert.deepEqual(asked, [])
})

test('waits for the key store', async () => {
  const { store, asked, now } = open('off')
  now.waiting = true
  const end = store.follow(['EURUSD'])
  await wait()
  now.waiting = false
  now.state = 'ready'
  await wait()
  await wait()
  assert.deepEqual(asked, ['EURUSD'])
  end()
})

test('old numbers stay after a failure, and it is told', async () => {
  const { store, now } = open()
  const end = store.follow(['EURUSD'])
  await wait()
  now.fails = 'unreachable'
  store.follow(['EURUSD'])()
  const again = store.follow(['EURUSD'])
  await wait()
  const { mood } = store.snapshot()
  assert.deepEqual([mood.reading?.shares.length, mood.problem], [1, 'unreachable'])
  again()
  end()
})

test('a removed access leaves no numbers', async () => {
  const { store } = open()
  const end = store.follow(['EURUSD'])
  await wait()
  assert.ok(store.snapshot().mood.reading)
  await store.remove()
  assert.equal(store.snapshot().mood.reading, null)
  end()
})

test('the sentence says what is known and never invents a share', () => {
  const at = (long: number) => ({ shares: [{ symbol: 'EURUSD', instrument: 'EURUSD', long, short: 100 - long }], missing: ['XAUUSD'], unknown: ['AAPL'] })
  assert.equal(sentence(at(27), 'EURUSD'), w.sell('EURUSD'))
  assert.equal(sentence(at(73), 'EURUSD'), w.buy('EURUSD'))
  assert.equal(sentence(at(50), 'EURUSD'), w.even('EURUSD'))
  assert.equal(sentence(at(50), 'XAUUSD'), w.notCarried('XAUUSD'))
  assert.equal(sentence(at(50), 'AAPL'), w.notMatched('AAPL'))
})

test('shares add up, times are those of the broker, and old ones are known', () => {
  assert.deepEqual(shares(61.5), ['62 %', '38 %'])
  assert.equal(clock(Date.UTC(2026, 11, 29, 14, 31), 7200), '16:31')
  assert.deepEqual([stale(0, 15 * 60_000), stale(0, 15 * 60_000 + 1)], [false, true])
})
