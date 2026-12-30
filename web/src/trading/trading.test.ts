import assert from 'node:assert/strict'
import { test } from 'node:test'
import { ApiError } from '../api'
import type { Chart, LineOptions, Market } from '../chart/api'
import type { Contract, OrderRequest, OrderResult, OrderStatus, PendingOrder, Portfolio, Position } from '../core/trade'
import { meaning, onlyFresh } from './keys'
import { isPart, shareOf } from './account'
import { chooseLots, chooseSize, lotsAfter, openDraft, waitsElsewhere } from './draft'
import { Cell } from '../live'
import { Instant } from './instant'
import { TradeLines } from './lines'
import { type Ask, type HowMuch, Planner } from './plan'
import { distance, inPips } from './pips'
import { lotsFor, Sizer } from './sizing'
import { type PriceLine, PriceLines } from '../chart/lines'
import { Area, type Context, type TimeView } from '../chart/view'
import { checkChange, checkOrder, kindAt, type OrderValues, problemOf, ratio, toTick } from './rules'

const known = { sl: false, tp: false }
const plain = { shift: false }
const shift = { shift: true }
const contract: Contract = {
  tickSize: 0.0005, volumeMin: 0.01, volumeMax: 10, volumeStep: 0.01, unitValue: 100_000, stopsDistance: 0.002, canBuy: true, canSell: true,
}
const quote = { bid: 1.1, ask: 1.101, fresh: true }
const position = (part: Partial<Position> = {}): Position => ({
  ticket: '7', symbol: 'EURUSD', side: 'buy', volume: 0.1, openPrice: 1.1, sl: 1.09, tp: null, unknown: known,
  profit: 0, swap: 0, comment: 'TU0123456789', unitValue: 10_000, ...part,
})
const limit = (part: Partial<PendingOrder> = {}): PendingOrder => ({
  ticket: '8', symbol: 'EURUSD', side: 'buy', kind: 'limit', volume: 0.2, price: 1.08, stopLimitPrice: null, sl: 1.07, tp: 1.1,
  unknown: known, comment: 'TU0123456789', ...part,
})
const result = (status: OrderStatus, ticket: string | null = '7', retcode: number | null = null): OrderResult =>
  ({ clientOrderId: null, status, ticket, price: null, volume: null, retcode })

type Sent = { place: OrderRequest } | { modify: string; to: { price?: number | null; sl: number | null; tp: number | null }; tighter?: true } | { cancel: string }

Object.assign(globalThis, { devicePixelRatio: 1 })
const canvas = new Proxy({}, {
  get: (_, name) => (name === 'measureText' ? (text: string) => ({ width: text.length * 6 }) : () => {}),
  set: () => true,
}) as Context

function setup(positions: Position[] = [], orders: PendingOrder[] = []) {
  let changed = () => {}
  let told = (_: OrderResult) => {}
  const asked: Ask[] = []
  const sent: Sent[] = []
  const reported: OrderResult[] = []
  const state = {
    open: true, instant: false, now: 1000, quote: quote as typeof quote | null, contract: contract as Contract | null,
    portfolio: { accountId: 'a', currency: 'EUR', balance: 10_000, credit: 0, kind: 'demo', blocked: null, positions, orders, unclear: [], checking: [], problem: null } as Portfolio | null,
    answer: async (): Promise<OrderResult> => result('placed'),
  }
  const send = (what: Sent) => {
    sent.push(what)
    return state.answer()
  }
  const planner = new Planner({
    portfolio: () => state.portfolio,
    open: () => state.open && !state.portfolio?.problem,
    quote: () => state.quote,
    contract: () => state.contract,
    instant: () => state.instant,
    trade: {
      place: (_, order) => send({ place: order }),
      modify: (_, item, to, tighter) => send({ modify: item.ticket, to, ...(tighter && { tighter }) }),
      cancel: (_, ticket) => send({ cancel: ticket }),
    },
    subscribe: (f) => void (changed = f),
    onResult: (f) => void (told = f),
    report: (r) => void reported.push(r),
    ask: (a) => void asked.push(a),
    now: () => state.now,
  })
  const menus: { price: number; symbol: string }[] = []
  const lines = new TradeLines(planner, (place) => menus.push(place))
  const chart = (symbol: string, id: string) => {
    const shown = new Set<LineOptions>()
    const on = new Map<string, (value: unknown) => void>()
    let sets = 0
    const own = {
      market: { symbol, timeframe: 'H1', digits: 5 } as Market,
      on: (event: string, f: (value: unknown) => void) => (on.set(event, f), () => void on.delete(event)),
      addLine(options: LineOptions) {
        const line = { ...options }
        shown.add(line)
        return { set: (o: Partial<LineOptions>) => { sets++; Object.assign(line, o) }, remove: () => void shown.delete(line) }
      },
    }
    lines.attach(own as unknown as Chart, id)
    const line = (label: string) => [...shown].find((l) => l.label.startsWith(label))!
    return {
      labels: () => [...shown].map((l) => l.label), line,
      part: (label: string, id: string) => line(label)?.parts?.find((p) => p.id === id),
      show: (s: string) => { own.market = { ...own.market, symbol: s }; on.get('market')!(own.market) },
      emit: (event: string, value: unknown) => on.get(event)!(value),
      sets: () => sets,
    }
  }
  changed()
  return { planner, lines, chart, asked, sent, reported, menus, state, change: () => changed(), tell: (r: OrderResult) => told(r) }
}
const plainSpaces = (text: string) => text.replaceAll('\u00a0', ' ')
const settle = () => new Promise((r) => setTimeout(r, 0))

// Rules

const order = (part: Partial<OrderValues>): OrderValues => ({ side: 'buy', kind: 'market', volume: 0.1, price: null, limit: null, sl: null, tp: null, ...part })

test('new orders are checked against the market, the distance and the contract', () => {
  const check = (part: Partial<OrderValues>, c: Contract | null = contract, q: typeof quote | null = quote) => problemOf(checkOrder(order(part), c, q))
  assert.equal(check({}), null)
  assert.equal(check({}, null), 'loading')
  assert.equal(check({}, contract, null), 'noQuote')
  assert.equal(check({}, contract, { ...quote, fresh: false }), 'noQuote')
  assert.equal(check({}, { ...contract, canBuy: false }), 'direction')
  for (const volume of [null, NaN, 0, 0.009, 11]) assert.equal(check({ volume }), 'volume')
  assert.equal(check({ volume: 0.0199 }), null)
  // Of a market order the stops count from where it would be closed.
  assert.equal(check({ sl: 1.1005 }), 'wrongSide')
  assert.equal(check({ sl: 1.0985 }), 'tooNear')
  assert.equal(check({ sl: 1.098, tp: 1.102 }), null)
  assert.equal(check({ side: 'sell', sl: 1.103, tp: 1.099 }), null)
  assert.equal(check({ side: 'sell', sl: 1.1 }), 'wrongSide')
  assert.equal(check({ sl: NaN }), 'missing')
  const pending = [['buy', 'limit', 1.09, 1.11], ['sell', 'limit', 1.11, 1.09], ['buy', 'stop', 1.11, 1.09], ['sell', 'stop', 1.09, 1.11]] as const
  for (const [side, kind, right, wrong] of pending) {
    assert.equal(check({ side, kind, price: right }), null)
    assert.equal(check({ side, kind, price: wrong }), 'wrongSide')
    assert.equal(check({ side, kind }), 'missing')
    assert.equal(kindAt(side, right, quote), kind)
  }
  assert.equal(check({ kind: 'limit', price: 1.1005 }), 'tooNear')
  assert.equal(check({ kind: 'limit', price: 1.09, sl: 1.095 }), 'wrongSide')
  assert.equal(check({ kind: 'stopLimit', price: 1.11, limit: 1.105, sl: 1.1 }), null)
  assert.equal(check({ kind: 'stopLimit', price: 1.11, limit: 1.12 }), 'wrongSide')
})

