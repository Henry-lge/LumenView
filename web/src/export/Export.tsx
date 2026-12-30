import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import type { AnalysisStore } from '../analysis'
import { type Events, exportedEvents, filtered, longestPeriod } from '../analysis/events'
import type { Dataset, FeatureGroup, SetupTrade, Study } from '../analysis/studies'
import { api, call, type RecordedTick, type SymbolInfo } from '../api'
import { useModal } from '../away'
import { clockFor } from '../chart/zone'
import { type Candle, candleFeed, type Timeframe } from '../core/feed'
import { labelOf, timeframes } from '../feed'
import { stepOf } from '../core/frames'
import { price } from '../format'
import { Icon, type IconName } from '../icons'
import { locale, pick } from '../lang'
import { cotOf, gauges, yields } from '../markets/figures'
import { exported } from '../journal/export'
import { journal } from '../journal/store'
import { type Trade, tradesOfClosed } from '../journal/trades'
import { words as journalWords } from '../journal/words'
import { live, useCell } from '../live'
import { type Mode, venue } from '../practice/venue'
import { type PineStore, usePine } from '../pine'
import { isStrategy } from '../pine/library'
import type { PluginStore } from '../plugins/store'
import { save } from '../share'
import { t } from '../strings'
import { candleTable, datasetAbout, datasetTable, fileOf, type Format, goalOf, mostTicks, pages, type Period, periods, readTicks, setupTable, shownColumns, shownRows, type Table, tickColumns, tickTable } from './data'
import { withForeign } from './foreign'
import { type Added, type Left, loadBars, pineIndicator, pluginIndicator, slug, tested, warmUp, withOwn } from './own'
import { w } from './words'

export type ExportPage = 'candles' | 'ticks' | 'journal' | 'events' | 'statistics' | 'ml'
const icons: Record<ExportPage, IconName> = { candles: 'chart-candlestick', ticks: 'activity', journal: 'notebook-pen', events: 'list', statistics: 'chart-column', ml: 'brain' }
const groups: FeatureGroup[] = ['trend', 'volatility', 'volume', 'time', 'zones', 'orderflow']

interface Props {
  first: ExportPage
  symbol: string
  timeframe: Timeframe
  symbols: Map<string, SymbolInfo>
  analysis: AnalysisStore
  pine: PineStore
  plugins: PluginStore
  /** The active one. Its indicators can go into the table. */
  chart: string
  onClose: () => void
}

const day = 86_400_000
const offset = () => (live.state.value?.clockOffset == null ? null : Math.round(live.state.value.clockOffset / 900) * 900_000)
const count = (n: number) => n.toLocaleString(locale)
const dayOf = (time: number, year: boolean) => {
  const [y, m, d] = new Date(time).toISOString().slice(0, 10).split('-') as [string, string, string]
  return pick(`${d}.${m}.${year ? y : ''}`, `${m}/${d}${year ? `/${y}` : ''}`)
}
const nameOf = ({ from, to }: Period) => w.until(dayOf(from, new Date(from).getUTCFullYear() !== new Date(to).getUTCFullYear()), dayOf(to, true))
const input = (time: number) => new Date(time).toISOString().slice(0, 10)

