import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bars, StudyContent, StudyOptions } from '../chart/api'
import { questions, content, merged, stacked, studiedContent, together } from './draw'
import { ApiError } from '../api'
import { isBare } from '../bare'
import { part } from './layout'
import { compared, finder, hoursOf, partnerOf } from './partners'
import { next } from './study'
import { leadingLag, swingsOf, tell } from './studyWords'
import { addCard, addView, allViews, bringCard, columnsOf, dropCard, foldCard, moveCard, openView, readViews, removeCard, resetView, suggest, suggested } from './views'
import { ideaOf, isPast } from './plan'
import { isGuessed, detailOf, fromShown, own, type Own, ownIds, readOwn, type Shown, standard, toShown, withShown } from './own'
import { limitsDraft, limitsOf, withLimits } from './simulation'
import { alarmFor } from './alarm'
import { readLead, usualLead } from './lead'
import { readHours, usualHours } from './hours'
import { AnalysisStore, follow, readSettings, type Tools, usualRule, readPulse, readSimulated, usualPulse, usualSimulated, readSetup, usualSetup, readReading, usualReading } from './store'
import type { Analysis, Level, Overlays } from './types'
import { directed, moment, noteText, ownWords, say, shortMoment } from './words'

const hour = 3_600_000
const bars = (count: number, first = 0): Bars => ({
  length: count, time: (i: number) => first + i * hour, high: () => 3, low: () => 1,
  find: (t: number) => Math.min(count - 1, Math.floor((t - first) / hour)),
}) as unknown as Bars
const level = (part: Partial<Level>): Level => ({ kind: 'asia', high: true, price: 1, time: 0, state: 'open', reached: null, broken: null, distance: null, ...part })
const overlays = (part: Partial<Overlays> = {}): Overlays => ({
  revision: 'r', symbol: 'X', timeframe: 'H1', end: 9 * hour, averages: [50, 200], ema50: [], ema200: [], vwap: [], sessions: [], levels: [], zones: [], swings: [],
  breaks: [], range: null, rangeFrom: null, ote: null, killzones: null, profile: null, sessionProfile: null, dayFrom: null, dayHigh: null, dayLow: null, ...part,
})
const none = Object.fromEntries(Object.keys(standard).map((k) => [k, false])) as unknown as Shown
/** With the names from before each chart had its own. */
const only = (part: Partial<Shown>, blocks = 5) => fromShown({ ...none, ...part }, blocks)
const tick = () => new Promise((r) => setTimeout(r, 5))

test('settings keep the standard for what they do not know', () => {
  assert.deepEqual(readSettings(undefined).begin, fromShown(standard, 5))
  const s = readSettings({ version: 1, open: false, blocks: 9, shown: { ema: false, vwap: 'x' }, risk: { percent: -1, daily: { value: 5, percent: true } } })
  const shown = toShown(s.begin)
  assert.deepEqual([s.open, shown.blocks, shown.shown.ema, shown.shown.vwap], [false, 5, false, true])
  assert.deepEqual(s.risk, { percent: null, daily: { value: 5, percent: true }, max: null, startBalance: null, spreadLimit: null })
  assert.deepEqual([s.wide, s.views], [false, readViews(undefined)])
  const other = readSettings({ version: 1, wide: true, risk: { spreadLimit: 45 } })
  assert.deepEqual([other.wide, other.risk.spreadLimit], [true, 45])
  // What the user should choose is off, the profile of the day is on.
  assert.deepEqual([standard.premium, standard.profile, standard.sessionProfile, standard.atrBands], [false, true, false, false])
})

test('a new user begins with nothing, and stays so after the first change', () => {
  const s = readSettings(undefined, true)
  assert.deepEqual([s.begin, s.log, allViews(s.views).flatMap((v) => v.cards)], [[], false, []])
  assert.equal(allViews(s.views).length, 5, 'the views are there to be filled')
  const { begin: _, ...older } = JSON.parse(JSON.stringify(s)) as Record<string, unknown>
  assert.deepEqual(readSettings({ version: 1, ...older }, true).begin, [])
  // Somebody from before has never changed a thing, so the file does not tell what was on.
  const before = readSettings({ version: 1, views: { view: 'account', changed: {}, own: [], folded: {} } })
  assert.deepEqual([before.log, before.begin.length, openView(before.views).cards], [true, 9, suggested.account])
})

test('who is new is told by the files', () => {
  assert.equal(isBare({}), true)
  assert.equal(isBare({ analysis: null, layouts: null, pine: null }), true)
  for (const old of [{ analysis: { version: 1 } }, { layouts: { version: 1 } }, { pine: { version: 1 } }]) assert.equal(isBare(old), false)
  assert.equal(isBare({ layouts: { version: 1, bare: true }, pine: { version: 1 } }), true)
})

test('averages stay at their candle, however many the chart has loaded', () => {
  const values = (o: Overlays, b: Bars) => (content(o, { bars: b }, only({ ema: true })).plots![0] as unknown as { values: unknown[] }).values
  const o = overlays({ ema50: [1, 2, 3], ema200: [1, 2, 3], end: 4 * hour })
  assert.deepEqual(values(o, bars(6)), [null, null, 1, 2, 3])
  assert.deepEqual(values(o, bars(6, 3 * hour)), [2, 3], 'the chart begins later')
  assert.deepEqual(content(o, { bars: bars(2) }, only({ ema: true })).plots, [], 'the chart does not know that candle yet')
})