test('a stop loss may follow into profit, but not past the market', () => {
  const p = position({ openPrice: 1.05 })
  assert.deepEqual(checkChange(p, { sl: 1.09 }, contract, quote), {})
  assert.deepEqual(checkChange(p, { sl: 1.0995 }, contract, quote), { sl: 'tooNear' })
  assert.deepEqual(checkChange(p, { sl: 1.101 }, contract, quote), { sl: 'wrongSide' })
  // What is there already does not stand in the way of the other one.
  assert.deepEqual(checkChange(position({ sl: 1.0999 }), { tp: 1.12 }, contract, quote), {})
  assert.deepEqual(checkChange(p, { sl: null }, contract, quote), {})
  assert.deepEqual(checkChange(limit(), { price: 1.105 }, contract, quote), { price: 'wrongSide', tp: 'wrongSide' })
})

test('prices fit the steps, and reward by risk needs a risk', () => {
  assert.equal(toTick(1.09512, 0.0005, 5), 1.095)
  assert.equal(toTick(6371.3, 0.25, 2), 6371.25)
  assert.equal(toTick(1.095123, null, 5), 1.09512)
  assert.equal(ratio('buy', 1.1, 1.09, 1.12)!.toFixed(2), '2.00')
  assert.equal(ratio('sell', 1.1, 1.11, 1.08)!.toFixed(2), '2.00')
  assert.equal(ratio('buy', 1.1, 1.105, 1.12), null)
})

// Lines of what exists

test('every chart shows the lines of its own symbol', () => {
  const s = setup([position(), position({ ticket: '9', symbol: 'GBPUSD', sl: null })], [limit({ kind: 'stopLimit', stopLimitPrice: 1.075 })])
  const [a, b] = [s.chart('EURUSD', 'a'), s.chart('GBPUSD', 'b')]
  const all = [
    'Kauf 0,10 · 0,00 €', 'SL Kauf 0,10 · 100 Pips · −100,00 €', 'Kauf Stop-Limit 0,20', 'Kauf Stop-Limit 0,20, Limitpreis',
    'SL Kauf Stop-Limit 0,20 · 50 Pips · −100,00 €', 'TP Kauf Stop-Limit 0,20 · 250 Pips · +500,00 €',
  ]
  assert.deepEqual(a.labels().map(plainSpaces), all)
  assert.deepEqual(b.labels().map(plainSpaces), ['Kauf 0,10 · 0,00 €'])
  b.show('USDJPY')
  assert.deepEqual(b.labels().map(plainSpaces), [])
  b.show('EURUSD')
  assert.deepEqual(b.labels().map(plainSpaces), all)
  // The entry of a position and the limit stay in place.
  assert.ok(!a.line('Kauf 0,10').drag && !a.line(all[3]!).drag && !a.line(all[3]!).onClose)
  assert.ok(a.line('Kauf Stop').drag && a.line('SL').drag && a.line('TP').drag)
  s.lines.attach(null, 'a')
  s.state.portfolio = null
  s.change()
  assert.deepEqual(b.labels().map(plainSpaces), [])
})

test('a dropped line waits for the confirmation, in every chart', async () => {
  const s = setup([position()])
  const [a, b] = [s.chart('EURUSD', 'a'), s.chart('EURUSD', 'b')]
  const drag = a.line('SL').drag!
  const label = drag.onMove!(1.09512, plain) as string
  assert.equal(label.replaceAll('\u00a0', ' '), 'SL 1,09500 · 50 Pips · −50,00 €')
  assert.equal(b.line('SL').price, 1.095)
  await drag.onDrop(1.09512, plain)
  assert.deepEqual([a.line('SL').price, a.line('SL').state, s.sent.length, s.asked.length], [1.095, 'draft', 0, 0])
  b.part('SL', 'send')!.onClick!()
  // A second press finds it locked.
  a.part('SL', 'send')?.onClick!()
  void s.planner.confirm('7')
  assert.equal(a.line('SL').state, 'waiting')
  assert.ok(!a.line('SL').drag && !a.line('Kauf').onClose)
  assert.deepEqual(s.sent, [{ modify: '7', to: { price: null, sl: 1.095, tp: null } }])
  await settle()
  // Agreed, but not listed yet: the line does not jump back.
  assert.equal(a.line('SL').price, 1.095)
  s.state.portfolio = { ...s.state.portfolio!, positions: [position({ sl: 1.095 })] }
  s.change()
  assert.deepEqual([a.line('SL').state, a.line('SL').price, s.planner.snapshot().changes.length], ['normal', 1.095, 0])
})

test('discarding and Escape put everything back', async () => {
  const s = setup([], [limit()])
  const a = s.chart('EURUSD', 'a')
  const drag = a.line('Kauf').drag!
  drag.onMove!(1.082, shift)
  assert.deepEqual([a.line('SL').price, a.line('TP').price], [1.072, 1.102])
  // Shift can come and go while the pointer rests.
  drag.onMove!(1.082, plain)
  assert.deepEqual([a.line('SL').price, a.line('TP').price], [1.07, 1.1])
  drag.onMove!(1.082, shift)
  drag.onCancel!()
  assert.deepEqual([a.line('Kauf').price, a.line('SL').price, a.line('TP').price], [1.08, 1.07, 1.1])
  await drag.onDrop(1.082, shift)
  assert.deepEqual([a.line('Kauf').price, a.line('SL').price, a.line('TP').price], [1.082, 1.072, 1.102])
  s.planner.discard('8')
  assert.deepEqual([a.line('Kauf').price, a.line('SL').price, a.line('SL').state], [1.08, 1.07, 'normal'])
  assert.equal(s.sent.length, 0)
})

test('several lines go out as one change', async () => {
  const s = setup([], [limit()])
  const a = s.chart('EURUSD', 'a')
  await a.line('SL').drag!.onDrop(1.0705, plain)
  await a.line('TP').drag!.onDrop(1.12, plain)
  // With Shift the distance counts from where the lines are now.
  await a.line('Kauf').drag!.onDrop(1.0805, shift)
  assert.ok(!a.part('SL', 'send') && !a.part('TP', 'send'))
  a.part('Kauf', 'send')!.onClick!()
  assert.deepEqual(s.sent, [{ modify: '8', to: { price: 1.0805, sl: 1.071, tp: 1.1205 } }])
})

