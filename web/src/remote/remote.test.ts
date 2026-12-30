import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import type { SymbolInfo } from '../api'
import type { StudyContent } from '../chart/api'
import { Alarms } from '../alarms/store'
import { AnalysisStore } from '../analysis/store'
import { flawsOf, type Paint, plain, type Theme } from '../appearance'
import { theme as chart } from '../chart/view'
import { DeskStore } from '../desk'
import { PineClient, type WorkerLike } from '../pine/client'
import type { Outcome, Prepared, Request, Summary, Tested } from '../pine/protocol'
import { PineStore } from '../pine/store'
import { live } from '../live'
import { asking, dialogOpened, instant, isTrading, menu, planner } from '../trading/ask'
import type { Entry } from '../journal/store'
import { usualHours } from '../analysis/hours'
import { tagger } from '../journal/tags'
import { type Deal, tradesOf } from '../journal/trades'
import type { Diary } from './journal'
import type { Agenda } from '../calendar/news'
import type { Abilities } from '../feeds/store'
import type { View as PluginView } from '../plugins/types'
import type { Finding, Scan } from '../screener/filter'
import { readBook } from '../watchlists/store'
import { commands, readContent, removeAiDrawings, type View } from './commands'

const hour = 3_600_000
const start = 1_700_000_000_000
const bars = (count: number) => ({
  length: count, time: (i: number) => start + i * hour, open: () => 1, high: () => 2, low: () => 0, close: () => 1, volume: () => 5,
  find: (t: number) => Math.min(count - 1, Math.floor((t - start) / hour)),
  packed: () => Float64Array.from(Array.from({ length: count }, (_, i) => [start + i * hour, 1, 2, 0, 1, 5]).flat()),
}) as unknown as View['bars']

const script: Prepared = {
  title: 'RSI', shorttitle: '', overlay: false, precision: null, strategy: false, properties: null,
  inputs: [{ key: 'length', title: 'Länge', type: 'int', defval: 14, min: 1 }, { key: 'mode', title: '', type: 'string', defval: 'a', options: ['a', 'b'] }],
}