test('only what is switched on is drawn', () => {
  const zone = { kind: 'orderBlock', direction: 'up', top: 2, bottom: 1, time: 0, strength: 7, touches: 0, distance: null } as const
  const o = overlays({ zones: [zone, zone, zone, zone, zone], levels: [level({}), level({ kind: 'previousDay', price: 2 })] })
  const empty = content(o, { bars: bars(10) }, only({}))
  assert.deepEqual([empty.boxes, empty.lines, empty.labels, empty.plots], [[], [], [], []])
  assert.equal(content(o, { bars: bars(10) }, only({ orderBlocks: true }, 3)).boxes!.length, 3)
  assert.deepEqual(content(o, { bars: bars(10) }, only({ previousDay: true })).labels!.map((l) => l.text), ['PDH'])
})

test('what still counts ends at the newest candle', () => {
  const zone = { kind: 'fairValueGap', direction: 'up', top: 2, bottom: 1, time: 0, strength: 7, touches: 0, distance: null } as const
  const o = overlays({
    zones: [zone, { ...zone, kind: 'orderBlock' }], levels: [level({})], range: { high: 3, low: 1, mid: 2, location: null }, rangeFrom: 0,
    dayFrom: 0, dayHigh: 3, dayLow: 1, sessions: [{ kind: 'asia', from: 0, to: 99 * hour, high: 3, low: 1, complete: false }],
  })
  for (const count of [10, 11]) {
    const all = content(o, { bars: bars(count) }, only({ ...standard, premium: true, atrBands: true }))
    assert.deepEqual([all.boxes!.length, all.lines!.length], [5, 4])
    assert.ok(all.boxes!.every((b) => b.extend === 'none' && b.right === (count - 1) * hour))
    assert.ok(all.lines!.every((l) => l.extend === 'none' && l.x2 === (count - 1) * hour))
  }
})

test('profiles lie at the right edge, the session in front of the day', () => {
  const p = { from: 0, to: 1, poc: 1.5, vah: 2, val: 1, bottom: 1, step: 1, rows: [1, 0.5], low: [{ top: 3, bottom: 2 }] }
  const o = overlays({ profile: p, sessionProfile: { kind: 'london', profile: p } })
  const all = content(o, { bars: bars(10) }, only({ profile: true, sessionProfile: true })).histograms!
  assert.deepEqual(all.map((h) => [h.width, h.bars.length, h.marks?.[0]?.label]), [[0.28, 1, undefined], [0.28, 2, 'POC'], [0.14, 1, undefined], [0.14, 2, 'POC LDN']])
  assert.notEqual(all[1]!.bars[0]!.color, all[1]!.bars[1]!.color, 'only the first is in the value area')
  const names = (part: Partial<Shown>) => content(o, { bars: bars(10) }, only(part)).histograms!.flatMap((h) => h.marks ?? []).map((m) => m.label)
  assert.deepEqual(names({ profile: true, sessionProfile: true }), ['POC', 'VAH', 'VAL', 'POC LDN', '', ''])
  assert.deepEqual(names({ sessionProfile: true }), ['POC LDN', 'VAH LDN', 'VAL LDN'])
  assert.deepEqual(names({}), [])
})

test('equal levels share a name', () => {
  const all = merged([level({ price: 1.1 }), level({ kind: 'previousDay', price: 1.1005 }), level({ price: 1, high: false })], 0.001)
  assert.deepEqual(all.map((x) => x.names), ['PDH · Asia H', 'Asia L'])
})

test('views keep what older versions showed, and what the user changes', () => {
  const fresh = readViews({ view: 'gone', changed: { start: ['volume', 'x', 'setup', 'volume'], other: ['setup'] }, own: [{ id: 'a', name: 'Scalp', cards: ['setup'] }, { id: 'a', name: 'twice' }, { id: 'start', name: 'x' }, 3] })
  assert.equal(fresh.view, 'start')
  assert.deepEqual(openView(fresh).cards, ['volume', 'setup'], 'in the order of the user, each once')
  assert.deepEqual(allViews(fresh).map((v) => v.id), ['start', 'orderflow', 'markets', 'statistics', 'account', 'a'])
  assert.deepEqual(readViews(JSON.parse(JSON.stringify(fresh))), fresh)

  let v = addCard(readViews(undefined), 'start', 'execution')
  assert.equal(addCard(v, 'start', 'execution'), v)
  v = moveCard(v, 'start', 'execution', 'setup')
  assert.deepEqual(openView(v).cards, ['execution', 'setup', 'bias', 'liquidity'])
  v = moveCard(v, 'start', 'execution', 'liquidity')
  assert.deepEqual(openView(v).cards, ['setup', 'bias', 'liquidity', 'execution'], 'downwards it goes behind')
  assert.deepEqual(openView(removeCard(v, 'start', 'bias')).cards, ['setup', 'liquidity', 'execution'])
  const emptied = resetView(foldCard(v, 'start', 'bias'), 'start')
  assert.deepEqual([openView(emptied).cards, emptied.folded], [[], {}])
  assert.deepEqual(readViews(JSON.parse(JSON.stringify(emptied))), emptied, 'what was emptied does not come back')
  assert.deepEqual(suggest(emptied, 'start'), { ...readViews(undefined), changed: { ...emptied.changed, start: suggested.start } })

  const own = addView(v, 'mine', '  London-Scalp ')
  assert.deepEqual([own.view, openView(own).name, openView(own).cards], ['mine', 'London-Scalp', []])
  assert.equal(addView(v, 'mine', ' '), v)
  assert.equal(resetView(own, 'mine').view, 'start')
  assert.deepEqual([columnsOf(['setup']), columnsOf(['setup', 'bias', 'rules'])], [[['setup'], []], [['setup'], ['bias', 'rules']]])
})