/** Data as a file. Nothing is written before the button is pressed. */
export function Export({ first, symbol: own, timeframe: frame, symbols, analysis, pine, plugins, chart, onClose }: Props) {
  const box = useModal('[aria-pressed=true]')
  const [page, setPage] = useState(first)
  const [symbol, setSymbol] = useState(own)
  const [timeframe, setTimeframe] = useState(frame)
  const all = useMemo(() => periods(Date.now() + (offset() ?? 0)), [])
  const [period, setPeriod] = useState<Period>(all[0]!)
  const [free, setFree] = useState(false)
  const [format, setFormat] = useState<Format>('csv')
  const [chosen, setChosen] = useState<FeatureGroup[]>(groups.filter((g) => g !== 'orderflow'))
  const [kind, setKind] = useState<'tripleBarrier' | 'return'>('tripleBarrier')
  const { barrier } = useSyncExternalStore(analysis.subscribe, analysis.snapshot)
  const [part, setPart] = useState<number | null>(null)
  const [failed, setFailed] = useState(false)
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => void (alive.current = false)
  }, [])

  const goal = goalOf(kind, barrier)
  // Figures from outside, as far as the user has switched them on or chosen a symbol for them.
  const [withOthers, setWithOthers] = useState(false)
  const reports = cotOf(symbol)
  useEffect(() => {
    if (page !== 'ml') return
    const ends = [yields.follow(), reports.follow(), gauges.follow()]
    return () => ends.forEach((end) => end())
  }, [page, reports])
  const [rates, cot, chosenGauges] = [useCell(yields.cell), useCell(reports.cell), useCell(gauges.cell)]
  const vixSymbol = chosenGauges?.vix && symbols.has(chosenGauges.vix) ? chosenGauges.vix : null
  const others = { yields: rates?.source.on ? rates : null, cot: cot?.source?.on && cot.markets.length > 0 ? cot : null }
  const names = [others.yields && 'US10Y', vixSymbol && 'VIX', others.cot && 'COT'].filter((n) => n !== null)
  const months = timeframe === 'MN1'
  const foreign = async (data: Dataset | null): Promise<Dataset | null> => {
    if (!data || !withOthers || names.length === 0) return data
    const vix = vixSymbol ? await candleFeed.candles(vixSymbol, 'D1', { count: 5000 }) : null
    // The shortest month, so that nothing is known too early.
    return withForeign(data, { ...others, vix }, months ? 28 * day : stepOf(timeframe))
  }
  // The user's own indicators in the active chart, computed anew for what is chosen here.
  const [withScripts, setWithScripts] = useState(false)
  const { active } = usePine(pine)
  useSyncExternalStore(plugins.subscribe, plugins.snapshot)
  const scripts = active.filter((a) => a.chart === chart && a.visible).flatMap(({ script, inputs }) => {
    const x = pine.find(script)
    return x && !isStrategy(x.source) ? [{ name: x.name, column: `pine_${slug(x.id.startsWith('builtin:') ? x.id.slice(8) : x.name)}`, source: x.source, inputs }] : []
  })
  const drawing = plugins.drawing(chart)
  const mineNames = [...scripts.map((x) => x.name), ...drawing.map((x) => x.title)]
  const worker = useRef<{ client: PineStore['engine']['client']; stop: AbortController } | null>(null)
  /** Ends what still computes. */
  const rest = () => {
    worker.current?.stop.abort()
    worker.current?.client.close()
    worker.current = null
  }
  useEffect(() => rest, [])
  const mine = async (data: Dataset | null, whole: boolean): Promise<Added | null> => {
    const last = data?.rows.at(-1)
    if (!data || !last || !withScripts || mineNames.length === 0) return data && { data, left: [], used: [] }
    rest()
    // Workers of its own, so that the charts go on meanwhile. Only the first one is needed.
    const [client, ...others] = pine.engine.searchers?.() ?? []
    others.forEach((x) => x.close())
    if (!client) throw new Error('no worker')
    const stop = new AbortController()
    worker.current = { client, stop }
    const market = { symbol, timeframe, digits: symbols.get(symbol)?.digits ?? 5 }
    const all = [...scripts.map((x) => pineIndicator(client, loadBars, market, x)), ...drawing.map((p) => pluginIndicator(p, market))]
    const count = whole ? data.rows.length + warmUp : tested
    const bars = (await loadBars(symbol, timeframe, last.time / 1000, (b) => b.length >= count)).slice(-count)
    return withOwn(data, all, bars, stop.signal)
  }
  const question = (start: number, rows: number, to = period.to): Study => ({ tool: 'dataset', symbol, timeframe, from: period.from, to, features: chosen, goal, start, count: rows })
  const ask = async (start: number, rows: number, to?: number): Promise<Dataset | null> => {
    const answer = await analysis.once(question(start, rows, to))
    return answer.tool === 'dataset' ? answer.result : null
  }

  // The newest rows, as far as something is chosen.
  const key = page === 'ml' && chosen.length > 0 ? JSON.stringify([question(0, 0), withOthers && names, withScripts && [scripts, drawing.map((p) => [p.id, p.inputs])]]) : null
  const [seen, setSeen] = useState<{ key: string; data: Dataset | null | 'failed'; left: Left[] } | null>(null)
  useEffect(() => {
    if (!key) return
    let wanted = true
    const show = (data: Dataset | null | 'failed', left: Left[] = []) => wanted && setSeen({ key, data, left })
    // Not for each of several quick clicks.
    const timer = setTimeout(() => void ask(0, 1).then((one) => (one ? ask(Math.max(0, one.total - 80), 80) : null)).then(foreign).then((data) => (wanted ? mine(data, false) : null)).then((x) => show(x && x.data, x?.left), () => show('failed')), 250)
    return () => {
      wanted = false
      clearTimeout(timer)
    }
  }, [key])
  const preview = seen?.key === key ? seen!.data : undefined
  const left = page === 'ml' && seen?.key === key ? seen!.left : []

  const candleKey = page === 'candles' ? `${symbol} ${timeframe} ${period.to}` : null
  const [newest, setNewest] = useState<{ key: string; bars: Candle[] | 'failed' } | null>(null)
  useEffect(() => {
    if (!candleKey) return
    let wanted = true
    const show = (bars: Candle[] | 'failed') => wanted && setNewest({ key: candleKey, bars })
    candleFeed.candles(symbol, timeframe, { to: period.to + 1, count: 4 }).then(show, () => show('failed'))
    return () => void (wanted = false)
  }, [candleKey])
  const bars = newest?.key === candleKey ? newest!.bars : undefined

  const setupKey = page === 'statistics' ? JSON.stringify([symbol, timeframe, barrier]) : null
  const [came, setCame] = useState<{ key: string; trades: SetupTrade[] | 'failed' } | null>(null)
  useEffect(() => {
    if (!setupKey) return
    let wanted = true
    const show = (trades: SetupTrade[] | 'failed') => wanted && setCame({ key: setupKey, trades })
    analysis.once({ tool: 'tripleBarrier', symbol, timeframe, ...barrier }).then((got) => show(got.tool === 'tripleBarrier' ? got.result?.trades ?? [] : 'failed'), () => show('failed'))
    return () => void (wanted = false)
  }, [setupKey])
  const trades = came?.key !== setupKey ? undefined : came!.trades === 'failed' ? 'failed' : came!.trades.filter((x) => x.time >= period.from && x.time <= period.to)

  const tickKey = page === 'ticks' ? JSON.stringify([symbol, period]) : null
  const [stored, setStored] = useState<{ key: string; is: { count: number; newest: RecordedTick[] } | 'failed' } | null>(null)
  useEffect(() => {
    if (!tickKey) return
    let wanted = true
    const look = async () => {
      const days = await api.recordedDays(symbol, period.from, period.to + 1)
      const last = days.at(-1)
      // A quarter of an hour is enough for four of them, and quick.
      const newest = last ? (await api.recordedTicks(symbol, last.last - 900_000, last.last + 1)).ticks.slice(-4) : []
      return { count: days.reduce((sum, d) => sum + d.count, 0), newest }
    }
    look().then((is) => wanted && setStored({ key: tickKey, is }), () => wanted && setStored({ key: tickKey, is: 'failed' }))
    return () => void (wanted = false)
  }, [tickKey])
  const ticks = stored?.key === tickKey ? stored!.is : undefined

  // The journal and the events begin with everything.
  const [only, setOnly] = useState('')
  const [frameOnly, setFrameOnly] = useState<Timeframe | ''>('')
  const [source, setSource] = useState<Mode>(venue.mode.value)
  const [notes, setNotes] = useState(false)
  const real = useCell(journal.real)
  const realFailed = useCell(journal.failed)
  const entries = useCell(journal.entries)
  const account = useCell(live.portfolio)
  useCell(venue.portfolio)
  const book = source === 'broker' ? null : venue.closedOf(source)
  const everyTrade = source === 'broker' ? real : tradesOfClosed(book?.closed ?? [])
  const inside = (time: number) => time >= period.from && time <= period.to
  // A replay has a clock of its own.
  const traded = page !== 'journal' ? undefined : everyTrade?.filter((x) => (source === 'replay' || inside(x.closeTime)) && (only === '' || x.symbol === only)) ?? (realFailed ? 'failed' : undefined)

  const eventKey = page === 'events' ? symbol : null
  const [happened, setHappened] = useState<{ key: string; is: Events | 'failed' } | null>(null)
  useEffect(() => {
    if (!eventKey) return
    let wanted = true
    const show = (is: Events | 'failed') => wanted && setHappened({ key: eventKey, is })
    call<Events>('analysis/events', { symbol: eventKey, days: longestPeriod }).then(show, () => show('failed'))
    return () => void (wanted = false)
  }, [eventKey])
  const log = happened?.key !== eventKey ? undefined : happened!.is
  const events = log === undefined || log === 'failed' ? log : filtered(log.events, { kinds: [], timeframe: frameOnly || null, since: period.from }).filter((n) => inside(n.time))

  const utcClock = () => {
    const offset = live.state.value?.clockOffset ?? null
    return offset === null ? null : clockFor('UTC', offset)
  }

  const loadCandles = async (): Promise<Table | null> => {
    let out: Candle[] = []
    for (;;) {
      const got = await candleFeed.candles(symbol, timeframe, { to: out[0]?.time ?? period.to + 1, count: 5000 })
      const more = got.filter((k) => k.time >= period.from && k.closed)
      out = [...more, ...out]
      if (!alive.current) return null
      setPart(Math.min(0.99, (period.to - (got[0]?.time ?? period.from)) / (period.to - period.from)))
      if (more.length < got.length || got.length === 0) break
    }
    return out.length ? candleTable(out, utcClock()) : null
  }

  const write = async () => {
    setFailed(false)
    const keep = (text: string, what: string) => {
      save(new Blob([text], { type: format === 'csv' ? 'text/csv' : 'application/json' }), `${what.replace(/[^\w.-]/g, '_')}_${input(period.from)}_${input(period.to)}.${format}`)
      onClose()
    }
    if (page === 'journal') {
      if (!Array.isArray(traded)) return
      const broker = source === 'broker'
      const text = exported(traded, format, { entries: broker && notes ? entries : null, tags: journal.tagger(everyTrade ?? [], broker), currency: (broker ? account?.currency : book?.currency) ?? '' })
      return keep(text, `${only || 'lumenview'}_journal${broker ? '' : `_${source}`}`)
    }
    if (page === 'events') return Array.isArray(events) ? keep(exportedEvents(symbol, events, format), `${symbol}_${frameOnly && `${frameOnly}_`}events`) : undefined
    setPart(0)
    try {
      let table: Table | null
      let about: Record<string, unknown> = { symbol, timeframe }
      if (page === 'candles') table = await loadCandles()
      else if (page === 'ticks') {
        const got = await readTicks((from, to) => api.recordedTicks(symbol, from, to), period, mostTicks, (done) => {
          if (alive.current) setPart(done)
          return alive.current
        })
        table = got && got.length > 0 ? tickTable(got, utcClock()) : null
        about = { symbol }
      } else if (page === 'statistics') {
        table = Array.isArray(trades) ? setupTable(trades, utcClock()) : null
        about = { ...about, ...barrier }
      } else {
        // A candle that ends meanwhile would split the rows anew.
        const to = preview && preview !== 'failed' ? preview.rows.at(-1)?.time : undefined
        const data = await pages((start) => ask(start, 5000, to), (done) => {
          if (alive.current) setPart(done)
          return alive.current
        })
        const whole = await mine(await foreign(data), true)
        // Only now it turned out that something stays out. The user should know before there is a file.
        if (alive.current && whole && key && whole.left.some((x) => !left.some((l) => l.name === x.name))) return setSeen({ key, data: preview ?? null, left: whole.left })
        table = whole && datasetTable(whole.data.columns, whole.data.rows)
        if (data) about = { ...datasetAbout(symbol, timeframe, data), ...(whole?.used.length && { indicators: whole.used }) }
      }
      if (!alive.current) return
      if (!table) return setFailed(true)
      keep(fileOf(table, format, about), `${symbol}_${{ candles: timeframe, ticks: 'ticks', statistics: `${timeframe}_setups`, ml: `${timeframe}_ml` }[page]}`)
    } catch {
      if (alive.current) setFailed(true)
    } finally {
      if (alive.current) setPart(null)
    }
  }

  const ready = page === 'journal' ? Array.isArray(traded) && traded.length > 0 : page === 'events' ? Array.isArray(events) && events.length > 0 : page === 'candles' ? Array.isArray(bars) && bars.length > 0 : page === 'ticks' ? ticks !== undefined && ticks !== 'failed' && ticks.count > 0 : page === 'statistics' ? Array.isArray(trades) && trades.length > 0 : preview && preview !== 'failed'
  const size = failed || preview === 'failed' || bars === 'failed' || trades === 'failed' || ticks === 'failed' || traded === 'failed' || events === 'failed' ? w.failed
    : page === 'journal' ? (traded === undefined ? w.counting : traded.length === 0 ? (source === 'replay' && !book ? journalWords.noReplay : w.noTrades) : w.size(count(traded.length), 14))
    : page === 'events' ? (events === undefined ? w.counting : events.length === 0 ? w.noEvents : w.size(count(events.length), 8))
    : page === 'candles' ? (bars === undefined ? w.counting : bars.length === 0 ? w.none : w.about(count(roughly(period, timeframe))))
      : page === 'ticks' ? (ticks === undefined ? w.counting : ticks.count === 0 ? w.noTicks : w.size(count(Math.min(ticks.count, mostTicks)), tickColumns))
        : page === 'statistics' ? (trades === undefined ? w.counting : trades.length === 0 ? w.noSetups : w.size(count(trades.length), 9)) : chosen.length === 0 ? w.noFeatures : preview === undefined ? w.counting : preview ? w.size(count(preview.total), preview.columns.length + 5) : w.none

  return (
    <dialog ref={box} className="export" aria-label={w.title} onCancel={onClose}>
      <header>
        <h1>{w.title}</h1>
        <button className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={18} /></button>
      </header>
      <nav aria-label={w.title}>
        {(Object.keys(icons) as ExportPage[]).map((p) => <button key={p} aria-pressed={p === page} disabled={part !== null} onClick={() => { setPage(p); setFailed(false) }}><Icon name={icons[p]} />{w.pages[p]}</button>)}
      </nav>
      <fieldset className="page" disabled={part !== null}>
        <div className="fields">
          <label>{w.symbol}<select value={page === 'journal' ? only : symbol} onChange={(e) => (page === 'journal' ? setOnly : setSymbol)(e.target.value)}>{page === 'journal' && <option value="">{w.all}</option>}{[...symbols.keys()].map((s) => <option key={s}>{s}</option>)}</select></label>
          {page === 'journal' ? (
            <label>{w.source}<select value={source} onChange={(e) => setSource(e.target.value as Mode)}>{(['broker', 'paper', 'replay'] as const).map((m) => <option key={m} value={m}>{journalWords.sources[m]}</option>)}</select></label>
          ) : <label>{w.timeframe}<select value={page === 'events' ? frameOnly : timeframe} disabled={page === 'ticks'} onChange={(e) => (page === 'events' ? setFrameOnly : setTimeframe)(e.target.value as Timeframe)}>{page === 'events' && <option value="">{w.all}</option>}{timeframes.map((x) => <option key={x.name} value={x.name}>{labelOf(x.name)}</option>)}</select></label>}
          <label>{w.period}
            <select disabled={page === 'journal' && source === 'replay'} value={free ? 'own' : String(period.from)} onChange={(e) => {
              setFree(e.target.value === 'own')
              if (e.target.value !== 'own') setPeriod(all.find((p) => String(p.from) === e.target.value)!)
            }}>
              {all.map((p) => <option key={p.from} value={p.from}>{nameOf(p)}</option>)}
              <option value="own">{w.own}</option>
            </select>
          </label>
          <div>{w.format}
            <div className="segments" role="group" aria-label={w.format}>{(['csv', 'json'] as const).map((f) => <button key={f} type="button" aria-pressed={f === format} onClick={() => setFormat(f)}>{f.toUpperCase()}</button>)}</div>
          </div>
        </div>
        {free && (
          <div className="fields own">
            <label>{w.from}<input type="date" value={input(period.from)} max={input(period.to)} onChange={(e) => e.target.value && setPeriod({ ...period, from: Date.parse(e.target.value) })} /></label>
            <label>{w.to}<input type="date" value={input(period.to)} min={input(period.from)} onChange={(e) => e.target.value && setPeriod({ ...period, to: Date.parse(e.target.value) + day - 1 })} /></label>
          </div>
        )}
        {page === 'ml' && (
          <div className="choices">
            <section>
              <h2>{w.features}</h2>
              <div className="groups">
                {groups.map((g) => (
                  <label key={g}><input type="checkbox" checked={chosen.includes(g)} onChange={(e) => setChosen(groups.filter((x) => (x === g ? e.target.checked : chosen.includes(x))))} /><span>{w.groups[g][0]}<small>{w.groups[g][1]}</small></span></label>
                ))}
                <label title={names.length === 0 ? w.foreignOff : undefined}><input type="checkbox" checked={withOthers && names.length > 0} disabled={names.length === 0} onChange={(e) => setWithOthers(e.target.checked)} /><span>{w.foreign[0]}<small>{names.length > 0 ? names.join(', ') : w.foreign[1]}</small></span></label>
                <label title={mineNames.length === 0 ? w.scriptsOff : w.scriptsOn}><input type="checkbox" checked={withScripts && mineNames.length > 0} disabled={mineNames.length === 0} onChange={(e) => setWithScripts(e.target.checked)} /><span>{w.scripts[0]}<small>{mineNames.length > 0 ? `${mineNames.slice(0, 2).join(', ')}${mineNames.length > 2 ? ` +${mineNames.length - 2}` : ''}` : w.scripts[1]}</small></span></label>
              </div>
            </section>
            <section>
              <h2>{w.label}</h2>
              <div className="segments" role="group" aria-label={w.label}>{(['tripleBarrier', 'return'] as const).map((k) => <button key={k} type="button" aria-pressed={k === kind} onClick={() => setKind(k)}>{w.goals[k]}</button>)}</div>
              <dl title={w.where}>
                {kind === 'tripleBarrier' && <div><dt>{w.barriers}</dt><dd>{w.and(price(barrier.profit, 1), price(barrier.stop, 1))}</dd></div>}
                <div><dt>{w.time}</dt><dd>{w.candles(barrier.candles)}</dd></div>
                <div><dt>{w.split}</dt><dd>{w.splitBy}</dd></div>
                <div><dt>{w.gap}</dt><dd>{w.candles(barrier.candles)}</dd></div>
              </dl>
            </section>
          </div>
        )}
        {page === 'journal' && source === 'broker' && <label className="check notes"><input type="checkbox" checked={notes} disabled={!entries} onChange={(e) => setNotes(e.target.checked)} />{w.notes}</label>}
        {page === 'journal' ? <Trades trades={Array.isArray(traded) ? traded.slice(-8) : []} digits={(s) => symbols.get(s)?.digits ?? 5} /> : page === 'events' ? <Happened events={Array.isArray(events) ? events.slice(0, 8) : []} digits={symbols.get(symbol)?.digits ?? 5} /> : page === 'ticks' ? <Ticks ticks={ticks && ticks !== 'failed' ? ticks.newest : []} digits={symbols.get(symbol)?.digits ?? 5} /> : page === 'statistics' ? <Setups trades={Array.isArray(trades) ? trades.slice(0, 8).reverse() : []} digits={symbols.get(symbol)?.digits ?? 5} /> : page === 'ml' ? <Rows data={preview && preview !== 'failed' ? preview : null} /> : <Candles bars={Array.isArray(bars) ? bars : []} digits={symbols.get(symbol)?.digits ?? 5} />}
        <p className="about"><Icon name="info" size={16} />{page === 'journal' || page === 'events' ? w[page] : page === 'ml' ? left.length > 0 ? (['ahead', 'failed'] as const).flatMap((why) => { const of = left.filter((l) => l.why === why); return of.length ? w.left[why](of.map((l) => l.name).join(', ')) : [] }).join(' ') : (preview && preview !== 'failed' && preview.total >= 60_000 ? w.cut : w.causal) : page === 'ticks' ? (ticks && ticks !== 'failed' && ticks.count > mostTicks ? w.cutTicks : w.ticks) : page === 'statistics' ? w.setups : offset() === null ? w.zone.server : w.zone.utc}</p>
      </fieldset>
      <footer>
        <span role="status">{size}</span>
        <button type="button" onClick={onClose}>{w.cancel}</button>
        <button type="button" className="primary" disabled={!ready || part !== null} onClick={() => void write()}>{part === null ? w.save : w.loading(Math.round(part * 100))}</button>
      </footer>
    </dialog>
  )
}