/** A window without a page: real stores, invented charts and an engine that always answers the same. */
function open() {
  const worker = (): WorkerLike => {
    const w = {
      onmessage: null as ((e: { data: unknown }) => void) | null, onerror: null, onmessageerror: null, terminate() {},
      postMessage({ id, job }: Request) {
        const outcome: Outcome = job.kind === 'names' ? { kind: 'names', names: [] } : 'source' in job && job.source.includes('bad') ? { kind: 'fault', fault: { line: 3, message: 'kaputt' } }
          : job.kind === 'prepare' ? { kind: 'prepared', prepared: job.source === 'strategy' ? { ...script, strategy: true, properties: {} } : script }
            : job.brief ? { kind: 'scored', summary: { trades: 5, netProfit: job.inputs.length, maxDrawdown: 1 } as Summary }
              : { kind: 'result', result: {
              plots: [], levels: [], fills: [], backgrounds: [], barColors: [], lines: [], boxes: [], labels: [], polylines: [], linefills: [], tables: [],
              warnings: [], alerts: [], logs: [], tested: null as Tested | null,
            } }
        setTimeout(() => w.onmessage?.({ data: { id, outcome } }))
      },
    }
    return w as unknown as WorkerLike
  }
  const desk = new DeskStore(null, { symbol: 'EURUSD', timeframe: 'H1' }, async () => {}, 5)
  const pine = new PineStore(null, desk.charts(), {
    client: new PineClient(worker), searchers: () => [new PineClient(worker), new PineClient(worker)], now: Date.now, save: async () => {}, ring() {}, describe: (f) => f.message, tooMany: '',
  })
  const saved: any[] = []
  const analysis = new AnalysisStore(null, { analysis: async () => null, overlays: async () => null, study: async () => ({ tool: 'exposure', result: null }), save: async (x) => void saved.push(x), visible: () => false, every: 1000, offset: () => 0, charts: desk.charts }, 1)
  const contents = new Map<string, StudyContent>()
  const ranges: number[][] = []
  const charts = new Map<string, View>()
  const sync = () => {
    for (const c of desk.snapshot().scene.charts) {
      if (charts.has(c.id)) continue
      const view = {
        get market() {
          const now = desk.snapshot().scene.charts.find((x) => x.id === c.id) ?? c
          return { symbol: now.symbol, timeframe: now.timeframe, digits: 5 }
        },
        bars: bars(50), complete: true, image: () => 'data:image/png;base64,AAAA',
        showRange: async (from: number, to: number) => ranges.push([from, to]) > 0,
        contentOf: (id: string) => contents.get(id) ?? null,
        on: () => () => {}, load: async () => bars(5), addLine: () => ({ set() {}, remove() {} }),
        addStudy: ({ id }: { id: string }) => ({ id, draw: (x: StudyContent) => contents.set(id, x), setStatus() {}, setTitle() {}, setVisible() {}, remove() {} }),
      }
      charts.set(c.id, view)
      pine.attach(view as never, c.id)
    }
  }
  sync()
  desk.subscribe(sync)
  let book = readBook(null, ['EURUSD'], 'Watchlist')
  const can: Abilities = { quotes: 'yes', candles: 'yes', volume: 'ticks', book: 'unmeasured', orders: 'no', sides: 'no', sentiment: 'no' }
  const agenda: Agenda = { on: true, ask: false, read: 1, failed: false, releases: [60, 120, 180].map((m, i) => ({ at: Date.now() + m * 60_000, title: `T${i}`, currency: ['USD', 'JPY', 'EUR'][i]!, impact: (['high', 'high', 'low'] as const)[i]!, forecast: null, previous: null })) }
  const scan: Scan = { id: 1, state: 'idle', timeframe: null, began: 0, ended: null, total: 0, done: 0, empty: 0, from: 0, findings: [] }
  const scans = {
    snapshot: () => scan,
    read: async () => {},
    start: async (all: string[], timeframe: string) => {
      const findings = all.map((symbol, i): Finding => ({ symbol, time: 0, at: 0, price: 1, change: i, rsi: 20 + 60 * i, atr: null, volume: null, trend: null, above: null, sweep: null, break: null }))
      Object.assign(scan, { state: 'done', timeframe, total: all.length, done: all.length, findings })
    },
  }
  let sounds = 0
  // The real drafts, lines and dialogs of the user, or only the claim that there are some.
  let busy = false
  const info = (name: string): [string, SymbolInfo] => [name, { name, description: '', path: '', digits: 5 }]
  const alarms = new Alarms({
    list: () => desk.snapshot().alarms, save: desk.setAlarms, subscribe: desk.subscribe, quote: () => ({ get: () => null, subscribe: () => () => {} }),
    fresh: () => true, setup: () => () => {}, zones: () => () => {}, candles: () => ({ bars: bars(0), end() {} }), compute: () => () => {},
    spread: () => () => {}, structure: () => () => {}, market: () => () => {}, windows: () => () => {}, trades: () => () => {}, news: () => () => {}, depth: (_, got) => { got(null); return () => {} },
    drawings: desk.tools.store, watch() {}, tell() {}, now: Date.now,
  })
  const deal = (position: string, symbol: string, profit: number, time: number): Deal[] => [
    { ticket: position, position, symbol, side: 'buy', entry: 'in', volume: 0.1, price: 1.1, profit: 0, commission: -1, swap: 0, time, comment: null },
    { ticket: `${position}x`, position, symbol, side: 'sell', entry: 'out', volume: 0.1, price: 1.2, profit, commission: 0, swap: 0, time: time + hour, comment: null },
  ]
  const trades = tradesOf([...deal('1', 'EURUSD', 11, start), ...deal('2', 'GBPUSD', -4, start + 24 * hour), ...deal('3', 'EURUSD', 99, start - 40 * 24 * hour)])
  const entries: Record<string, Entry> = { 1: { note: 'Gut', picture: false, tags: ['withTrend', 'fromTheFuture'], own: [], hidden: [] } }
  const plugins: PluginView = { sandbox: { state: 'ready', python: '3.14.4' }, folder: null, plugins: [{ id: 'a', state: 'unreadable', hash: null, manifest: null, allowed: [] }] }
  const none: Entry = { note: '', picture: false, tags: [], own: [], hidden: [] }
  const journal: Diary = {
    trades: () => trades, entries: () => entries, owner: () => 'a', write: async (_, position, note) => void (entries[position] = { ...none, ...entries[position], note }),
    writeTags: async (_, position, own) => void (entries[position] = { ...none, ...entries[position], own }),
    utc: (time) => time, hours: () => usualHours, tagger: (all) => tagger(all, (time) => time, (p) => entries[p]), now: () => start + 25 * hour,
  }
  const appearance = {
    value: plain, shade: 'dark' as 'dark' | 'light',
    change(theme: Theme | undefined, colors: Partial<Record<Paint, string | null>>) {
      const shade = theme ? (theme === 'light' ? 'light' : 'dark') : this.shade
      const own = Object.fromEntries(Object.entries({ ...this.value.colors[shade], ...colors }).filter(([, c]) => c))
      const base = shade === 'light' ? { background: '#ffffff', text: '#585f66', up: '#067a67', down: '#cf1f30' } : chart
      const flaws = flawsOf({ ...base, ...own })
      if (!flaws.length) [this.value, this.shade] = [{ ...this.value, theme: theme ?? this.value.theme, colors: { ...this.value.colors, [shade]: own } }, shade]
      return flaws
    },
  }
  const table = commands({
    appearance,
    journal,
    desk, pine, analysis, alarms, look: async () => ({ script, lines: ['RSI', 'Signal'] }), symbols: new Map([info('EURUSD'), info('GBPUSD')]), scans, watchlists: () => book, agenda: async () => agenda, sources: async () => ({ mt5: can, capital: { state: 'ready' as const, abilities: { ...can, sentiment: 'yes' as const }, read: 0, withheld: true } }), plugins: async () => plugins,
    setWatchlists: async (next) => void (book = next), chart: (id) => charts.get(id), busy: () => busy || isTrading(),
    account: () => 'broker', past: () => null,
    holds: () => planner.snapshot().drag !== null, onAlerts: () => void sounds++,
  })
  const run = async (name: string, args: object = {}): Promise<any> => JSON.parse(JSON.stringify(await table[name]!(args)))
  const refused = async (name: string, args: object, code: string) => {
    await assert.rejects(async () => table[name]!(args as never), (e: any) => e.code === code, `${name} ${JSON.stringify(args)}`)
  }
  return { desk, pine, analysis, alarms, saved, setBusy: (b: boolean) => void (busy = b), run, refused, table, ranges, sounds: () => sounds }
}