test('asks one question at a time and passes on the revision', async () => {
  const asked: string[] = []
  const got: unknown[] = []
  const answers = [{ revision: 'a' }, null, { revision: 'b' }]
  const loop = follow(async (r) => (asked.push(r), answers.shift() ?? null), (a) => void got.push(a), () => true, 1)
  // A busy computer takes longer, so wait for the questions and not for a time.
  for (const until = Date.now() + 5000; asked.length < 4 && Date.now() < until;) await tick()
  loop.end()
  const count = asked.length
  assert.deepEqual(asked.slice(0, 4), ['', 'a', 'a', 'b'])
  assert.deepEqual(got.slice(0, 3), [{ revision: 'a' }, null, { revision: 'b' }])
  await tick()
  assert.equal(asked.length, count)
})

function setup(part: Partial<Tools> = {}, before?: unknown) {
  const drawn: StudyContent[] = []
  const saved: unknown[] = []
  const events = new Map<string, (v: unknown) => void>()
  const asked: string[] = []
  const tools: Tools = {
    analysis: async () => null, overlays: async (s) => (asked.push(s), overlays({ ema50: [1], ema200: [1] })), study: async () => ({ tool: 'exposure', result: null }),
    save: async (v) => void saved.push(v), visible: () => true, every: 1000, offset: () => 0, charts: () => ['1', '2'], ...part,
  }
  const store = new AnalysisStore(before, tools, 1)
  const volumes: number[] = []
  const chart = {
    setVolume: (share: number) => void volumes.push(share),
    market: { symbol: 'X', timeframe: 'H1', digits: 5 }, bars: bars(10),
    on: (e: string, f: (v: unknown) => void) => (events.set(e, f), () => void events.delete(e)),
    addStudy: (_: StudyOptions) => ({ draw: (c: StudyContent) => void drawn.push(c), setTitle: () => {}, setStatus() {}, setVisible() {}, remove() {} }),
  }
  return { store, chart, volumes, drawn, saved, asked, events }
}

test('a chart gets its overlays until it closes', async () => {
  const { store, chart, drawn, asked, events } = setup()
  store.attach(chart as never, '1')
  await tick()
  assert.equal(drawn.at(-1)!.plots!.length, 2)
  chart.market = { ...chart.market, symbol: 'Y' }
  events.get('market')!(chart.market)
  assert.deepEqual(drawn.at(-1), { start: 0 }, 'nothing of the old symbol stays')
  await tick()
  assert.deepEqual(asked, ['X', 'Y'])
  store.attach(null, '1')
  assert.equal(events.size, 0)
})

test('nothing switched on, nothing asked', async () => {
  const { store, chart, asked } = setup()
  store.set('1', only({}))
  store.attach(chart as never, '1')
  await tick()
  assert.deepEqual(asked, [])
})

test('rules are stored at once', async () => {
  const { store, saved } = setup()
  await store.change({ risk: { percent: 0.5, daily: null, max: null, startBalance: null, spreadLimit: null } })
  assert.deepEqual((saved[0] as { risk: { percent: number } }).risk.percent, 0.5)
})

test('each card says one thing', () => {
  const a = (part: object) => part as unknown as Analysis
  const bias = (bias: string, location: string) => say.bias(a({ bias: { bias, location, known: 4 } }))
  assert.equal(bias('bullish', 'premium'), 'Bullish, aber Premium.')
  assert.equal(bias('bearish', 'premium'), 'Bearish und im Premium.')
  const setupSays = (checks: [string, boolean | null][], part = {}) =>
    say.setup(a({ data: { spreadOfAtr: 35 }, setup: { state: 'watch', side: 'buy', reasons: [], checks: checks.map(([check, met]) => ({ check, met })), ...part } }))
  assert.equal(setupSays([['sweep', true], ['choch', false]]), 'Long: Sweep erfolgt, CHoCH fehlt.')
  assert.equal(setupSays([['sweep', false], ['zone', true]], { side: 'sell' }), 'Short: es fehlt Sweep eines Hochs.')
  assert.equal(setupSays([], { state: 'noTrade', reasons: ['spread'] }), 'Der Spread frisst 35 % des ATR.')
  assert.equal(directed({ pips: -18, atr: -1.1 }, 'pips'), '18 Pips = 1,1 ATR darunter')
  assert.equal(moment(Date.UTC(2026, 11, 28, 19)), 'Mo. 28.12. 19:00')
  assert.equal(noteText({ time: 0, kind: 'swept', timeframe: null, level: 'asia', high: false, direction: null, price: 1 }), 'Asian Low gesweept')
})

test('a plan becomes a draft, at the market only where it begins', () => {
  const a = (state: string, now: number, part = {}) => ({
    symbol: 'X', digits: 5, price: now, setup: { state, side: 'buy', plan: { entry: 1.1, stop: 1.09, target: 1.12 }, ...part },
  }) as unknown as Analysis
  const rest = { symbol: 'X', digits: 5, side: 'buy', sl: 1.09, tp: 1.12 }
  assert.deepEqual(ideaOf(a('active', 1.1001)), { ...rest, kind: 'market' })
  assert.deepEqual(ideaOf(a('watch', 1.1)), { ...rest, kind: 'market' })
  assert.deepEqual(ideaOf(a('watch', 1.105)), { ...rest, kind: 'limit', price: 1.1 })
  assert.equal(ideaOf(a('none', 1.1, { plan: null })), null)
})