/** Five days a week, as nobody has counted them yet. */
function roughly({ from, to }: Period, timeframe: Timeframe): number {
  const minutes = { M1: 1, M5: 5, M15: 15, M30: 30, H1: 60, H4: 240, D1: 1440, W1: 7200, MN1: 31_000 }[timeframe]
  const exact = (((to - from) / 60_000) * 5) / 7 / minutes
  const digits = 10 ** Math.max(0, Math.floor(Math.log10(Math.max(1, exact))) - 1)
  return Math.max(1, Math.round(exact / digits) * digits)
}

const zero = '–'

function Rows({ data }: { data: Dataset | null }) {
  const names = data ? shownColumns(data.columns) : ['atr', 'sweep', 'bias', 'vol_rel']
  const value = (n: number | null | undefined, name: string) => (n == null ? '' : name === 'atr' ? price(n, n < 0.1 ? 5 : 2) : n.toLocaleString(locale, { maximumFractionDigits: 2 }).replace('-', '−'))
  return (
    <table>
      <thead><tr>{[pick('zeit', 'time'), ...names, 'label'].map((n) => <th key={n}>{n}</th>)}</tr></thead>
      <tbody>
        {data ? shownRows(data.rows).map((r) => (
          <tr key={r.time}><td>{clockOf(r.time)}</td>{names.map((n) => <td key={n}>{value(r.values[data.columns.indexOf(n)], n)}</td>)}<td>{value(r.label, 'label')}</td></tr>
        )) : [0, 1, 2, 3].map((i) => <tr key={i} aria-hidden="true">{['', ...names, ''].map((_, k) => <td key={k}>{zero}</td>)}</tr>)}
      </tbody>
    </table>
  )
}

