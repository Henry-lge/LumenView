import assert from 'node:assert/strict'
import { beforeEach, test } from 'node:test'
import { lockTrading, type Quote, type State } from '../api'
import type { Contract, OrderRequest, Portfolio, Position } from '../core/trade'
import { trade } from '../core/trade'
import { live } from '../live'
import { asking, planner } from '../trading/ask'
import { t } from '../strings'
import { moneyOf, tag } from './tag'
import { Venue, venue } from './venue'

const contract: Contract = {
  tickSize: 0.0001, volumeMin: 0.01, volumeMax: 10, volumeStep: 0.01, unitValue: 100_000, stopsDistance: 0, canBuy: true, canSell: true,
}
const requests: string[] = []
let history: () => Promise<unknown[]> = async () => []
globalThis.fetch = (async (url: string) => {
  requests.push(url.replace('/api/', ''))
  const body = url.endsWith('contract') ? contract : url.endsWith('history') ? await history() : { status: 'filled', ticket: '99', clientOrderId: null, price: 1, volume: 1, retcode: null }
  return new Response(JSON.stringify(body))
}) as unknown as typeof fetch

const position: Position = {
  ticket: '7', symbol: 'EURUSD', side: 'buy', volume: 0.1, openPrice: 1.1, sl: null, tp: null, unknown: { sl: false, tp: false },
  profit: 0, swap: 0, comment: null, unitValue: 10_000,
}
const real: Portfolio = { accountId: 'real', currency: 'EUR', balance: 5, credit: 0, kind: 'demo', blocked: null, positions: [position], orders: [], unclear: [], checking: [], problem: null }
const order: OrderRequest = { clientOrderId: 'x', symbol: 'EURUSD', side: 'buy', kind: 'market', volume: 1, price: null, stopLimitPrice: null, sl: null, tp: null }
const quote = (bid: number): Quote => ({ symbol: 'EURUSD', bid, ask: bid + 0.0002, digits: 5, serverTime: Math.floor(Date.now() / 1000), received: Date.now() })
const traded = () => requests.filter((r) => r.startsWith('trade/') && r !== 'trade/contract' && r !== 'trade/dismiss')
const settle = () => new Promise((r) => setTimeout(r, 5))

let stored: any
let saves = true
await sendAll('real')
const early = traded()
venue.load(null, async (value) => {
  stored = value
  return saves
})

beforeEach(async () => {
  live.state.set({ phase: 'online', server: 'Demo', since: 0, simulation: true, clockOffset: 0 } as State)
  live.portfolio.set(real)
  live.quote('EURUSD').set(quote(1.1))
  asking.set(null)
  assert.ok(venue.use('broker'))
  planner.source.contract('EURUSD')
  await settle()
  requests.length = 0
})

/** Everything that `trade` can send, for an account. New calls are in here by themselves. */
async function sendAll(account: string) {
  const args: Record<string, unknown[]> = {
    contract: ['EURUSD'], place: [account, order], modify: [account, position, { sl: 1, tp: null }], cancel: [account, '7'],
    close: [account, '7', null], dismiss: [account, 'x'],
  }
  for (const [name, call] of Object.entries(trade)) {
    await (async () => (call as (...a: unknown[]) => unknown)(...(args[name] ?? [account, '7', {}])))().catch(() => {})
  }
}

test('nothing trades before it is known on which account', () => assert.deepEqual(early, []))

test('sends to the broker on the broker account', async () => {
  await sendAll('real')
  assert.deepEqual(traded(), ['trade/place', 'trade/modify', 'trade/cancel', 'trade/close', 'trade/plan/set', 'trade/plan/remove', 'trade/plan/resume'])
})

test('sends nothing in the paper account, for no account id', async () => {
  assert.ok(venue.use('paper'))
  await sendAll('real')
  await sendAll(venue.portfolio.value!.accountId)
  await sendAll('practice:999')
  assert.deepEqual(traded(), [])
  assert.ok(requests.includes('trade/contract') && requests.includes('trade/dismiss'))
})

test('sends nothing in the replay', async () => {
  assert.ok(venue.use('paper'))
  const book = venue.book()
  const stage = { portfolio: live.portfolio, result: live.result, quote: () => live.quote('other'), book: () => book }
  assert.ok(venue.usePast(stage))
  await sendAll('real')
  assert.deepEqual(traded(), [])
  assert.equal(stored.mode, 'paper')
  assert.ok(venue.leavePast())
  assert.equal(venue.mode.value, 'paper')
})