test('a price that went through the entry leaves no plan, for a buy and for a sale', () => {
  const a = (side: string, price: number | null, state = 'watch') => ({
    symbol: 'X', digits: 5, price, setup: { state, side, plan: { entry: 1.1, stop: side === 'buy' ? 1.09 : 1.11, target: side === 'buy' ? 1.12 : 1.08 } },
  }) as unknown as Analysis
  assert.deepEqual([isPast(a('buy', 1.0999)), ideaOf(a('buy', 1.0999))], [true, null])
  assert.deepEqual([isPast(a('sell', 1.1001)), ideaOf(a('sell', 1.1001))], [true, null])
  for (const waits of [a('buy', 1.1001), a('sell', 1.0999)]) assert.deepEqual([isPast(waits), ideaOf(waits)?.kind], [false, 'limit'])
  for (const there of [a('buy', 1.0999, 'active'), a('sell', 1.1001, 'active'), a('buy', 1.1)]) assert.deepEqual([isPast(there), ideaOf(there)?.kind], [false, 'market'])
})

test('events tell the time today and the day before that', () => {
  const now = Date.UTC(2026, 11, 29, 16)
  assert.deepEqual([shortMoment(now - hour, now), shortMoment(now - 20 * hour, now)], ['15:00', '28.12.'])
})

test('names on neighbouring candles are stacked, the swing next to its candle', () => {
  const mark = (index: number, text: string, swing: boolean, high = false) => ({ index, text, swing, high })
  assert.deepEqual(stacked([mark(9, 'LL', true), mark(8, 'PWL Sweep', false), mark(8, 'HH', true, true), mark(20, 'HL', true)]), [
    mark(8, 'HH', true, true), mark(9, 'LL\nPWL Sweep', true), mark(20, 'HL', true),
  ])
})

test('a share stays between nothing and all', () => {
  assert.deepEqual([part(-1, 10), part(5, 10), part(20, 10), part(1, 0)], [0, 0.5, 1, 0])
})

test('what was shown before is on every chart, and nothing else', () => {
  const before = { version: 1, open: true, blocks: 3, shown: { ...standard, ema: false, sessionProfile: true, pools: false, premium: true }, risk: { percent: 0.7, daily: { value: 4, percent: true }, max: null, startBalance: 10_000, spreadLimit: 45 } }
  const s = readSettings(before)
  assert.deepEqual(toShown(s.begin), { shown: before.shown, blocks: 3 })
  assert.deepEqual([s.charts, s.risk], [{}, before.risk])
  assert.ok(s.begin.some((x) => x.id === 'volume'), 'the volume was always there')
  const { store } = setup({}, before)
  for (const id of ['1', 'of a layout', 'new']) assert.deepEqual(store.of(id), s.begin)
  assert.deepEqual(readSettings({ version: 1, shown: none }).begin, [own('volume')], 'all off stays off')
})

test('each old name turns on and off alone', () => {
  for (const name of Object.keys(standard) as (keyof Shown)[]) {
    assert.deepEqual(toShown(only({ [name]: true })).shown, { ...none, [name]: true })
    const all = Object.fromEntries(Object.keys(standard).map((k) => [k, true])) as unknown as Shown
    assert.deepEqual(toShown(withShown(fromShown(all, 5), { [name]: false })).shown, { ...all, [name]: false })
  }
  assert.deepEqual(withShown([{ id: 'levels', hidden: true }], { previousDay: true }), [own('levels', { week: false, equal: false })], 'a hidden one shows only what was asked for')
})

test('a chart has its own indicators, the others keep theirs', async () => {
  const { store, saved, chart, volumes } = setup()
  store.attach(chart as never, '1')
  const before = store.of('2')
  store.remove('1', 'volume')
  store.configure('1', 'ema', { ema200: false })
  store.setVisible('1', 'gaps', false)
  assert.equal(volumes.at(-1), 0)
  assert.deepEqual(store.of('2'), before)
  assert.deepEqual(store.of('new'), store.of('1'), 'a new chart begins like the last one that was changed')
  await tick()
  const again = readSettings(JSON.parse(JSON.stringify(saved.at(-1))))
  assert.deepEqual([again.charts['1'], again.charts['2'], again.begin], [store.of('1'), before, store.of('1')])
  assert.equal(again.charts['1']!.some((x) => x.id === 'volume'), false, 'the volume stays off')
  const old = saved.at(-1) as { version: number; shown: Shown }
  assert.deepEqual([old.version, old.shown.gaps, old.shown.ema], [1, false, true], 'an older version still reads it')
})

test('charts that are gone are not stored', async () => {
  const { store, saved } = setup({ charts: () => ['1'] })
  store.remove('gone', 'ema')
  await tick()
  assert.deepEqual(Object.keys((saved.at(-1) as { charts: object }).charts), ['1'])
})

test('the volume needs no analysis and stays in the replay', async () => {
  const { store, chart, asked, volumes } = setup()
  store.set('1', [own('volume', { height: 30 })])
  store.attach(chart as never, '1')
  store.setPast(true)
  await tick()
  assert.deepEqual([asked, volumes.at(-1)], [[], 0.3])
  store.setVisible('1', null, false)
  assert.equal(volumes.at(-1), 0)
  store.add('1', 'volume')
  assert.deepEqual([volumes.at(-1), store.of('1').length], [0.3, 1], 'adding it again only shows it')
})