const clockOf = (time: number) => {
  const text = new Date(time).toISOString()
  return text.slice(11, 16) === '00:00' ? dayOf(time, false) : text.slice(11, 16)
}

function Candles({ bars, digits }: { bars: Candle[]; digits: number }) {
  return (
    <table>
      <thead><tr>{[pick('zeit', 'time'), 'open', 'high', 'low', 'close', 'tick_volume'].map((n) => <th key={n}>{n}</th>)}</tr></thead>
      <tbody>{bars.map((k) => <tr key={k.time}><td>{clockOf(k.time)}</td>{[k.open, k.high, k.low, k.close].map((v, i) => <td key={i}>{price(v, digits)}</td>)}<td>{count(k.tickVolume)}</td></tr>)}</tbody>
    </table>
  )
}

function Setups({ trades, digits }: { trades: SetupTrade[]; digits: number }) {
  return (
    <table>
      <thead><tr>{[pick('zeit', 'time'), 'triggers', 'side', 'entry', 'ended_by', 'result_r'].map((n) => <th key={n}>{n}</th>)}</tr></thead>
      <tbody>{trades.map((x) => <tr key={x.time}><td>{dayOf(x.time, false)} {new Date(x.time).toISOString().slice(11, 16)}</td><td>{x.triggers.join(' ')}</td><td>{x.side}</td><td>{price(x.entry, digits)}</td><td>{x.barrier}</td><td>{x.result === null ? '' : price(x.result, 2)}</td></tr>)}</tbody>
    </table>
  )
}