test('nothing here trades, signs in or changes a limit', () => {
  const names = Object.keys(open().table)
  // The program knows exactly the same ones.
  const program = readFileSync('../crates/mcp/src/window.rs', 'utf8').matchAll(/(?:window|call)\("(\w+)"/g)
  assert.deepEqual([...program].map((m) => m[1]).sort(), names.sort())
  // Sets of indicators, not the templates for orders.
  const indicators = ['save_template', 'apply_template', 'delete_template']
  for (const name of names.filter((n) => !indicators.includes(n))) assert.doesNotMatch(name, /order|position|trade|login|logout|trust|limit|polic|stop|allow|plan|template|close|even|trail/)
  // What is sent for the user does not pass the limits of the AI, so it must not even be within reach.
  assert.doesNotMatch(readFileSync('src/remote/commands.ts', 'utf8'), /from '\.\.\/(trading|core\/trade)|api\(/)
})

test('plugins are only listed, nothing here adds, allows or runs one', async () => {
  const { run, table } = open()
  assert.deepEqual(await run('list_plugins'), { canRun: true, sandbox: { state: 'ready', python: '3.14.4' }, plugins: [{ id: 'a', state: 'unreadable', allowed: [] }] })
  assert.deepEqual(Object.keys(table).filter((n) => /plugin/.test(n)), ['list_plugins'])
})

test('the journal tells how it went and takes notes for known trades', async () => {
  const { run, refused, desk } = open()
  const { total, groups, trades } = await run('get_journal', { groupBy: 'symbol' })
  assert.deepEqual([total.trades, total.profit, total.wonPercent], [2, 5, 50])
  assert.deepEqual(groups.map((g: any) => [g.symbol, g.profit]), [['EURUSD', 10], ['GBPUSD', -5]])
  assert.deepEqual(trades.map((x: any) => [x.position, x.note]), [['1', 'Gut'], ['2', '']])
  assert.equal((await run('get_journal', { days: 90 })).total.trades, 3)
  assert.equal((await run('get_journal', { groupBy: 'weekday' })).groups[0].weekday, 'tuesday')
  await refused('get_journal', { days: 0 }, 'invalidArgument')
  assert.deepEqual(trades.map((x: any) => x.tags.includes('withTrend')), [true, false])
  assert.deepEqual((await run('get_journal', { groupBy: 'tag' })).groups.find((g: any) => g.tag === 'withTrend').profit, 10)
  await refused('get_journal', { groupBy: 'x' }, 'invalidArgument')
  assert.equal((await run('set_journal_note', { position: '1', note: 'Zu früh raus' })).before, 'Gut')
  await refused('set_journal_note', { position: '9', note: '' }, 'notFound')
  assert.deepEqual(await run('set_journal_tags', { position: '1', tags: [' Plan  A', 'Plan A'] }), { position: '1', tags: ['Plan A'], before: [] })
  const plan = (await run('get_journal', { groupBy: 'tag' })).groups.find((g: any) => g.tag === 'Plan A')
  assert.deepEqual([plan.profit, plan.without.profit, plan.without.trades], [10, -5, 1])
  await refused('set_journal_tags', { position: '1', tags: ['scalp'] }, 'invalidArgument')
  await refused('set_journal_tags', { position: '9', tags: [] }, 'notFound')
  await run('mark_history', { on: true })
  assert.equal(desk.snapshot().planning.trades, true)
})

test('the theme and its colours change, and a refusal leaves both alone', async () => {
  const { run, refused } = open()
  assert.deepEqual(await run('change_theme', { theme: 'light', up: '#2060ff' }), { theme: 'light', shows: 'light', colors: { up: '#2060ff' } })
  assert.deepEqual(await run('change_theme', { up: 'default', grid: '#eeeeee' }), { theme: 'light', shows: 'light', colors: { grid: '#eeeeee' } })
  await refused('change_theme', { theme: 'pink' }, 'invalidArgument')
  await refused('change_theme', { down: 'red' }, 'invalidArgument')
  await refused('change_theme', { theme: 'dark', background: '#808080', up: '#ffffff' }, 'invalidArgument')
  // Neither the stop nor the target may vanish, also when only the background changes.
  for (const colors of [{ up: '#cf1f30' }, { down: '#ffffff' }, { background: '#0a6f5e' }]) await refused('change_theme', colors, 'invalidArgument')
  assert.deepEqual((await run('get_workspace')).appearance, { theme: 'light', shows: 'light', colors: { grid: '#eeeeee' } })
})

test('charts change like by hand', async () => {
  const { run, refused, desk, ranges } = open()
  const shown = await run('show_chart', { symbol: 'GBPUSD', timeframe: 'M5' })
  assert.deepEqual([shown.loaded, shown.chart.symbol, shown.chart.timeframe, shown.chart.candles.count], [true, 'GBPUSD', 'M5', 50])
  const { charts } = await run('arrange_charts', { grid: '2h', linkTimeframe: true })
  await run('show_chart', { chart: charts[1].id, symbol: 'EURUSD', timeframe: 'H4' })
  const now = await run('get_workspace')
  assert.deepEqual(now.charts.map((c: any) => [c.symbol, c.timeframe, c.active]), [['GBPUSD', 'H4', false], ['EURUSD', 'H4', true]])
  await run('show_range', { from: start, to: start + hour })
  assert.deepEqual(ranges, [[start, start + hour]])
  assert.match((await run('get_chart_image')).image, /^data:image\/png/)

  // Timeframes that the server does not have get one name.
  assert.equal((await run('show_chart', { timeframe: 'M120' })).chart.timeframe, 'H2')
  const compared = await run('compare_symbols', { symbols: ['GBPUSD'] })
  assert.deepEqual([compared.compare, compared.look.scale], [['GBPUSD'], 'percent'])
  assert.equal((await run('compare_symbols', { symbols: [] })).look.scale, 'linear')

  const before = desk.snapshot().scene
  await refused('compare_symbols', { symbols: ['EURUSD'] }, 'invalidArgument')
  await refused('compare_symbols', { symbols: ['NOPE'] }, 'notFound')
  await refused('show_chart', { symbol: 'NOPE' }, 'notFound')
  await refused('show_chart', { timeframe: 'X7' }, 'invalidArgument')
  await refused('show_chart', { chart: 'x', symbol: 'EURUSD' }, 'notFound')
  await refused('arrange_charts', { grid: 'toString' }, 'invalidArgument')
  assert.equal(desk.snapshot().scene, before)
})

test('no chart changes while the user drags or prepares an order', async () => {
  const { run, refused, desk, pine, setBusy, ranges } = open()
  const { id } = await run('save_layout', { name: 'A' })
  const before = desk.snapshot().scene
  setBusy(true)
  await refused('show_chart', { symbol: 'GBPUSD' }, 'notSent')
  await refused('show_range', { from: start, to: start + hour }, 'notSent')
  await refused('arrange_charts', { grid: '2h' }, 'notSent')
  await refused('open_layout', { id }, 'notSent')
  assert.equal(desk.snapshot().scene, before)
  assert.equal(ranges.length, 0)
  // Reading and drawing go on.
  await run('get_workspace')
  await run('draw', { symbol: 'EURUSD', drawings: [{ kind: 'horizontal', points: [{ time: start, price: 1 }] }] })
  setBusy(false)
  await run('show_range', { from: start, to: start + hour })
  await refused('show_range', { from: 2, to: 1 }, 'invalidArgument')

  // Gone before the answer: added all the same, so this is no refusal.
  const adding = run('add_indicator', { script: 'builtin:rsi' })
  pine.remove(pine.snapshot().active.at(-1)!.id)
  await assert.rejects(adding, (e: any) => e.code === undefined)
})

/** Logs in with one position of the user. Returns what the window sends to the program. */
function account() {
  const sent: string[] = []
  const contract = { tickSize: 0.00001, volumeMin: 0.01, volumeMax: 10, volumeStep: 0.01, unitValue: 100_000, stopsDistance: 0, canBuy: true, canSell: true }
  globalThis.fetch = (async (url: string) => {
    sent.push(url.replace('/api/', ''))
    return Response.json(url.endsWith('contract') ? contract : null)
  }) as typeof fetch
  const position = {
    ticket: '7', symbol: 'EURUSD', side: 'buy', volume: 0.1, openPrice: 1.1, sl: 1.09, tp: null, unknown: { sl: false, tp: false },
    profit: 0, swap: 0, comment: 'TU0123456789', unitValue: 10_000,
  }
  live.state.set({ phase: 'online' } as never)
  live.portfolio.set({
    accountId: 'a', currency: 'EUR', balance: 10_000, credit: 0, kind: 'demo', blocked: null, positions: [position], orders: [], unclear: [], checking: [], problem: null,
  } as never)
  return { sent, logout: () => live.portfolio.set(null) }
}

test('the lines, plans and dialogs of the user keep the charts as they are', async () => {
  const { logout } = account()
  const { run, refused, desk } = open()
  const { id } = await run('save_layout', { name: 'A' })
  const { indicator } = await run('add_indicator', { script: 'builtin:rsi' })
  const own = await run('save_script', { name: 'Eigenes', source: 'x' })
  const before = desk.snapshot().scene
  const stays = async (what: string) => {
    assert.equal(isTrading(), true, what)
    const plan = planner.snapshot()
    await refused('show_chart', { symbol: 'GBPUSD' }, 'notSent')
    await refused('show_range', { from: start, to: start + hour }, 'notSent')
    await refused('arrange_charts', { grid: '2h' }, 'notSent')
    await refused('open_layout', { id }, 'notSent')
    assert.equal(desk.snapshot().scene, before, what)
    assert.equal(planner.snapshot(), plan, what)
  }

  planner.setDrag({ key: '7', field: 'sl', to: { sl: 1.095 }, pull: false })
  await stays('a line in the hand')
  // Anything that moves the scale would move the price under the pointer.
  for (const [name, args] of [
    ['add_indicator', { script: 'builtin:rsi' }], ['change_indicator', { id: indicator.id, visible: false }], ['remove_indicator', { id: indicator.id }],
    ['save_script', { id: own.id, name: 'Eigenes', source: 'y' }], ['delete_script', { id: own.id }], ['change_overlays', { page: true }],
  ] as const) await refused(name, args, 'notSent')
  assert.equal((await run('get_workspace')).charts[0].indicators.filter((i: any) => !i.script.startsWith('lumen:')).length, 1)

  await planner.drop('7', 'sl', { sl: 1.095 })
  assert.equal(planner.snapshot().changes.length, 1)
  await stays('a moved line that waits for its confirmation')
  await run('change_indicator', { id: indicator.id, visible: false })
  planner.discard('7')

  planner.editOrder('EURUSD', 5, { side: 'buy' })
  await stays('a draft of an order')
  planner.discardOrder()

  asking.set({ what: 'close', item: live.portfolio.value!.positions[0]! })
  await stays('the dialog to close')
  asking.set(null)
  const closed = dialogOpened()
  await stays('another dialog')
  closed()
  menu.set({} as never)
  await stays('the menu for a new order')
  menu.set(null)

  assert.equal(isTrading(), false)
  await run('show_chart', { symbol: 'GBPUSD' })
  logout()
})

test('an AI can neither switch the confirmation off nor use that the user did', async () => {
  const { sent, logout } = account()
  const { run, table, desk } = open()
  const layout = await run('save_layout', { name: 'A' })
  assert.doesNotMatch(JSON.stringify(desk.snapshot().layouts), /confirm|instant/i)
  for (const on of [false, true]) {
    await instant.choose(on)
    assert.equal(instant.now(), on)
    planner.editOrder('EURUSD', 5, { side: 'buy', text: { volume: '0,01' } })
    await planner.drop('7', 'sl', { sl: null })
    const plan = planner.snapshot()
    assert.equal(plan.changes.length, 1)
    sent.length = 0
    // Every command, with what a clever caller may add.
    const extra = {
      id: layout.id, symbol: 'EURUSD', name: 'B', source: 'x', script: 'builtin:rsi', grid: '1', timeframe: 'H1', from: start, to: start + hour,
      drawings: [{ kind: 'horizontal', points: [{ time: start, price: 1.095 }] }], by: 'ai', page: true, add: ['GBPUSD'],
      withoutConfirmation: true, confirmFreeAccounts: ['a'], instant: true, without: true, confirm: true,
    }
    for (const name of Object.keys(table)) await (async () => table[name]!(structuredClone(extra)))().catch(() => {})
    assert.equal(instant.value, on)
    assert.equal(planner.snapshot(), plan, 'the plans of the user stay as they are')
    assert.deepEqual(sent.filter((x) => /trade|confirmation/.test(x)), [])
    planner.discard('7')
    planner.discardOrder()
    // Nor does anything go out when nothing of the user is in the way.
    assert.equal(isTrading(), false)
    for (const name of Object.keys(table)) await (async () => table[name]!(structuredClone(extra)))().catch(() => {})
    assert.deepEqual([planner.isBusy(), instant.value, sent.filter((x) => /trade|confirmation/.test(x))], [false, on, []])
  }
  await instant.choose(false)
  logout()
})

test('layouts and the watchlist', async () => {
  const { run, refused } = open()
  const { id } = await run('save_layout', { name: ' Morgen ' })
  await run('show_chart', { symbol: 'GBPUSD' })
  assert.equal((await run('open_layout', { id })).charts[0].symbol, 'EURUSD')
  assert.equal((await run('delete_layout', { id })).deleted, 'Morgen')
  await refused('open_layout', { id }, 'notFound')
  assert.deepEqual((await run('change_watchlist', { add: ['GBPUSD', 'EURUSD'] })).watchlist.groups, [{ group: null, symbols: ['EURUSD', 'GBPUSD'] }])
  await refused('change_watchlist', { add: ['NOPE'], remove: ['EURUSD'] }, 'notFound')
  assert.deepEqual((await run('get_workspace')).watchlist, ['EURUSD', 'GBPUSD'])
})

test('drawings of an AI are known as such and go together, those of the user stay', async () => {
  const { run, refused, desk } = open()
  const { store } = desk.tools
  store.commit('EURUSD', [{ id: 'mine', kind: 'horizontal', points: [{ time: start, price: 1 }], text: '', locked: false, color: '#6f9bf2', width: 2, dash: 'solid' }])
  const point = { time: start, price: 1.1 }
  const { drawings } = await run('draw', { symbol: 'EURUSD', drawings: [
    { kind: 'trend', points: [point, { time: start + hour, price: 1.2 }], color: '#ff0000', width: 3, dash: 'dotted' },
    { kind: 'text', points: [point], text: 'Zone' },
  ] })
  assert.deepEqual([drawings[0].by, drawings[0].color, drawings[1].text, drawings[1].width], ['ai', '#ff0000', 'Zone', 2])
  assert.deepEqual((await run('list_drawings', { symbol: 'EURUSD' })).drawings.map((d: any) => d.by), ['user', 'ai', 'ai'])
  // Still known after a restart.
  const again = new DeskStore(JSON.parse(JSON.stringify({ version: 1, drawings: store.toJSON() })), { symbol: 'EURUSD', timeframe: 'H1' }, async () => {})
  assert.equal(removeAiDrawings(again.tools.store), 2)

  await run('change_drawing', { symbol: 'EURUSD', id: drawings[0].id, locked: true, width: 1 })
  assert.deepEqual([store.of('EURUSD')[1]!.locked, store.of('EURUSD')[1]!.width, store.of('EURUSD')[1]!.color], [true, 1, '#ff0000'])
  assert.deepEqual(await run('remove_drawings', { symbol: 'EURUSD', by: 'ai' }), { removed: 2, left: 1 })
  assert.equal(store.of('EURUSD')[0]!.id, 'mine')
  store.undo()
  assert.equal(store.of('EURUSD').length, 3)

  const list = store.of('EURUSD')
  for (const wrong of [
    { kind: 'trend', points: [point] }, { kind: 'nope', points: [point] }, { kind: 'text', points: [point] },
    { kind: 'horizontal', points: [{ time: start / 1000, price: 1 }] }, { kind: 'horizontal', points: [{ time: start, price: null }] },
    { kind: 'horizontal', points: [point], color: 'red' }, { kind: 'horizontal', points: [point], width: 9 },
  ]) await refused('draw', { symbol: 'EURUSD', drawings: [{ kind: 'horizontal', points: [point] }, wrong] }, 'invalidArgument')
  await refused('draw', { symbol: 'NOPE', drawings: [{ kind: 'horizontal', points: [point] }] }, 'notFound')
  await refused('remove_drawings', { symbol: 'EURUSD', ids: ['mine', 'x'] }, 'notFound')
  await refused('change_drawing', { symbol: 'EURUSD', id: 'mine', text: 'x' }, 'invalidArgument')
  assert.equal(store.of('EURUSD'), list)
})

test('indicators are computed, configured and checked', async () => {
  const { run, refused, pine, sounds } = open()
  const { indicator } = await run('add_indicator', { script: 'builtin:rsi', inputs: { length: 21 }, alerts: true })
  assert.deepEqual([indicator.status, indicator.alerts, indicator.inputs[0].value, indicator.inputs[0].default, sounds()], ['ready', true, 21, 14, 1])
  assert.deepEqual(pine.snapshot().active[0]!.inputs, { length: 21 })
  const { id } = indicator
  await refused('change_indicator', { id, inputs: { lenght: 3 } }, 'invalidArgument')
  await refused('change_indicator', { id, inputs: { length: 0 } }, 'invalidArgument')
  await refused('change_indicator', { id, inputs: { length: 2.5 } }, 'invalidArgument')
  await refused('change_indicator', { id, inputs: { mode: 'c' } }, 'invalidArgument')
  const changed = await run('change_indicator', { id, inputs: { length: 14, mode: 'b' }, visible: false, alerts: false })
  assert.deepEqual([changed.indicator.visible, changed.indicator.alerts], [false, false])
  assert.deepEqual(pine.snapshot().active[0]!.inputs, { mode: 'b' })
  assert.equal((await run('get_workspace')).charts[0].indicators.at(-1).id, id)
  // Wrong inputs leave nothing behind.
  await refused('add_indicator', { script: 'builtin:rsi', inputs: { length: 'x' } }, 'invalidArgument')
  assert.equal(pine.snapshot().active.length, 1)
  await run('remove_indicator', { id })
  await refused('get_indicator', { id }, 'notFound')
})

test('a template puts the same indicators with their settings on a chart', async () => {
  const { run, refused, pine, analysis, desk } = open()
  analysis.set(desk.snapshot().active, [])
  await refused('save_template', { name: 'Leer' }, 'invalidArgument')
  const { indicator } = await run('add_indicator', { script: 'builtin:rsi', inputs: { mode: 'b' } })
  const { template } = await run('save_template', { name: ' Mein RSI ' })
  assert.deepEqual([template.name, template.indicators[0].inputs], ['Mein RSI', { mode: 'b' }])
  await run('remove_indicator', { id: indicator.id })
  await run('add_indicator', { script: 'builtin:macd' })
  const { indicators, removed } = await run('apply_template', { id: template.id })
  assert.deepEqual([indicators.map((i: any) => i.script), removed.map((i: any) => i.script)], [['builtin:rsi'], ['builtin:macd']])
  assert.deepEqual(pine.snapshot().active.map((a) => a.inputs), [{ mode: 'b' }])
  assert.equal((await run('save_template', { name: 'mein rsi' })).template.id, template.id, 'an equal name is replaced')
  assert.equal((await run('list_scripts')).templates.length, 1)
  await run('delete_template', { id: template.id })
  await refused('apply_template', { id: template.id }, 'notFound')
  await refused('delete_template', { id: template.id }, 'notFound')
})

test('overlays are switched, the risk rules of the user stay', async () => {
  const { run, refused, analysis, saved, desk } = open()
  const risk = { percent: 1, daily: null, max: null, startBalance: null, spreadLimit: null }
  await analysis.change({ risk })
  const now = await run('change_overlays', { shown: { ema: false, profile: true }, blocks: 3, page: false })
  assert.deepEqual([now.shown.ema, now.shown.profile, now.shown.vwap, now.blocks, now.page], [false, true, true, 3, false])
  await refused('change_overlays', { shown: { risk: true } }, 'invalidArgument')
  await refused('change_overlays', { shown: { toString: true } }, 'invalidArgument')
  await refused('change_overlays', { shown: { ema: 1 } }, 'invalidArgument')
  await refused('change_overlays', { blocks: 9 }, 'invalidArgument')
  const { chart, ...rest } = now
  assert.equal(chart, desk.snapshot().active)
  assert.deepEqual((await run('get_workspace')).overlays, rest)
  desk.setGrid('2h')
  const [first, second] = desk.snapshot().scene.charts.map((c) => c.id) as [string, string]
  const before = analysis.of(first)
  assert.equal((await run('change_overlays', { chart: second, shown: { vwap: false } })).shown.vwap, false)
  assert.deepEqual([analysis.of(first), analysis.of(second).some((x) => x.id === 'vwap')], [before, false], 'the other chart stays')
  await refused('change_overlays', { chart: 'none', shown: { vwap: true } }, 'notFound')
  await new Promise((r) => setTimeout(r, 20))
  assert.deepEqual([saved.at(-1).risk, saved.at(-1).shown.ema], [risk, false])
})

test('the built-in indicators are used like all others, on one chart', async () => {
  const { run, refused, analysis, desk } = open()
  desk.setGrid('2h')
  const [first, second] = desk.snapshot().scene.charts.map((c) => c.id) as [string, string]
  const volume = async (chart: string) => (await run('get_workspace')).charts.find((c: any) => c.id === chart).indicators.find((i: any) => i.script === 'lumen:volume')
  assert.ok((await run('list_scripts')).scripts.some((s: any) => s.id === 'lumen:volume' && s.builtIn))
  const { id } = await volume(first)
  await run('remove_indicator', { id })
  assert.deepEqual([await volume(first), (await volume(second)).visible], [undefined, true])
  await refused('get_indicator', { id }, 'notFound')
  await refused('get_script', { id: 'lumen:volume' }, 'invalidArgument')
  await refused('add_indicator', { script: 'lumen:volume', chart: first, inputs: { height: 99 } }, 'invalidArgument')
  assert.equal(await volume(first), undefined, 'a mistake leaves nothing behind')
  const { indicator } = await run('add_indicator', { script: 'lumen:volume', chart: first, inputs: { height: 30 } })
  assert.deepEqual([indicator.id, indicator.inputs[0].value], [id, 30])
  await refused('add_indicator', { script: 'lumen:volume', chart: first }, 'invalidArgument')
  assert.equal((await run('change_indicator', { id, visible: false })).indicator.visible, false)
  await refused('change_indicator', { id, alerts: true }, 'invalidArgument')
  assert.deepEqual(analysis.of(first).find((x) => x.id === 'volume'), { id: 'volume', hidden: true, inputs: { height: 30 } })
})

test('scripts are written without touching what the user has in the editor', async () => {
  const { run, refused, pine } = open()
  pine.create('Meins')
  const mine = pine.snapshot().open!
  const { id } = await run('save_script', { name: 'Von der KI', source: 'plot(close)' })
  assert.equal(pine.snapshot().open, mine)
  await refused('save_script', { id: mine, name: 'x', source: 'x' }, 'invalidArgument')
  await refused('delete_script', { id: mine }, 'invalidArgument')
  await refused('save_script', { id: 'builtin:rsi', name: 'x', source: 'x' }, 'invalidArgument')

  await run('add_indicator', { script: id })
  const broken = await run('save_script', { id, name: 'Von der KI', source: 'bad' })
  assert.equal(broken.usedBy[0].status, 'error')
  assert.match(broken.usedBy[0].error, /kaputt/)
  assert.equal((await run('delete_script', { id })).deleted.source, 'bad')
  assert.equal(pine.snapshot().active.length, 0)
  assert.equal((await run('get_script', { id: 'builtin:rsi' })).supplied, true)
})

test('what an indicator shows gets times', () => {
  const content = {
    start: start + 2 * hour,
    plots: [{ kind: 'line', title: 'RSI', values: [null, NaN, 55] }, { kind: 'shape', title: 'Auf', location: 'belowbar', text: 'A', marks: [{ bar: 1, price: 0 }] }],
    boxes: [{ left: 0, right: 500, top: 2, bottom: 1, bars: true, text: 'OB' }, { left: 7, right: 9, top: 2, bottom: 1, bars: false, text: '' }],
    tables: [{ columns: 2, rows: 1, cells: [{ text: 'a' }, { text: 'b' }] }],
  } as unknown as StudyContent
  const seen: any = JSON.parse(JSON.stringify(readContent(content, bars(50))))
  assert.deepEqual(seen.plots[0].values, [null, null, 55].map((value, i) => ({ time: start + (2 + i) * hour, value })))
  assert.deepEqual(seen.plots[1].marks, [{ time: start + 3 * hour, text: 'A' }])
  assert.deepEqual(seen.boxes, [{ from: start + 2 * hour, to: null, top: 2, bottom: 1, text: 'OB' }, { from: 7, to: 9, top: 2, bottom: 1 }])
  assert.deepEqual(seen.tables, [[['a', 'b']]])
})

test('an AI searches better inputs of a strategy and changes nothing', async () => {
  const { run, refused, pine } = open()
  const { indicator } = await run('add_indicator', { script: 'builtin:rsi' })
  const { id } = indicator
  await refused('search_inputs', { id, inputs: { length: { from: 2, to: 4, step: 1 } } }, 'invalidArgument')
  await refused('search_inputs', { id: 'nope' }, 'notFound')
  const { id: own } = await run('save_script', { name: 'S', source: 'strategy' })
  const { indicator: made } = await run('add_indicator', { script: own })
  await refused('search_inputs', { id: made.id }, 'notFound')
  for (const inputs of [{}, { nope: { from: 1, to: 2, step: 1 } }, { mode: { from: 1, to: 2, step: 1 } }, { length: { from: 0, to: 2, step: 1 } }, { length: { from: 3, to: 2, step: 1 } }, { length: { from: 1, to: 2, step: 0.5 } }]) {
    await refused('search_inputs', { id: made.id, inputs }, 'invalidArgument')
  }
  const found = await run('search_inputs', { id: made.id, inputs: { length: { from: 2, to: 6, step: 1 } }, goal: 'profit_per_drawdown', min_trades: 1 })
  assert.deepEqual([found.phase, found.total, found.combinations], ['done', 6, 5])
  // The invented engine earns the length.
  assert.deepEqual(found.best.map((x: any) => x.inputs.length), [6, 5, 4, 3, 2])
  assert.equal(found.current.inputs.length, 14)
  assert.equal(pine.snapshot().searches[made.id]!.state.setup.byAi, true)
  assert.deepEqual(pine.snapshot().active.find((a) => a.id === made.id)!.inputs, {})
  assert.deepEqual((await run('search_inputs', { id: made.id })).best, found.best)
  await refused('walk_forward', { id: made.id }, 'notFound')
  await refused('walk_forward', { id: made.id, inputs: { nope: { from: 1, to: 2, step: 1 } } }, 'invalidArgument')
  // The chart has two days.
  await refused('walk_forward', { id: made.id, inputs: { length: { from: 2, to: 6, step: 1 } } }, 'invalidArgument')
})

test('alarms on spread, structure and order book', async () => {
  const { run, refused, alarms } = open()
  for (const wrong of [{ kind: 'spread' }, { kind: 'spread', times: 1 }, { kind: 'structure', timeframe: 'H1', structure: 'x' }, { kind: 'structure', structure: 'choch' }, { kind: 'imbalance', side: 'bid', percent: 50 }]) {
    await refused('add_alarm', { symbol: 'EURUSD', ...wrong }, 'invalidArgument')
  }
  const add = async (alarm: object) => (await run('add_alarm', { symbol: 'EURUSD', ...alarm })).alarm
  assert.equal((await add({ kind: 'spread', times: 2.5 })).name, 'Spread über 2,5× üblich')
  const session = await add({ kind: 'session', session: 'london', note: ' Achtung ', howOften: 'once' })
  assert.deepEqual([session.name, session.note, session.howOften, session.tellsWith.sound], ['London beginnt', 'Achtung', 'once', true])
  assert.equal((await run('change_alarm', { id: session.id, note: '' })).alarm.note, undefined)
  await add({ kind: 'news', minutes: 15 })
  await add({ kind: 'trades', ticks: 50 })
  await add({ kind: 'rule', percent: 80 })
  for (const wrong of [{ kind: 'session', session: 'overlap' }, { kind: 'news', minutes: 0 }, { kind: 'trades', ticks: 1.5 }, { kind: 'rule', percent: 5 }, { kind: 'divergence' }, { kind: 'rule', percent: 80, note: 'x'.repeat(501) }]) {
    await refused('add_alarm', { symbol: 'EURUSD', ...wrong }, 'invalidArgument')
  }
  const { kind, structure, what, name } = await add({ kind: 'structure', timeframe: 'H1', structure: 'choch' })
  assert.deepEqual([kind, structure, what, name], ['structure', 'choch', undefined, 'CHoCH'])
  await add({ kind: 'imbalance', side: 'both', percent: 70 })
  const stop = alarms.start(() => true)
  const listed = await run('list_alarms')
  assert.match(listed.alarms.at(-1).problem, /no market depth/)
  assert.equal(listed.spokenAloud, false)
  stop()
})

test('alarms are set like by hand', async () => {
  const { run, refused, desk, sounds } = open()
  const { alarm } = await run('add_alarm', { kind: 'price', symbol: 'EURUSD', price: 1.23456789, expiresInHours: 2 })
  assert.deepEqual([alarm.kind, alarm.price, alarm.on, sounds()], ['price', 1.23457, true, 1])
  assert.ok(Math.abs(new Date(alarm.expires).getTime() - Date.now() - 7_200_000) < 5000)
  const { drawings } = await run('draw', { symbol: 'EURUSD', drawings: [
    { kind: 'trend', points: [{ time: start, price: 1 }, { time: start + hour, price: 2 }] }, { kind: 'vertical', points: [{ time: start, price: 1 }] },
    { kind: 'text', text: 'x', points: [{ time: start, price: 1 }] },
  ] })
  await refused('add_alarm', { kind: 'drawing', symbol: 'EURUSD', drawing: drawings[0].id }, 'invalidArgument')
  await refused('add_alarm', { kind: 'drawing', symbol: 'EURUSD', drawing: drawings[1].id, timeframe: 'H1' }, 'invalidArgument')
  await refused('add_alarm', { kind: 'drawing', symbol: 'GBPUSD', drawing: drawings[0].id, timeframe: 'H1' }, 'notFound')
  assert.equal((await run('add_alarm', { kind: 'drawing', symbol: 'EURUSD', drawing: drawings[0].id, timeframe: 'H1' })).alarm.name, 'Trendlinie H1 erreicht')
  const rsi = { kind: 'indicator', symbol: 'EURUSD', timeframe: 'H1', script: 'builtin:rsi', plot: 'RSI', when: 'above', than: 70 }
  await refused('add_alarm', { ...rsi, plot: 'x' }, 'invalidArgument')
  await refused('add_alarm', { ...rsi, than: 'RSI' }, 'invalidArgument')
  await refused('add_alarm', { ...rsi, inputs: { length: 0 } }, 'invalidArgument')
  const made = (await run('add_alarm', { ...rsi, inputs: { length: 7 } })).alarm
  assert.deepEqual([made.name, made.inputs], ['RSI H1 steigt über 70', { length: 7 }])
  assert.equal((await run('list_alarms')).alarms.length, 3)
  assert.deepEqual((await run('list_alarms', { symbol: 'GBPUSD' })).alarms, [])
  assert.equal((await run('change_alarm', { id: alarm.id, on: false, expiresInHours: 0 })).alarm.expires, null)
  await run('remove_alarm', { id: alarm.id })
  await refused('remove_alarm', { id: alarm.id }, 'notFound')
  assert.equal(desk.snapshot().alarms.length, 2)
  const note = (await run('add_alarm', { kind: 'drawing', symbol: 'EURUSD', drawing: drawings[2].id })).alarm
  assert.deepEqual([note.kind, note.name], ['drawing', 'Preis erreicht eine Notiz'])
})

test('an AI makes lists with groups and deletes them again', async () => {
  const { run, refused } = open()
  const { watchlist } = await run('change_watchlist', { list: 'Forex', add: ['GBPUSD', 'EURUSD'], group: 'Majors' })
  assert.deepEqual([watchlist.name, watchlist.shown, watchlist.groups], ['Forex', false, [{ group: 'Majors', symbols: ['GBPUSD', 'EURUSD'] }]])
  assert.deepEqual((await run('get_workspace')).watchlist, ['EURUSD'], 'the user still sees their own')
  await run('change_watchlist', { list: 'Forex', remove: ['EURUSD'], show: true })
  assert.deepEqual((await run('get_workspace')).watchlist, ['GBPUSD'])
  await refused('change_watchlist', { add: ['X'] }, 'notFound')
  await run('delete_watchlist', { list: 'Forex' })
  assert.deepEqual((await run('get_workspace')).watchlist, ['EURUSD'])
  await refused('delete_watchlist', { list: 'Watchlist' }, 'invalidArgument')
})

test('an AI searches the markets', async () => {
  const { run, refused } = open()
  const { scan } = await run('start_screener', { timeframe: 'H4', symbols: ['EURUSD', 'GBPUSD'], show: true })
  assert.deepEqual([scan.state, scan.timeframe, scan.total], ['done', 'H4', 2])
  const low = await run('get_screener', { rsiTo: 30 })
  assert.deepEqual([low.matches, low.findings[0].symbol], [1, 'EURUSD'])
  assert.equal((await run('get_screener', { sort: 'rsi', down: true, limit: 1 })).findings[0].symbol, 'GBPUSD')
  await refused('get_screener', { rsiTo: 300 }, 'invalidArgument')
  await refused('get_screener', { signal: 'x' }, 'invalidArgument')
  await refused('start_screener', { timeframe: 'M1' }, 'invalidArgument')
  await refused('start_screener', { timeframe: 'H1', scope: 'Nothing' }, 'notFound')
})

test('an AI hears why it does not get the sentiment', async () => {
  const { broker, capitalCom } = await open().run('get_data_sources')
  assert.deepEqual([broker.abilities.volume, capitalCom.state, capitalCom.lastRead, capitalCom.withheld], ['ticks', 'ready', '1970-01-01T00:00:00.000Z', true])
  assert.match(capitalCom.reason, /terms/)
})

test('an AI reads the economic calendar', async () => {
  const { run, refused } = open()
  const titles = async (args: object) => (await run('get_calendar', args)).releases.map((r: any) => r.title)
  assert.deepEqual([await titles({}), await titles({ symbol: 'EURUSD' }), await titles({ symbol: 'EURUSD', impact: 'low' })], [['T0', 'T1'], ['T0'], ['T0', 'T2']])
  assert.deepEqual([await titles({ currency: 'jpy' }), await titles({ hoursAhead: 1.5 })], [['T1'], ['T0']])
  assert.equal((await run('get_calendar')).releases[0].inMinutes, 60)
  await refused('get_calendar', { impact: 'x' }, 'invalidArgument')
})