test('own indicators are read with care and described in a few words', () => {
  assert.equal(readOwn('x'), null)
  assert.deepEqual(readOwn([{ id: 'ema', inputs: { ema50: false, x: 1, ema200: 'no' } }, { id: 'ema' }, { id: 'toString' }, null, { id: 'volume', hidden: true, inputs: { height: 99 } }]),
    [{ id: 'ema', inputs: { ema50: false } }, { id: 'volume', hidden: true }])
  assert.deepEqual([detailOf(own('ema')), detailOf(own('orderBlocks', { most: 4 }), 'M15'), detailOf(own('levels', { week: false }))], ['Kurz, Lang', 'M15, letzte 4', 'Vortag, Equal'])
  for (const id of ownIds) assert.ok(ownWords.names[id] && detailOf(own(id), 'H1'))
})

test('zones can be limited to strong and untouched ones, with or without a name', () => {
  const zone = (strength: number, touches: number) => ({ kind: 'orderBlock' as const, direction: 'up' as const, top: 2, bottom: 1, time: 0, strength, touches, distance: null })
  const o = overlays({ zones: [zone(3, 0), zone(8, 2), zone(7, 0)] })
  const count = (inputs: Own['inputs']) => { const c = content(o, { bars: bars(10) }, [own('orderBlocks', inputs)]); return [c.boxes!.length, c.labels!.length > 0] }
  assert.deepEqual([count({}), count({ strength: 7 }), count({ untouched: true }), count({ strength: 7, untouched: true, labels: false }), count({ most: 1 })], [[3, true], [2, true], [2, true], [1, false], [1, true]])
})

test('a card keeps its last answer and says that it is old', () => {
  const ready = next<unknown>({ kind: 'loading' }, { tool: 'exposure', result: { basis: 1 } } as never, 5)
  assert.deepEqual(ready, { kind: 'ready', value: { basis: 1 }, at: 5, stale: false })
  assert.deepEqual(next(ready, new Error('x')), { ...ready, stale: true })
  assert.deepEqual(next(ready, { tool: 'exposure', result: null }), { kind: 'few' })
  assert.deepEqual(next({ kind: 'loading' }, new ApiError('notConnected')), { kind: 'failed', code: 'notConnected' })
})

test('symbols are compared with what the broker has', () => {
  const find = finder(['GBPUSD.a', 'EURUSD.a', 'EURUSDT', 'USDX', 'XAUUSD.a', 'XAGUSD.a'])
  assert.equal(find('EURUSD'), 'EURUSD.a', 'not another symbol that begins the same')
  assert.deepEqual(compared('EURUSD.a', find), ['EURUSD.a', 'GBPUSD.a', 'XAUUSD.a'])
  assert.deepEqual([partnerOf('EURUSD.a', find, false), partnerOf('EURUSD.a', find, true), partnerOf('XAUUSD.a', find, false)], ['GBPUSD.a', 'USDX', 'XAGUSD.a'])
  assert.equal(partnerOf('EURUSD', finder(['EURUSD']), true), null)
})

test('the ticks of an hour are compared with the same hour before', () => {
  const bar = (day: number, hour: number, volume: number) => ({ time: day * 86_400 + hour * 3600, open: 1, high: 1, low: 1, close: 1, volume })
  const hours = hoursOf([bar(1, 5, 900), ...Array.from({ length: 20 }, (_, i) => bar(i + 2, 5, i % 2 ? 100 : 200)), bar(22, 5, 300)])
  assert.deepEqual(hours[5], { hour: 5, now: 300, usual: 150 }, 'only the last 20 days')
  assert.deepEqual([hours[6], hoursOf([])], [{ hour: 6, now: null, usual: null }, []])
})

test('the swings of a symbol that runs against the other are named the right way', () => {
  const d = { a: [1, 2], b: [5, 6], aBeyond: true, direction: 'down', from: 0, to: 1 } as const
  const all = (inverse: boolean) => [swingsOf({ ...d, a: [1, 2], b: [5, 6] }, 'a', inverse), swingsOf({ ...d, a: [1, 2], b: [5, 6] }, 'b', inverse)]
  assert.deepEqual(all(false), ['höheres Hoch', 'höheres Hoch'])
  assert.deepEqual(all(true), ['höheres Hoch', 'höheres Tief'])
  assert.equal(tell.risk(13.4, 'daily'), '13 % Risiko, das Tageslimit zu reißen.')
})

const hourly = { market: { digits: 5 }, bars: { length: 30, time: (i: number) => (20 + i) * hour, high: () => 2, low: () => 1, find: (t: number) => Math.min(29, Math.floor(t / hour) - 20) } } as never
const answer = (tool: string, result: unknown) => ({ tool, result }) as never

test('the delta is dashed where it was guessed, and begins anew each day', () => {
  const bars = [[22, 5], [23, 8], [24, 1], [25, 3], [26, 7]].map(([h, cumulative]) => ({ time: h! * hour, cumulative }))
  const { plots } = studiedContent(own('delta'), answer('cumulativeDelta', { bars, recordedSince: 25 * hour }), hourly)
  const [guessed, counted] = plots!.map((p: any) => [p.dash, p.values.slice(2, 7)])
  assert.deepEqual(guessed, ['dashed', [5, 8, 1, null, null]])
  assert.deepEqual(counted, ['solid', [null, null, 1, 3, 7]], 'both parts meet')
  const later = studiedContent(own('delta'), answer('cumulativeDelta', { bars, recordedSince: 24 * hour }), hourly).plots!.map((p: any) => p.values.slice(2, 7))
  assert.deepEqual(later, [[5, 8, null, null, null], [null, null, 1, 3, 7]], 'not across midnight')
  assert.deepEqual(studiedContent(own('delta'), answer('cumulativeDelta', null), hourly), { start: 20 * hour })
})