function Ticks({ ticks, digits }: { ticks: RecordedTick[]; digits: number }) {
  return (
    <table>
      <thead><tr>{[pick('zeit', 'time'), 'bid', 'ask', 'last', 'volume', 'gap'].map((n) => <th key={n}>{n}</th>)}</tr></thead>
      <tbody>{ticks.map((x, i) => <tr key={i}><td>{new Date(x.time).toISOString().slice(11, 19)}</td><td>{price(x.bid, digits)}</td><td>{price(x.ask, digits)}</td><td>{x.last}</td><td>{x.volume}</td><td>{x.gap}</td></tr>)}</tbody>
    </table>
  )
}

const stamp = (time: number) => `${dayOf(time, false)} ${new Date(time).toISOString().slice(11, 16)}`

function Trades({ trades, digits }: { trades: Trade[]; digits: (symbol: string) => number }) {
  return (
    <table>
      <thead><tr>{['close_time', 'symbol', 'side', 'volume', 'close_price', 'profit'].map((n) => <th key={n}>{n}</th>)}</tr></thead>
      <tbody>{trades.map((x) => <tr key={x.position}><td>{stamp(x.closeTime)}</td><td>{x.symbol}</td><td>{x.side}</td><td>{price(x.volume, 2)}</td><td>{price(x.closePrice, digits(x.symbol))}</td><td>{price(x.profit, 2)}</td></tr>)}</tbody>
    </table>
  )
}

function Happened({ events, digits }: { events: Events['events']; digits: number }) {
  return (
    <table>
      <thead><tr>{[pick('zeit', 'time'), 'kind', 'timeframe', 'level', 'direction', 'price'].map((n) => <th key={n}>{n}</th>)}</tr></thead>
      <tbody>{events.map((n, i) => <tr key={i}><td>{stamp(n.time)}</td><td>{n.kind}</td><td>{n.timeframe}</td><td>{n.level}</td><td>{n.direction}</td><td>{n.price === null ? '' : price(n.price, digits)}</td></tr>)}</tbody>
    </table>
  )
}