test('stop loss and take profit come out of the line', async () => {
  const s = setup([position({ sl: null })])
  const [a, b] = [s.chart('EURUSD', 'a'), s.chart('EURUSD', 'b')]
  const pull = a.part('Kauf', 'sl')!.pull!
  assert.ok(a.part('Kauf', 'tp')!.pull)
  assert.match(pull.onMove!(1.09, plain) as string, /^SL 1,09000 · 100 Pips · /)
  // The chart draws the line that is being pulled itself.
  assert.equal(a.labels().length, 1)
  const done = pull.onDrop(1.09, plain)
  // It has to be there before the promise ends.
  assert.equal(a.line('SL').price, 1.09)
  assert.equal(b.line('SL').price, 1.09)
  assert.ok(!a.part('Kauf', 'sl'))
  await done
  a.part('SL', 'discard')!.onClick!()
  assert.ok(a.part('Kauf', 'sl')!.pull && !a.line('SL'))
})

test('nothing invalid is sent, and dragging tells why', async () => {
  const s = setup([position()])
  s.state.instant = true
  const a = s.chart('EURUSD', 'a')
  assert.match(a.line('SL').drag!.onMove!(1.105, plain) as string, /falsche Seite/)
  assert.match(a.line('SL').drag!.onMove!(1.099, plain) as string, /zu nah/)
  await a.line('SL').drag!.onDrop(1.099, plain)
  assert.deepEqual([s.sent.length, s.planner.latest('EURUSD')!.ready], [0, false])
  await s.planner.confirm('7')
  assert.equal(s.sent.length, 0)
  // The market moved away meanwhile.
  s.state.quote = { bid: 1.11, ask: 1.111, fresh: true }
  await s.planner.confirm('7')
  assert.equal(s.sent.length, 1)
})

test('without confirmation letting go sends, except where it always asks', async () => {
  const cases: [Partial<Position>, 'sl' | 'tp', number | null, boolean, boolean][] = [
    [{}, 'sl', 1.095, true, true],
    [{ tp: 1.12 }, 'tp', null, true, true],
    [{}, 'sl', null, true, false],
    [{ comment: 'bot' }, 'sl', 1.095, true, false],
    [{ comment: null }, 'sl', 1.095, true, false],
    [{}, 'sl', 1.095, false, false],
  ]
  for (const [part, field, to, fresh, sends] of cases) {
    const s = setup([position(part)])
    s.state.instant = true
    s.state.quote = { ...quote, fresh }
    const line = s.chart('EURUSD', 'a').line(field.toUpperCase())
    if (to === null) line.onClose!()
    else await line.drag!.onDrop(to, plain)
    assert.equal(s.sent.length, sends ? 1 : 0, JSON.stringify([part, field, to, fresh]))
    if (!sends) assert.equal(s.planner.snapshot().changes[0]!.phase, 'open')
  }
})

test('the crosses remove, close and delete', async () => {
  const s = setup([position()], [limit(), limit({ ticket: '9', comment: 'bot' })])
  const a = s.chart('EURUSD', 'a')
  a.line('SL Kauf 0,10').onClose!()
  assert.deepEqual([a.line('Stop Loss entfernen').price, a.line('Stop Loss entfernen').state], [1.09, 'draft'])
  a.part('Stop Loss entfernen', 'discard')!.onClick!()
  a.line('Kauf 0,10').onClose!()
  a.line('Kauf Limit').onClose!()
  assert.deepEqual(s.asked.map((x) => [x.what, x.item.ticket]), [['close', '7'], ['cancel', '8']])
  s.state.instant = true
  await Promise.all([s.planner.end('7'), s.planner.end('8'), s.planner.end('8'), s.planner.end('9')])
  assert.deepEqual(s.asked.slice(2).map((x) => [x.what, x.item.ticket]), [['close', '7'], ['cancel', '9']])
  assert.deepEqual(s.sent, [{ cancel: '8' }])
})