test('the circles follow their settings', () => {
  const bubbles = [[10, 0.2, 80], [50, 1, 30], [30, 0.6, 60]].map(([ticks, size, up]) => ({ time: 25 * hour, price: 1, ticks, size, up }))
  const draw = (inputs: Record<string, unknown>) => studiedContent(own('dots', inputs), answer('bubbles', { bubbles }), hourly).dots!
  assert.deepEqual(draw({}).map((d) => [Math.round(d.radius), d.text, d.part]), [[19, '', null], [13, '', null], [7, '', null]])
  assert.deepEqual(draw({ from: 20, numbers: true, size: 50 }).map((d) => [d.radius, d.text]), [[9.5, '50'], [6.5, '30']])
  assert.deepEqual(draw({ largest: true, split: true }).map((d) => d.part!.share), [0.3])
})

test('only what is shown asks for its study, and a hidden one stops', async () => {
  const asked: string[] = []
  const { store, chart } = setup({ study: async (q) => (asked.push(q.tool), { tool: q.tool, result: null }) as never })
  store.set('1', [own('sweeps'), own('delta', {}, true)])
  store.attach(chart as never, '1')
  await tick()
  assert.deepEqual(asked, ['sweeps'])
  store.setVisible('1', 'delta', true)
  await tick()
  assert.deepEqual(asked, ['sweeps', 'cumulativeDelta'])
  store.attach(null, '1')
})

test('the anchored average has its bands, and asks anew for another anchor', async () => {
  const drawn = studiedContent(own('anchored', { two: false }), answer('anchoredVwap', { from: 25 * hour, times: [25 * hour, 26 * hour], vwap: [1, 2], deviation: [0, 0.5] }), hourly)
  assert.deepEqual(drawn.plots!.map((p: any) => p.values.slice(5, 7)), [[1, 2], [1, 2.5], [1, 1.5]])
  const both = together([{ start: 0, plots: [drawn.plots![0]!] }, drawn])
  assert.deepEqual(both.fills!.map((f) => [f.from, f.to]), [[2, 3]], 'fills follow their lines')
  assert.deepEqual(own('anchored', { anchor: 'nowhere' }), { id: 'anchored' })
  const asks = (inputs: Record<string, unknown>, news: number | null = null) => questions.anchored('X', 'H1', own('anchored', inputs), usualRule, news)
  assert.deepEqual(asks({ anchor: 'Free', time: 5 }), { tool: 'anchoredVwap', symbol: 'X', timeframe: 'H1', anchor: { at: 'time', time: 5 } })
  assert.deepEqual(asks({ anchor: 'News' }, 7), { tool: 'anchoredVwap', symbol: 'X', timeframe: 'H1', anchor: { at: 'time', time: 7 } })
  assert.deepEqual([asks({ anchor: 'Free' }), asks({ anchor: 'News' })], [null, null])
  const asked: unknown[] = []
  const { store, chart } = setup({ study: async (q) => (asked.push((q as any).anchor), { tool: q.tool, result: null }) as never })
  store.set('1', [own('anchored')])
  store.attach(chart as never, '1')
  await tick()
  store.configure('1', 'anchored', { anchor: 'Asia' })
  store.configure('1', 'anchored', { anchor: 'Asia', one: false })
  await tick()
  assert.deepEqual(asked, [{ at: 'swingLow' }, { at: 'session', session: 'asia' }], 'the bands need no new answer')
  store.attach(null, '1')
})

test('sweeps next to each other share one text, the newest', () => {
  const sweep = (at: number, direction: string, price: number) => ({ time: at * hour, since: (at - 5) * hour, direction, price, extreme: price })
  const drawn = studiedContent(own('sweeps'), answer('sweeps', { sweeps: [sweep(45, 'up', 1.1), sweep(44, 'down', 1.4), sweep(43, 'up', 1.2), sweep(30, 'up', 1.3)] }), hourly)
  assert.equal(drawn.lines!.length, 8, 'each keeps its arrow and its line')
  assert.deepEqual(drawn.labels!.map((l) => l.text), ['Sweep unter 1,10000', 'Sweep über 1,40000', 'Sweep unter 1,30000'])
})

test('only what is guessed and shown is marked as such', () => {
  assert.deepEqual([own('dots'), own('dots', {}, true), own('sweeps'), own('vwap')].map(isGuessed), [true, false, false, false])
})

test('who goes ahead is told with the strength of that shift, not of moving together', () => {
  const lags = [[-2, 0.1], [-1, 0.2], [0, 0.85], [1, 0.3], [2, 0.4]].map(([lag, correlation]) => ({ lag: lag!, correlation: correlation! }))
  assert.deepEqual(leadingLag({ lags, leader: 'a', by: 2 }), { lag: 2, correlation: 0.4 })
  assert.deepEqual(leadingLag({ lags, leader: 'b', by: 1 }), { lag: -1, correlation: 0.2 })
  assert.equal(leadingLag({ lags, leader: 'none', by: 0 })?.lag, 0)
  assert.equal(leadingLag({ lags: [], leader: 'none', by: 0 }), undefined)
})

test('the look of the sentiment survives, and nonsense does not', () => {
  assert.deepEqual(readSettings({ version: 1, sentiment: { only: true, from: 80 } }).sentiment, { only: true, from: 80 })
  for (const sentiment of [undefined, 3, { only: 1, from: 50 }, { from: 101 }]) assert.deepEqual(readSettings({ version: 1, sentiment }).sentiment, { only: false, from: 75 })
})