test('a paper order never leaves the window, also after going back', async () => {
  venue.use('paper')
  venue.resetPaper()
  const { accountId } = venue.portfolio.value!
  assert.equal((await trade.place(accountId, order)).status, 'filled')
  assert.equal(venue.portfolio.value!.positions.length, 1)
  venue.use('broker')
  assert.equal(venue.portfolio.value, real)
  await assert.rejects(async () => trade.close(accountId, 'P1', null))
  assert.deepEqual(traded(), [])
  // It is stored with the rest.
  assert.equal(stored.books['Demo EUR'].book.positions.length, 1)
})

test('does not switch while something is open or on its way', async () => {
  asking.set({ what: 'close', item: position })
  assert.equal(venue.use('paper'), false)
  assert.equal(venue.mode.value, 'broker')
  asking.set(null)
  assert.ok(venue.use('paper'))
})

test('throws away what was planned for the other account', () => {
  planner.editOrder('EURUSD', 5, { side: 'buy' })
  assert.ok(planner.isBusy())
  venue.use('paper')
  assert.equal(planner.isBusy(), false)
})

test('stays on the paper account without a connection and after a new sign in', async () => {
  venue.use('paper')
  live.portfolio.set(null)
  live.state.set({ ...live.state.value!, phase: 'loggedOut' })
  assert.equal(venue.mode.value, 'paper')
  assert.equal(venue.portfolio.value, null)
  await sendAll('real')
  live.state.set({ ...live.state.value!, phase: 'online' })
  live.portfolio.set(real)
  assert.equal(venue.mode.value, 'paper')
  assert.notEqual(venue.portfolio.value!.accountId, 'real')
  await sendAll('real')
  assert.deepEqual(traded(), [])
})

test('begins with the paper account if the stored choice cannot be read', async () => {
  for (const saved of [{ version: 1, mode: 'x' }, 'broken', { version: 2, mode: 'broker' }, { version: 1, mode: 'replay' }]) {
    const other = new Venue()
    other.load(saved, async () => true)
    assert.equal(other.mode.value, 'paper')
    await sendAll('real')
    assert.deepEqual(traded(), [])
  }
  const plain = new Venue()
  plain.load({ version: 1, mode: 'broker' }, async () => true)
  assert.equal(plain.mode.value, 'broker')
  lockTrading(false)
})

test('keeps what was stored even if the account was there first', () => {
  const books = JSON.parse(JSON.stringify(stored.books))
  const other = new Venue()
  live.portfolio.set({ ...real })
  other.load({ version: 1, mode: 'paper', books }, async () => true)
  assert.equal(other.portfolio.value!.positions.length, books['Demo EUR'].book.positions.length)
  assert.ok(books['Demo EUR'].book.positions.length > 0)
  lockTrading(false)
})

test('says so if the choice could not be stored', async () => {
  saves = false
  venue.use('paper')
  await settle()
  saves = true
  assert.match(planner.snapshot().notices.at(-1)!.text, /nicht speichern/)
})

test('prices that come in while the past is loaded count too', async () => {
  assert.ok(venue.use('paper'))
  const { accountId } = venue.portfolio.value!
  const first = quote(1.1)
  live.quote('EURUSD').set({ ...first, serverTime: first.serverTime - 50 })
  assert.equal((await trade.place(accountId, { ...order, sl: 1.09 })).retcode, null)
  const open = () => venue.portfolio.value!.positions.length
  const before = open()
  // Accounts of other tests listen too.
  const waiting: (() => void)[] = []
  history = () => new Promise((r) => waiting.push(() => r([])))
  const real = Date.now
  try {
    Date.now = () => real() + 300_000
    live.state.set({ ...live.state.value! })
    live.quote('EURUSD').set(quote(1.1))
    await settle()
    live.quote('EURUSD').set(quote(1.08))
    live.quote('EURUSD').set(quote(1.1))
    assert.equal(open(), before)
    history = async () => []
    waiting.forEach((go) => go())
    for (let i = 0; i < 50 && open() === before; i++) await settle()
    assert.equal(open(), before - 1)
  } finally {
    Date.now = real
    history = async () => []
  }
})

test('whatever sends an order names real money, for the account in use', () => {
  const see = (kind: Portfolio['kind']) => {
    live.portfolio.set({ ...real, accountId: kind, kind })
    return [moneyOf(), tag('Kaufen')]
  }
  const { short } = t.accountKind
  assert.deepEqual(see('demo'), ['demo', 'Kaufen'])
  assert.deepEqual(see('real'), ['real', `${short.real}: Kaufen`])
  assert.deepEqual(see('unknown'), ['unknown', `${short.unknown}: Kaufen`])
  assert.deepEqual(see('demo'), ['demo', 'Kaufen'], 'nothing stays from the account before')
  live.portfolio.set(null)
  assert.deepEqual([moneyOf(), tag('Kaufen')], [null, 'Kaufen'])
})