test('the server wins, and says so', async () => {
  const s = setup([position()], [limit()])
  const a = s.chart('EURUSD', 'a')
  await a.line('SL Kauf 0,10').drag!.onDrop(1.095, plain)
  s.state.now = 5000
  s.state.portfolio = { ...s.state.portfolio!, positions: [position({ sl: 1.08, volume: 0.05 })] }
  s.change()
  const [c] = s.planner.snapshot().changes
  assert.deepEqual([c!.to, c!.item.sl, c!.at], [{ sl: 1.095 }, 1.08, 5000])
  assert.match(c!.note!, /auf dem Server/i)
  // The pending order was executed. Its price is history, its stops are not.
  await a.line('Kauf Limit').drag!.onDrop(1.082, shift)
  s.state.portfolio = { ...s.state.portfolio!, orders: [], positions: [position({ ticket: '8', sl: 1.07, tp: 1.1 })] }
  s.change()
  const left = s.planner.snapshot()
  assert.deepEqual(left.changes.map((x) => [x.ticket, x.to]), [['8', { sl: 1.072, tp: 1.102 }]])
  assert.match(left.changes[0]!.note!, /ausgeführt/)
  assert.match(left.notices[0]!.text, /#7 gibt es nicht mehr/)
  s.state.portfolio = { ...s.state.portfolio!, accountId: 'b' }
  s.change()
  assert.equal(s.planner.snapshot().changes.length, 0)
})

test('a refusal keeps the draft, an unclear answer ends it', async () => {
  const s = setup([position()])
  const a = s.chart('EURUSD', 'a')
  const move = async () => {
    await a.line('SL').drag!.onDrop(1.095, plain)
    await s.planner.confirm('7')
  }
  s.state.answer = async () => result('rejected', null, 10016)
  await move()
  assert.match(s.planner.snapshot().changes[0]!.note!, /Abgelehnt/)
  s.state.answer = async () => { throw new ApiError('notSent') }
  await s.planner.confirm('7')
  assert.match(s.planner.snapshot().changes[0]!.note!, /nichts gesendet/)
  s.state.answer = async () => { throw new ApiError('program') }
  await s.planner.confirm('7')
  assert.deepEqual([s.planner.snapshot().changes.length, s.reported.length, s.sent.length], [0, 1, 3])
  s.tell(result('unknown'))
  assert.ok(!a.line('SL').drag && !a.line('SL').onClose && !a.line('Kauf').onClose)
  assert.deepEqual(a.labels().map(plainSpaces), ['Kauf 0,10 · 0,00 € · ungeklärt', 'SL · 100 Pips · −100,00 €'])
  await s.planner.drop('7', 'sl', { sl: 1.095 })
  await s.planner.end('7')
  assert.deepEqual([s.planner.snapshot().changes.length, s.asked.length], [0, 0])
  s.tell(result('filled', '1'))
  assert.ok(!a.line('SL').drag)
  s.tell(result('placed'))
  assert.ok(a.line('SL').drag)
})

test('what the server hides is asked in the dialog', () => {
  const s = setup([position({ unknown: { sl: false, tp: true } })])
  const a = s.chart('EURUSD', 'a')
  assert.equal(plainSpaces(a.labels()[0]!), 'Kauf 0,10 · 0,00 € · TP unbekannt')
  assert.equal(a.line('Kauf').parts!.length, 0)
  void a.line('SL').drag!.onDrop(1.095, plain)
  const ask = s.asked[0]!
  assert.ok(ask.what === 'modify')
  assert.deepEqual([ask.start, s.planner.snapshot().changes.length, s.sent.length], [{ sl: 1.095 }, 0, 0])
})

const request: OrderRequest = {
  clientOrderId: 'x', symbol: 'EURUSD', side: 'buy', kind: 'market', volume: 0.1, price: null, stopLimitPrice: null, sl: null, tp: null,
}

test('an unclear order locks new ones, but no changes', async () => {
  const s = setup([position()])
  const c = s.chart('EURUSD', '1')
  s.planner.startOrder('EURUSD', 5, 'buy', 'limit', 1.09)
  assert.ok(c.part('Kauf Limit', 'send') && s.planner.latest('EURUSD')!.ready)
  const free = s.state.portfolio!
  const missing = { ...request, ticket: '9', filled: 0.1, filledPrice: null, at: 1, missing: true }
  const cases: [Partial<Portfolio>, boolean][] = [
    [{ unclear: [{ ...request, at: 1 }] }, true], [{ checking: [missing] }, true], [{ checking: [{ ...missing, missing: false }] }, false],
  ]
  for (const [part, locked] of cases) {
    s.state.portfolio = { ...free, ...part }
    s.change()
    assert.equal(s.planner.latest('EURUSD')!.ready, !locked)
    assert.equal(c.part('Kauf Limit', 'send') === undefined, locked)
    assert.ok(c.part('Kauf Limit', 'discard') && c.line('Kauf Limit').drag, 'the draft itself stays')
    if (locked) await s.planner.sendOrder()
  }
  assert.deepEqual(s.sent, [])
  s.state.portfolio = { ...free, unclear: [{ ...request, at: 1 }] } as Portfolio
  await s.planner.drop(position().ticket, 'sl', { sl: 1.08 })
  assert.ok(s.planner.latest('EURUSD')!.ready)
  await s.planner.confirm(position().ticket)
  assert.equal(s.sent.length, 1)
  s.state.portfolio = free
  s.change()
  await s.planner.sendOrder()
  assert.equal(s.sent.length, 2)
})

test('without a connection or details nothing moves', async () => {
  const s = setup([position()])
  const a = s.chart('EURUSD', 'a')
  const drag = a.line('SL').drag!
  drag.onMove!(1.095, plain)
  s.state.open = false
  s.change()
  assert.deepEqual([s.planner.snapshot().drag, a.line('SL').price, a.line('SL').drag], [null, 1.09, undefined])
  await drag.onDrop(1.095, plain)
  assert.equal(s.planner.snapshot().changes.length, 0)
  s.state.open = true
  s.state.contract = null
  s.change()
  assert.ok(!a.line('SL').drag && !a.part('Kauf', 'tp'))
})

test('a part that disappears while it is pulled leaves nothing behind', () => {
  const s = setup([position({ sl: null })])
  const a = s.chart('EURUSD', 'a')
  a.part('Kauf', 'sl')!.pull!.onMove!(1.09, plain)
  s.state.portfolio = { ...s.state.portfolio!, positions: [] }
  s.change()
  assert.deepEqual([s.planner.snapshot().drag, a.labels()], [null, []])
})

test('news that change nothing leave the lines alone', () => {
  const s = setup([position()])
  const a = s.chart('EURUSD', 'a')
  s.state.portfolio = { ...s.state.portfolio!, balance: 2, positions: [position({ profit: 5 })] }
  s.change()
  assert.equal(a.sets(), 0)
})

// New orders

test('an order begins in the chart and ends up in the form, and the other way round', async () => {
  const s = setup()
  const [a, b] = [s.chart('EURUSD', 'a'), s.chart('EURUSD', 'b')]
  a.emit('menu', { price: 1.09, time: 0, x: 1, y: 2, line: null })
  assert.deepEqual([s.menus[0]!.price, s.menus[0]!.symbol], [1.09, 'EURUSD'])
  s.planner.startOrder('EURUSD', 5, 'buy', 'limit', 1.09012)
  assert.deepEqual([b.line('Kauf Limit 0,01').price, b.line('Kauf').state], [1.09, 'draft'])
  await a.part('Kauf', 'sl')!.pull!.onDrop(1.08, plain)
  await a.part('Kauf', 'tp')!.pull!.onDrop(1.11, plain)
  assert.deepEqual(s.planner.orderFor('EURUSD').text, { volume: '0,01', price: '1,09', limit: '', sl: '1,08', tp: '1,11' })
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,0', volume: '0,05' } })
  assert.deepEqual([a.line('SL').price, a.line('Kauf Limit 0,05').price], [1, 1.09])
  // Half a number is no line, but also no reason to forget the text.
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,' } })
  assert.ok(!a.line('SL'))
  assert.equal(s.planner.latest('EURUSD')!.ready, false)
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,08' } })
  // Past the market it becomes a stop order. With Shift the stops follow.
  assert.match(a.line('Kauf').drag!.onMove!(1.12, shift) as string, /^Kauf Stop 0,05/)
  await a.line('Kauf').drag!.onDrop(1.12, shift)
  assert.deepEqual([a.line('Kauf Stop').price, a.line('SL').price, a.line('TP').price], [1.12, 1.11, 1.14])
  a.part('Kauf', 'send')!.onClick!()
  void s.planner.sendOrder()
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,05' } })
  assert.equal(a.line('Kauf').state, 'waiting')
  const { clientOrderId, ...order } = (s.sent[0] as { place: OrderRequest }).place
  assert.ok(clientOrderId.length > 10)
  assert.deepEqual(order, { symbol: 'EURUSD', side: 'buy', kind: 'stop', volume: 0.05, price: 1.12, stopLimitPrice: null, sl: 1.11, tp: 1.14 })
  await settle()
  assert.deepEqual([s.sent.length, a.labels(), s.planner.orderFor('EURUSD').text.sl], [1, [], ''])
})

test('a market order follows the market until it is dragged away', async () => {
  const s = setup()
  const a = s.chart('EURUSD', 'a')
  s.planner.startOrder('EURUSD', 5, 'sell', 'market')
  assert.equal(a.line('Verkauf Market').price, 1.1)
  s.state.quote = { bid: 1.2, ask: 1.201, fresh: true }
  s.change()
  assert.equal(a.line('Verkauf Market').price, 1.2)
  await a.line('Verkauf').drag!.onDrop(1.19, plain)
  assert.equal(a.line('Verkauf Stop').price, 1.19)
})

test('there is one draft, and the next try after a refusal is a new order', async () => {
  const s = setup()
  const [a, b] = [s.chart('EURUSD', 'a'), s.chart('GBPUSD', 'b')]
  s.planner.startOrder('GBPUSD', 5, 'buy', 'market')
  s.planner.startOrder('EURUSD', 5, 'buy', 'market')
  assert.deepEqual([a.labels().length, b.labels().length], [1, 0])
  s.state.answer = async () => result('rejected', null, 10019)
  await s.planner.sendOrder()
  assert.match(s.planner.snapshot().order.note!, /Guthaben/)
  await s.planner.sendOrder()
  const ids = s.sent.map((x) => (x as { place: OrderRequest }).place.clientOrderId)
  assert.equal(new Set(ids).size, 2)
  s.state.answer = async () => result('unknown', null)
  await s.planner.sendOrder()
  await s.planner.sendOrder()
  assert.deepEqual([s.sent.length, a.labels()], [3, []])
})

// Keys

test('Enter and Escape only mean the plan in the chart that has the focus', () => {
  const key = { key: 'Enter', repeat: false, defaultPrevented: false, ctrlKey: false, altKey: false, metaKey: false, shiftKey: false, isComposing: false }
  const plan = { at: 1000, ready: true }
  const here = { symbol: 'EURUSD', busy: false, now: 1300 }
  assert.equal(meaning(key, plan, here), 'confirm')
  assert.equal(meaning({ ...key, key: 'Escape' }, { at: 1000, ready: false }, { ...here, now: 1001 }), 'discard')
  for (const [k, p, s] of [
    [{ ...key, repeat: true }, plan, here], [{ ...key, defaultPrevented: true }, plan, here], [{ ...key, shiftKey: true }, plan, here],
    [{ ...key, key: 'Escape', defaultPrevented: true }, plan, here], [{ ...key, key: ' ' }, plan, here], [key, null, here],
    [key, { ...plan, ready: false }, here], [key, plan, { ...here, now: 1299 }], [key, plan, { ...here, busy: true }], [key, plan, { ...here, symbol: null }],
  ] as const) assert.equal(meaning(k, p, s), null)
})

test('Enter means what was touched last', async () => {
  const s = setup([position()])
  const a = s.chart('EURUSD', 'a')
  s.planner.startOrder('EURUSD', 5, 'buy', 'market')
  await a.line('SL').drag!.onDrop(1.095, plain)
  assert.equal(s.planner.latest('GBPUSD'), null)
  s.planner.latest('EURUSD')!.confirm()
  assert.ok('modify' in s.sent[0]!)
  s.planner.latest('EURUSD')!.confirm()
  assert.ok('place' in s.sent[1]!)
  assert.equal(s.planner.latest('EURUSD'), null)
})

test('a new position is marked and locked until the server lists it', () => {
  const s = setup([])
  const a = s.chart('EURUSD', 'a')
  s.state.portfolio!.checking = [{
    clientOrderId: 'x', ticket: '7', symbol: 'EURUSD', side: 'buy', kind: 'market', volume: 0.1, price: null, stopLimitPrice: null,
    sl: 1.09, tp: null, filled: 0.1, filledPrice: 1.1, at: 0, missing: false,
  }]
  s.change()
  assert.deepEqual(a.labels().map(plainSpaces), ['Kauf 0,10 · wird geprüft'])
  assert.equal(a.line('Kauf').onClose, undefined)
  assert.deepEqual(a.line('Kauf').parts, [])
  s.state.portfolio = { ...s.state.portfolio!, checking: [], positions: [position()] }
  s.change()
  assert.deepEqual(a.labels().map(plainSpaces), ['Kauf 0,10 · 0,00 €', 'SL · 100 Pips · −100,00 €'])
  assert.notEqual(a.line('Kauf').onClose, undefined)
})

test('uncertain positions keep their plan, but nothing about them is sent', async () => {
  const s = setup([position()])
  const a = s.chart('EURUSD', 'a')
  assert.equal(s.planner.isBusy(), false)
  await s.planner.drop('7', 'sl', { sl: 1.095 })
  assert.equal(s.planner.isBusy(), true)
  s.state.portfolio = { ...s.state.portfolio!, problem: 'unconfirmed' }
  s.change()
  assert.ok(a.labels()[0]!.endsWith('nicht bestätigt'))
  await s.planner.confirm('7')
  s.planner.latest('EURUSD')?.confirm()
  await s.planner.end('7')
  assert.deepEqual([s.sent.length, s.asked.length, s.planner.change('7')?.to.sl], [0, 0, 1.095])
  // A new order may double one that is there and not listed. Its plan stays, too.
  s.planner.startOrder('EURUSD', 5, 'buy', 'market')
  await s.planner.sendOrder()
  s.planner.latest('EURUSD')?.confirm()
  assert.deepEqual([s.sent.length, s.planner.snapshot().order.side, s.planner.latest('EURUSD')?.ready], [0, 'buy', false])
  s.state.portfolio = { ...s.state.portfolio!, problem: null }
  s.change()
  await s.planner.confirm('7')
  await s.planner.sendOrder()
  assert.equal(s.sent.length, 2)
})

test('the real chart pulls a stop out of a position and out of a draft', async () => {
  const s = setup([position({ sl: null, tp: null })])
  for (const name of ['position', 'draft']) {
    if (name === 'draft') s.planner.startOrder('EURUSD', 5, 'buy', 'market')
    const board = new PriceLines({ repaint() {}, round: (price) => Number(price.toFixed(5)) })
    const area = new Area(null, 1)
    Object.assign(area, { height: 1000, min: 1.05, max: 1.15 })
    const id = `real-${name}`
    const drawn: PriceLine[] = []
    s.lines.attach({
      market: { symbol: 'EURUSD', timeframe: 'H1', digits: 5 }, on: () => () => {}, addLine(o: LineOptions) {
        const line = board.add(o) as PriceLine
        drawn.push(line)
        return line
      },
    } as unknown as Chart, id)
    board.paint(canvas, area, { width: 1000, bars: { length: 10 }, x: () => 800 } as unknown as TimeView)
    const field = drawn.flatMap((l) => l.fields).findLast((f) => f.part?.id === 'sl')!
    const at = (y: number) => ({ x: field.rect.x + 3, y, area })
    const start = field.rect.y + 5
    const grip = board.grip(at(start))!
    for (const dy of [20, 60, 120]) grip.move!(at(start + dy))
    const { drag } = s.planner.snapshot()
    assert.ok(drag && drag.to.sl! < 1.091, `${name}: follows the pointer all the way`)
    grip.end!(true)
    await settle()
    assert.equal(s.planner.snapshot().drag, null)
    const sl = name === 'draft' ? s.planner.orderValues().sl : s.planner.change('7')?.to.sl
    assert.equal(sl, drag.to.sl, name)
    if (name === 'position') {
      // Now it has a line of its own, which moves along with the plan.
      board.paint(canvas, area, { width: 1000, bars: { length: 10 }, x: () => 800 } as unknown as TimeView)
      const y = area.y(sl!)
      const line = board.grip({ x: 10, y, area })!
      for (const dy of [10, 30]) line.move!({ x: 10, y: y + dy, area })
      line.end!(true)
      await settle()
      assert.ok(s.planner.change('7')!.to.sl! < sl! - 0.002, 'the line stays where it was let go')
    }
    s.lines.attach(null, id)
    s.planner.discard('7')
  }
})

/** The choices of all accounts, as the page has them. `saved` is what the program was told. */
function choices(accountId: string | null) {
  const account = new Cell<{ accountId: string } | null>(accountId ? { accountId } : null)
  const saved: [string, boolean][] = []
  const s = { fails: false, warned: 0 }
  const instant = new Instant(account, async (...choice) => {
    if (s.fails) throw new Error('disk full')
    saved.push(choice)
  }, () => void s.warned++)
  return { s, instant, saved, use: (id: string | null) => account.set(id ? { accountId: id } : null) }
}

test('sending without a confirmation never comes back by itself', async () => {
  const { s, instant, saved } = choices('a')
  instant.load(['a'])
  assert.equal(instant.value, true)
  await instant.choose(false)
  // After logging out and in again the settings of the start arrive once more.
  instant.load(['a'])
  assert.equal(instant.value, false)
  await instant.choose(true)
  instant.load([])
  assert.deepEqual([instant.value, saved], [true, [['a', false], ['a', true]]])
  s.fails = true
  await instant.choose(false)
  assert.deepEqual([instant.value, s.warned], [false, 1], 'it stays off and says so')
  await instant.choose(true)
  assert.deepEqual([instant.value, s.warned], [false, 1], 'what is not stored does not start')
})

test('sending without a confirmation holds for one account only', async () => {
  const { s, instant, saved, use } = choices(null)
  const heard: boolean[] = []
  instant.subscribe(() => heard.push(instant.value))
  await instant.choose(true)
  assert.deepEqual([instant.now(), saved], [false, []], 'without an account there is nothing to choose')
  use('demo')
  await instant.choose(true)
  use('real')
  assert.deepEqual([instant.value, instant.now()], [false, false])
  use('demo')
  assert.deepEqual([instant.value, instant.now()], [true, true])
  use(null)
  assert.deepEqual([instant.now(), heard], [false, [true, false, true, false]])

  // What is loaded late does not undo a choice, but counts for the others.
  use('real')
  await instant.choose(false)
  instant.load(['real', 'other'])
  assert.equal(instant.value, false)
  use('other')
  assert.equal(instant.value, true)

  // A choice that fails after the account changed is that of the former one.
  use('real')
  s.fails = true
  const choice = instant.choose(true)
  use('other')
  await choice
  assert.equal(instant.value, true)
  use('real')
  assert.equal(instant.value, false)

  // The accounts of the window are new ones after every start.
  s.fails = false
  use('practice:1')
  assert.equal(instant.value, false)
  await instant.choose(true)
  use('practice:2')
  assert.equal(instant.value, true)
  assert.deepEqual(saved, [['demo', true], ['real', false], ['practice:', true]])
})

// Size

test('lots for a risk are rounded down, and without a sound basis there are none', () => {
  const c = { ...contract, tickSize: 0.00001 }
  const risk = { percent: 1, equity: 10_000, side: 'buy' as const, entry: 1.06838, stop: 1.06735, contract: c as Contract | null }
  // 100 € over 103 € for each lot.
  assert.deepEqual(lotsFor(risk), { lots: 0.97 })
  assert.deepEqual(lotsFor({ ...risk, side: 'sell', entry: 1.1, stop: 1.11 }), { lots: 0.1 })
  assert.deepEqual(lotsFor({ ...risk, contract: { ...c, volumeStep: 0.1, volumeMin: 0.1 } }), { lots: 0.9 })
  assert.deepEqual(lotsFor({ ...risk, contract: { ...c, volumeMax: 0.5 } }), { lots: 0.5 })
  // Never raised to the smallest order.
  assert.deepEqual(lotsFor({ ...risk, equity: 100 }), { problem: 'small' })
  const without = [
    [{ percent: null }, 'percent'], [{ percent: NaN }, 'percent'], [{ percent: 101 }, 'percent'], [{ stop: null }, 'stop'], [{ stop: NaN }, 'stop'],
    [{ entry: null }, 'price'], [{ stop: 1.07 }, 'side'], [{ stop: risk.entry }, 'side'], [{ side: 'sell' }, 'side'], [{ equity: null }, 'equity'], [{ equity: -5 }, 'equity'],
    [{ contract: null }, 'value'], [{ contract: { ...c, unitValue: null } }, 'value'], [{ contract: { ...c, volumeStep: null } }, 'value'], [{ contract: { ...c, volumeMin: null } }, 'value'],
  ] as const
  for (const [part, problem] of without) assert.deepEqual(lotsFor({ ...risk, ...(part as Partial<typeof risk>) }), { problem }, JSON.stringify(part))
})

test('the lots of the draft follow its stop loss, and only while the risk decides', async () => {
  const s = setup()
  const a = s.chart('EURUSD', 'a')
  let equity: number | null = 10_000
  const sizer = new Sizer(s.planner, () => equity)
  const volume = () => s.planner.orderFor('EURUSD').text.volume
  sizer.choose(true, 1)
  assert.equal(sizer.value.sized, null)
  s.planner.startOrder('EURUSD', 5, 'buy', 'market')
  // No stop loss: no lots at all, and nothing can be sent.
  assert.deepEqual([volume(), sizer.value.sized, s.planner.latest('EURUSD')!.ready], ['', { problem: 'stop' }, false])
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,091' } })
  assert.deepEqual([volume(), sizer.value.sized], ['0,1', { lots: 0.1 }])
  // While it is dragged too.
  a.line('SL').drag!.onMove!(1.096, plain)
  assert.equal(volume(), '0,2')
  await a.line('SL').drag!.onDrop(1.096, plain)
  assert.deepEqual([volume(), s.planner.latest('EURUSD')!.ready], ['0,2', true])
  // The market comes closer: a little less risk stays, more risk never does.
  s.state.quote = { ...quote, ask: 1.1009 }
  s.change()
  assert.equal(volume(), '0,2')
  s.state.quote = { ...quote, ask: 1.103 }
  s.change()
  assert.equal(volume(), '0,14')
  equity = null
  s.change()
  assert.deepEqual([volume(), sizer.value.sized], ['', { problem: 'equity' }])
  equity = 10_000
  s.change()
  sizer.choose(false, 1)
  s.planner.editOrder('EURUSD', 5, { text: { volume: '0,5', sl: '1,09' } })
  assert.equal(volume(), '0,5')
  assert.equal(s.sent.length, 0)
})

/** A draft out of a template, as in Templates.tsx. The user has 0.03 lots in the form. */
function withTemplate(own: HowMuch, size: HowMuch, volume?: string) {
  const s = setup()
  const sizer = new Sizer(s.planner, () => 10_000)
  const kept: unknown[] = []
  const keep = (on: boolean, percent: number | null) => {
    kept.push([on, percent])
    sizer.choose(on, percent)
  }
  sizer.choose(own.on, own.percent)
  s.planner.editOrder('EURUSD', 5, { text: { volume: '0,03' } })
  const plan = (size: HowMuch, volume?: string) => {
    s.planner.editOrder('EURUSD', 5, { size: { ...size, from: 'Swing' } })
    s.planner.startOrder('EURUSD', 5, 'buy', 'market')
    s.planner.editOrder('EURUSD', 5, { text: { sl: '1,091', ...(volume && { volume }) } })
  }
  plan(size, volume)
  const now = (symbol = 'EURUSD') => [sizer.sizeFor(symbol).on, sizer.sizeFor(symbol).percent, s.planner.orderFor(symbol).text.volume, s.planner.orderFor(symbol).size?.from ?? null]
  return { ...s, sizer, plan, now, kept, keep }
}

test('the size of a template is for one draft, then the choice of the user is back', () => {
  const x = withTemplate({ on: false, percent: 0.5 }, { on: true, percent: 1 })
  assert.deepEqual(x.now(), [true, 1, '0,1', 'Swing'])
  // Changed by hand it is still for this draft, and so is a second template.
  chooseSize(x.planner, 'EURUSD', { on: true, percent: 2 }, x.keep)
  assert.deepEqual(x.now(), [true, 2, '0,2', 'Swing'])
  x.plan({ on: false, percent: 0.5 }, '0,7')
  assert.deepEqual(x.now(), [false, 0.5, '0,7', 'Swing'])
  x.planner.discardOrder()
  assert.deepEqual([x.now(), x.kept], [[false, 0.5, '0,03', null], []], 'the lots of the user too')
  chooseSize(x.planner, 'EURUSD', { on: true, percent: 2 }, x.keep)
  assert.deepEqual(x.kept, [[true, 2]], 'without a template it is for all')
})

test('the risk of a setup is for its draft only, so that later orders need no stop loss', () => {
  const x = withTemplate({ on: false, percent: 1 }, { on: false, percent: 1 })
  x.planner.discardOrder()
  assert.ok(openDraft(x.planner, { symbol: 'EURUSD', digits: 5, side: 'buy', sl: 1.091 }, true))
  x.planner.editOrder('EURUSD', 5, { size: { on: true, percent: 1, from: null } })
  assert.deepEqual(x.now(), [true, 1, '0,1', null])
  x.planner.discardOrder()
  x.planner.startOrder('EURUSD', 5, 'buy', 'market')
  assert.deepEqual([x.now(), x.kept], [[false, 1, '0,03', null], []])
  assert.equal(problemOf(x.planner.checkOrder()), null)
})

test('from the risk to lots without a stop loss there is an order that can be sent', () => {
  const s = setup()
  const sizer = new Sizer(s.planner, () => 10_000)
  sizer.choose(true, 5)
  s.planner.startOrder('EURUSD', 5, 'buy', 'market')
  assert.equal(problemOf(s.planner.checkOrder()), 'volume')
  const kept: unknown[] = []
  chooseLots(s.planner, sizer, 'EURUSD', 5, '0,01', (on, percent) => kept.push([on, percent]))
  assert.deepEqual([s.planner.orderFor('EURUSD').text.volume, problemOf(s.planner.checkOrder()), kept], ['0,01', null, [[false, 5]]])
})

test('the size of a template does not go along to another symbol', () => {
  const x = withTemplate({ on: true, percent: 0.5 }, { on: true, percent: 2 })
  assert.deepEqual(x.now('GBPUSD').slice(0, 2), [true, 0.5], 'nor into the form of it')
  x.planner.startOrder('GBPUSD', 5, 'buy', 'market')
  x.planner.editOrder('GBPUSD', 5, { text: { sl: '1,091' } })
  assert.deepEqual(x.now('GBPUSD'), [true, 0.5, '0,05', null])
})

test('lots typed for another symbol stay while a template is open', () => {
  const x = withTemplate({ on: false, percent: 0.5 }, { on: true, percent: 2 })
  x.planner.editOrder('GBPUSD', 5, { text: { volume: '0,5' } })
  assert.deepEqual(x.now('GBPUSD'), [false, 0.5, '0,5', null])
})

test('a waiting draft of another symbol is told once and stays', () => {
  const s = setup()
  assert.equal(waitsElsewhere(s.planner, 'GBPUSD'), false)
  s.planner.startOrder('EURUSD', 5, 'buy', 'market')
  assert.deepEqual(['EURUSD', 'GBPUSD', 'GBPUSD'].map((x) => waitsElsewhere(s.planner, x)), [false, true, true])
  assert.deepEqual([s.planner.snapshot().notices.length, s.planner.orderFor('EURUSD').side], [1, 'buy'])
  s.planner.discardOrder()
  assert.equal(waitsElsewhere(s.planner, 'GBPUSD'), false)
})

test('lots of the ladder keep the risk of a template out of the own one', () => {
  const x = withTemplate({ on: true, percent: 0.5 }, { on: true, percent: 2 })
  chooseLots(x.planner, x.sizer, 'EURUSD', 5, '0,4', x.keep)
  assert.deepEqual([x.now(), x.kept, x.sizer.own], [[false, 2, '0,4', 'Swing'], [], { on: true, percent: 0.5 }])
  // Without a template the own percent is kept.
  x.planner.discardOrder()
  chooseLots(x.planner, x.sizer, 'EURUSD', 5, '0,4', x.keep)
  assert.deepEqual([x.now(), x.kept], [[false, 0.5, '0,4', null], [[false, 0.5]]])
})

test('the size cannot be changed from the form of another symbol while a draft waits', () => {
  const s = setup()
  const sizer = new Sizer(s.planner, () => 10_000)
  const keep = (on: boolean, percent: number | null) => sizer.choose(on, percent)
  sizer.choose(true, 0.5)
  s.planner.startOrder('EURUSD', 5, 'buy', 'market')
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,091' } })
  const now = () => [sizer.own, s.planner.orderFor('EURUSD').text.volume, s.planner.snapshot().order.symbol]
  const before = [{ on: true, percent: 0.5 }, '0,05', 'EURUSD']
  assert.deepEqual(now(), before)
  chooseSize(s.planner, 'GBPUSD', { on: true, percent: 2 }, keep)
  chooseSize(s.planner, 'GBPUSD', { on: false, percent: 0.5 }, keep)
  chooseLots(s.planner, sizer, 'GBPUSD', 5, '0,4', keep)
  assert.deepEqual([now(), s.planner.snapshot().notices.length], [before, 1])
  chooseSize(s.planner, 'EURUSD', { on: true, percent: 2 }, keep)
  assert.deepEqual(now(), [{ on: true, percent: 2 }, '0,2', 'EURUSD'])
})

test('a click on the ladder does not take the lots of a template', () => {
  const x = withTemplate({ on: false, percent: 0.5 }, { on: false, percent: 0.5 }, '0,7')
  assert.equal(lotsAfter(x.planner, 'EURUSD'), '0,03')
  x.planner.editOrder('EURUSD', 5, { text: { volume: '0,2' } })
  x.planner.startOrder('EURUSD', 5, 'buy', 'market')
  assert.equal(lotsAfter(x.planner, 'EURUSD'), '0,2', 'other lots stay')
})

test('the lots of a template are gone too if the risk is turned off after it', () => {
  const x = withTemplate({ on: true, percent: 0.5 }, { on: false, percent: 0.5 }, '0,7')
  assert.deepEqual(x.now(), [false, 0.5, '0,7', 'Swing'])
  x.planner.discardOrder()
  chooseSize(x.planner, 'EURUSD', { on: false, percent: 0.5 }, x.keep)
  assert.deepEqual(x.now(), [false, 0.5, '0,03', null])
})

test('after a refusal the lots still shrink with the market, and the refusal stays in sight', async () => {
  const s = setup()
  const sizer = new Sizer(s.planner, () => 10_000)
  const order = () => s.planner.snapshot().order
  sizer.choose(true, 1)
  s.planner.startOrder('EURUSD', 5, 'buy', 'market')
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,096' } })
  assert.equal(order().text.volume, '0,2')
  s.state.answer = async () => result('rejected', null, 10019)
  await s.planner.sendOrder()
  s.state.quote = { ...quote, ask: 1.106 }
  s.change()
  assert.deepEqual([order().text.volume, order().note], ['0,1', 'Abgelehnt: Zu wenig Guthaben.'])
  s.state.quote = { ...quote, fresh: false }
  s.change()
  assert.deepEqual([order().text.volume, order().note], ['', 'Abgelehnt: Zu wenig Guthaben.'])
})

test('new lots do not change what Enter means', async () => {
  const s = setup([position({ sl: 1.09 })])
  const sizer = new Sizer(s.planner, () => 10_000)
  const order = () => s.planner.snapshot().order
  sizer.choose(true, 1)
  s.planner.startOrder('EURUSD', 5, 'buy', 'market')
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,096' } })
  s.state.quote = { ...quote, fresh: false }
  s.change()
  assert.equal(order().text.volume, '')
  await s.planner.drop('7', 'sl', { sl: 1.095 })
  const { touched, at } = s.planner.latest('EURUSD')!
  assert.equal(touched, s.planner.change('7')!.touched)
  s.state.now += 5000
  s.state.quote = quote
  s.change()
  assert.equal(order().text.volume, '0,2')
  assert.deepEqual([s.planner.latest('EURUSD')!.touched, s.planner.latest('EURUSD')!.at], [touched, at])
  s.planner.latest('EURUSD')!.confirm()
  assert.deepEqual(s.sent.map((x) => Object.keys(x)[0]), ['modify'])
})

test('a position closes in parts that the broker takes, or as a whole', () => {
  const parts = (volume: number, c: Contract | null = contract) => [25, 50, 75, 100].map((p) => shareOf(volume, p, c))
  assert.deepEqual(parts(1.03), [0.25, 0.51, 0.77, 1.03])
  // The part or the rest would be too small.
  assert.deepEqual(parts(0.01), [null, null, null, 0.01])
  assert.deepEqual(parts(0.02), [null, 0.01, 0.01, 0.02])
  assert.deepEqual(parts(0.3, { ...contract, volumeMin: 0.1, volumeStep: 0.1 }), [null, 0.1, 0.2, 0.3])
  assert.deepEqual(parts(1.03, null), [null, null, null, 1.03])
  for (const wrong of [0, -1, NaN, 0.005, 1.04, 1.025]) assert.equal(isPart(wrong, 1.03, contract), false)
  assert.equal(isPart(1.03, 1.03, null), true)
})

test('buttons and setups only open a draft, also without a confirmation, and never replace another one', () => {
  const s = setup()
  s.state.instant = true
  assert.ok(openDraft(s.planner, { symbol: 'EURUSD', digits: 5, side: 'buy' }))
  assert.deepEqual([s.planner.snapshot().order.side, s.planner.snapshot().order.kind], ['buy', 'market'])
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,09' } })
  // The same symbol changes the direction, another one does not get in the way.
  assert.ok(openDraft(s.planner, { symbol: 'EURUSD', digits: 5, side: 'sell' }))
  assert.equal(s.planner.snapshot().order.text.sl, '1,09')
  const before = s.planner.snapshot().order
  assert.equal(openDraft(s.planner, { symbol: 'GBPUSD', digits: 5, side: 'buy' }), false)
  assert.equal(openDraft(s.planner, { symbol: 'EURUSD', digits: 5, side: 'buy', kind: 'limit', price: 1.09, sl: 1.08 }, true), false)
  assert.equal(s.planner.snapshot().order, before)
  assert.equal(s.planner.snapshot().notices.length, 2)
  s.planner.discardOrder()
  assert.ok(openDraft(s.planner, { symbol: 'EURUSD', digits: 5, side: 'buy', kind: 'limit', price: 1.09, sl: 1.08, tp: 1.12 }, true))
  assert.deepEqual(s.planner.snapshot().order.text, { volume: '0,01', price: '1,09', limit: '', sl: '1,08', tp: '1,12' })
  assert.equal(s.sent.length, 0)
})

test('distances count in pips like the analysis, a sale is not as red as its stop loss', () => {
  assert.equal(distance(-0.00182, 'EURUSD', 5), '18,2 Pips')
  assert.equal(distance(0.01, 'USDJPY.a', 3), '1 Pip')
  assert.equal(distance(0.5, 'XAUUSD', 2), '5 Pips')
  assert.equal(distance(12.5, 'US500', 1), '12,5 Punkte')
  assert.equal(inPips(0.00004, 'EURUSD', 5), '0,4')
  const a = setup([position({ side: 'sell', sl: 1.12 })]).chart('EURUSD', 'a')
  assert.notEqual(a.line('Verkauf').color, a.line('SL').color)
  assert.equal(a.line('Verkauf').filled, true)
})

test('a click for a better stop loss goes out at once, but never for others or together with a draft', async () => {
  const s = setup([position(), position({ ticket: '9', comment: 'bot' })])
  await s.planner.drop('7', 'sl', { sl: 1.095 }, true)
  assert.deepEqual(s.sent, [{ modify: '7', to: { price: null, sl: 1.095, tp: null }, tighter: true }])
  await s.planner.drop('9', 'sl', { sl: 1.095 }, true)
  assert.equal(s.sent.length, 1)
  assert.equal(s.planner.change('9')?.phase, 'open')

  const drafted = setup([position()])
  await drafted.planner.drop('7', 'tp', { tp: 1.12 })
  drafted.state.instant = true
  await drafted.planner.drop('7', 'sl', { sl: 1.095 }, true)
  assert.equal(drafted.sent.length, 0)
  assert.deepEqual(drafted.planner.change('7')?.to, { tp: 1.12, sl: 1.095 })
})

test('fixed lots of a template stay, although the size followed the risk before', async () => {
  const s = setup([])
  const sizer = new Sizer(s.planner, () => 10_000)
  sizer.choose(true, 1)
  s.planner.startOrder('EURUSD', 5, 'buy', 'market')
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,09', tp: '' } })
  sizer.choose(false, 1)
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,08', tp: '', volume: '0,01' } })
  assert.equal(s.planner.snapshot().order.text.volume, '0,01')
  s.planner.editOrder('EURUSD', 5, { text: { sl: '1,07' } })
  assert.equal(s.planner.snapshot().order.text.volume, '0,01')
})

test('an Enter that is held down presses no button that sends', () => {
  const blocked = (key: string, repeat: boolean) => {
    let stopped = false
    onlyFresh({ key, repeat, preventDefault: () => void (stopped = true) })
    return stopped
  }
  assert.deepEqual([blocked('Enter', true), blocked('Enter', false), blocked('Tab', true)], [true, false, false])
})