test('zones can come from several timeframes at once', async () => {
  const zone = (kind: string, strength: number) => ({ kind, direction: 'up', top: 2, bottom: 1, time: 0, strength, touches: 0 }) as never
  const at = (timeframe: string, ...zones: never[]) => ({ ...overlays({ zones }), timeframe }) as Overlays
  const texts = (list: Own[], others: [string, Overlays][] = []) => content(at('H1', zone('orderBlock', 3), zone('fairValueGap', 4)), { bars: bars(10) }, list, new Map(others)).labels!.map((l) => l.text)
  const h4 = at('H4', zone('orderBlock', 8), zone('orderBlock', 7), zone('fairValueGap', 9))
  assert.deepEqual(texts([own('orderBlocks')], [['H4', h4]]), ['OB 3'], 'without a choice that of the chart')
  assert.deepEqual(texts([own('orderBlocks', { frames: 'H4', most: 1 })], [['H4', h4]]), ['OB H4 · 8'])
  assert.equal(content(at('H1', zone('orderBlock', 3)), { bars: bars(10) }, [own('orderBlocks', { frames: 'H1,H4', most: 1 })], new Map([['H4', h4]])).boxes!.length, 2, 'as many from each')
  assert.deepEqual(own('gaps', { frames: 'H4, nonsense,M5' }).inputs, { frames: 'M5,H4' })
  assert.deepEqual(own('gaps', { frames: 'nonsense' }), { id: 'gaps' })

  const asked: string[] = []
  const { store, chart } = setup({ overlays: async (_, timeframe) => (asked.push(timeframe), overlays({})) })
  store.set('1', [own('orderBlocks', { frames: 'M15,H4' }), own('gaps', { frames: 'H4' })])
  store.attach(chart as never, '1')
  await tick()
  const own1 = chart.market.timeframe
  assert.deepEqual([...asked].sort(), [own1, 'H4', 'M15'].filter((x, i, all) => all.indexOf(x) === i).sort(), 'each only once')
  store.attach(null, '1')
})

test('the regime tells its phase only where the candles speak for it', () => {
  const at = 100 * 3_600_000
  const regime = (distinct: boolean, hours: number) => tell.regime({ regime: 'unclear', phases: { now: 'trend', before: 'range', distinct, since: at - hours * 3_600_000, trend: 71, range: 21, highVolatility: 8 } } as never, at)
  assert.deepEqual([regime(true, 3), regime(true, 1), regime(true, 0.5), regime(true, 72)], ['Trend, seit etwa 3 Stunden.', 'Trend, seit etwa einer Stunde.', 'Trend, seit weniger als einer Stunde.', 'Trend, seit etwa 3 Tagen.'])
  assert.equal(regime(false, 3), 'Kein klares Regime.')
  assert.equal(tell.stop(0.66, 'R'), 'Ein Stop bei 0,66 R hätte fast gereicht.')
})

test('the levels of the market pulse are read one by one', () => {
  assert.deepEqual(readPulse(undefined), usualPulse)
  assert.deepEqual(readPulse({ pressure: 80, deviation: 0, speed: '3', sweeps: 5 }), { ...usualPulse, pressure: 80, sweeps: 5 })
  assert.deepEqual(readSettings({ version: 1, pulse: { speed: 4 } }).pulse, { ...usualPulse, speed: 4 })
})

test('the rules of the setup are read as a whole', () => {
  assert.deepEqual(readSetup(undefined), usualSetup)
  const own = readSetup({ weights: { sweep: 0 }, kinds: { rangePlay: false }, active: 9 })
  assert.deepEqual(own, { ...usualSetup, weights: { ...usualSetup.weights, sweep: 0 }, kinds: { ...usualSetup.kinds, rangePlay: false }, active: 9 })
  assert.deepEqual(readSettings({ version: 1, setup: JSON.parse(JSON.stringify(own)) }).setup, own)
  const none = { htfBias: 0, sweep: 0, choch: 0, zone: 0, volume: 0, session: 0 }
  for (const bad of [{ weights: none }, { watch: 8 }, { active: 7.5 }, { weights: { sweep: -1 } }, { recent: 1, active: 9 }, { kinds: { rangePlay: 1 } }, { weights: 3, active: 9 }, 'x']) assert.deepEqual(readSetup(bad), usualSetup)
})

test('what counts as a swing or a zone is read as a whole and goes to the program at once', async () => {
  assert.deepEqual(readReading(undefined), usualReading)
  const own = { ...usualReading, wing: 5, area: 80 }
  assert.deepEqual(readReading({ wing: 5, area: 80 }), own)
  assert.deepEqual(readSettings({ version: 1, reading: JSON.parse(JSON.stringify(own)) }).reading, own)
  for (const bad of [{ wing: 0, area: 80 }, { wing: 5.5 }, { wing: 5, rows: 1 }, { wing: 5, spike: '3' }, { wing: 5, gap: null }, 'x']) assert.deepEqual(readReading(bad), usualReading)

  const order: string[] = []
  const { store, chart } = setup({ save: async () => void order.push('saved'), study: async (q) => (order.push(q.tool), { tool: q.tool, result: null }) as never })
  store.set('1', [{ id: 'sweeps' }])
  store.attach(chart as never, '1')
  await tick()
  order.length = 0
  store.onReading(() => (order.push('held'), () => void order.push('released')))
  await store.change({ reading: own })
  await tick()
  assert.deepEqual(order.slice(0, 4), ['held', 'saved', 'sweeps', 'released'], 'the studies in the chart ask again, but not before it is stored')
  store.attach(null, '1')
})

test('the zone of the entry needs its order', () => {
  const read = (reading: object) => readSettings({ version: 1, reading }).reading
  assert.equal(read({ oteFrom: 50 }).oteFrom, 50)
  for (const bad of [{ oteFrom: 70.5 }, { oteTo: 70 }, { effort: 0.5 }, { busy: 0 }]) assert.deepEqual(read(bad), usualReading)
})

test('leading timeframes are taken whole or not at all, and one has to lead', () => {
  assert.deepEqual(readLead(undefined), usualLead)
  assert.deepEqual(readLead({ m15: true, d1: false }), { m15: true, h1: false, h4: true, d1: false })
  for (const bad of [{ h4: false, d1: false }, { m15: true, h4: 1 }, 'x', null]) assert.deepEqual(readLead(bad), usualLead)
  assert.equal(readSettings({ version: 1, lead: { m15: true } }).lead.m15, true)
})

test('hours of the sessions are taken whole or not at all', () => {
  assert.deepEqual(readHours(undefined), usualHours)
  const newYork = { from: 1200, to: 120 }
  assert.deepEqual(readHours({ newYork }), { ...usualHours, newYork })
  for (const bad of [{ newYork, london: { from: 60, to: 60 } }, { london: { from: 60, to: 1440 } }, { london: { from: 60, to: null } }, { asia: { from: -1, to: null } }, { asia: { from: NaN, to: 5 } }, 'x']) assert.deepEqual(readHours(bad), usualHours)
  // One that is wrong does not take the other with it.
  const read = readSettings({ version: 1, reading: { wing: 0 }, hours: { newYork } })
  assert.deepEqual([read.reading, read.hours], [usualReading, { ...usualHours, newYork }])
})

test('the card of a plugin is kept in a view, and leaves all of them with its plugin', () => {
  const v = bringCard(addCard(addView(readViews(undefined), 'mine', 'Mine'), 'mine', 'setup'), 'plugin:regime')
  assert.deepEqual(openView(v).cards, ['setup', 'plugin:regime'])
  assert.equal(bringCard({ ...v, view: 'start' }, 'plugin:regime').own, v.own, 'it is somewhere already')
  assert.deepEqual(readViews(JSON.parse(JSON.stringify(v))), v)
  assert.deepEqual(openView(dropCard(v, 'plugin:regime')).cards, ['setup'])
  assert.deepEqual(readViews({ own: [{ id: 'a', name: 'A', cards: ['plugin:', 'plugin:../x', 'plugin:ok', 'plugin:ok', 5] }] }).own[0]!.cards, ['plugin:ok'])
})

test('the settings of the simulation are read one by one', () => {
  assert.deepEqual(readSimulated(null), usualSimulated)
  assert.deepEqual(readSimulated({ trades: 'paper', perDay: 6, risk: 1.5, days: 60 }), { trades: 'paper', perDay: 6, risk: 1.5, days: 60 })
  assert.deepEqual(readSimulated({ trades: 'x', perDay: 0.5, risk: 101, days: 251 }), usualSimulated)
})

test('the window of the simulation changes only the limits of the account rules', () => {
  const now = Date.UTC(2026, 11, 30, 12)
  const risk = { percent: null, daily: null, max: null, startBalance: null, spreadLimit: null }
  const empty = limitsDraft(null, 10_000, risk, now)
  const none = limitsOf(empty)
  assert.deepEqual([none.daily, none.max, none.peak], ['', '', false])
  // Without a limit no rules come to be.
  assert.equal(withLimits(empty, none, null, now, null), null)
  const made = withLimits(empty, { ...none, daily: '5', max: '10', peak: true }, null, now, null)
  assert.ok(made && 'profile' in made)
  const { profile } = made
  assert.deepEqual([profile.startBalance, profile.daily?.limit, profile.max?.limit, profile.max?.follows, profile.lock], [10_000, { value: 5, percent: true }, { value: 10, percent: true }, 'equity', false])
  assert.equal(profile.target, null)
  // What the window does not show stays.
  const before = { ...profile, lock: true, openTrades: 3, max: { ...profile.max!, follows: 'dayEnd' as const } }
  const draft = limitsDraft(before, 9_000, risk, now)
  assert.equal(withLimits(draft, limitsOf(draft), before, now, null), null)
  const changed = withLimits(draft, { ...limitsOf(draft), daily: '' }, before, now, null)
  assert.ok(changed && 'profile' in changed)
  assert.deepEqual(changed.profile, { ...before, daily: null })
  const bad = withLimits(draft, { ...limitsOf(draft), max: '200' }, before, now, null)
  assert.ok(bad && 'wrong' in bad && bad.wrong.has('max'))
})

test('the switch in the settings stands for an alarm that there is', () => {
  const spec = { symbol: 'EURUSD', timeframe: 'M15' } as const
  assert.deepEqual(alarmFor('gaps', {}, spec, 5), { kind: 'zones', symbol: 'EURUSD', timeframe: 'M15', digits: 5 })
  assert.deepEqual(alarmFor('dots', { from: 1 }, spec, 5), { kind: 'trades', symbol: 'EURUSD', ticks: 50 })
  assert.deepEqual(alarmFor('dots', { from: 5000 }, spec, 5), { kind: 'trades', symbol: 'EURUSD', ticks: 1000 })
  assert.equal(alarmFor('vwap', {}, spec, 5), null)
  assert.equal(alarmFor('gaps', {}, { symbol: '', timeframe: 'M15' }, 5), null)
})
