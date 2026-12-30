import { type FormEvent, type ReactNode, useContext, useEffect, useId, useState } from 'react'
import { api, type Bar, type State } from '../api'
import { Badge, Card, Frame, Loading } from '../analysis/Card'
import type { Analysis } from '../analysis/types'
import { isStale, live, now, useCell } from '../live'
import { watch } from '../watch'
import { choose, type Cot, cotOf, Followed, type Gauges, gauges, groups, net, type Report, type Source, turn, yields } from './figures'
import './markets.css'
import { moodOf, round, together } from './reckon'
import { contracts, contractsShort, indexText, inPercent, month, moved, shareText, shortDay, w, yieldText } from './words'

interface Props { a: Analysis; state: State }

function useFollowed<T>(f: Followed<T>): T | null | undefined {
  useEffect(() => f.follow(), [f])
  return useCell(f.cell)
}

const daily = new Map<string, Followed<Bar[]>>()
/** The days of a symbol, the one of today included. */
export function daysOf(symbol: string): Followed<Bar[]> {
  let found = daily.get(symbol)
  if (!found) daily.set(symbol, (found = new Followed(async () => (await api.history(symbol, 'D1', 0, 100)) ?? [])))
  return found
}
const nothing = new Followed<Bar[]>(async () => [])

/** Why there is nothing to see, with the way out of it. */
function Missing({ source, id, answered }: { source: Source | null | undefined; id: 'cot' | 'treasury'; answered: boolean }) {
  if (source && !source.on) return <p className="hint">{w.source.off} <button type="button" className="link" onClick={() => void turn(id, true).catch(() => {})}>{w.source.on}</button></p>
  if (!answered) return <Loading text={w.source.loading} />
  return <p className="hint">{source?.failure ? w.source[source.failure] : w.source.failed}</p>
}

const [WIDTH, HEIGHT] = [118, 46]

function Spark({ values, tone = '' }: { values: number[]; tone?: string }) {
  const [low, high] = [Math.min(...values), Math.max(...values)]
  const at = (v: number, i: number) => `${((i / Math.max(1, values.length - 1)) * WIDTH).toFixed(1)} ${(high > low ? 4 + ((high - v) / (high - low)) * (HEIGHT - 8) : HEIGHT / 2).toFixed(1)}`
  return <svg className={`trace ${tone}`} viewBox={`0 0 ${WIDTH} ${HEIGHT}`} aria-hidden>{values.length > 1 && <path d={`M${values.map(at).join('L')}`} />}</svg>
}

function Line({ name, value, values, tone, change, from, title, changeTitle }: { name: ReactNode; value: string; values: number[]; tone?: string; change: string; from: string; title?: string; changeTitle?: string }) {
  return (
    <div className="published" title={title}>
      <p><span>{name}</span><strong>{value}</strong></p>
      <Spark values={values} tone={tone} />
      <p title={changeTitle}><b>{change}</b><small>{from}</small></p>
    </div>
  )
}

const most = 60

/** The value now and at the last close of the day before. */
function useGauge(symbol: string | null, state: State) {
  const days = useFollowed(symbol ? daysOf(symbol) : nothing)
  const quote = useCell(live.quote(symbol ?? ''))
  const at = useCell(now)
  const closes = (days ?? []).map((d) => d.close)
  const fresh = quote !== null && !isStale(quote, state, at)
  const value = (fresh && quote.bid) || closes.at(-1) || null
  const today = fresh && value !== null && closes.length ? [...closes.slice(0, -1), value] : closes
  return { value, fresh, loading: days === undefined, before: closes.at(-2) ?? null, values: today.slice(-most) }
}

export function Rates({ a, state }: Props) {
  const list = useId()
  const y = useFollowed(yields)
  const chosen = useFollowed(gauges)
  const vix = useGauge(chosen?.vix ?? null, state)
  const dxy = useGauge(chosen?.dxy ?? null, state)
  const days = useFollowed(daysOf(a.symbol))
  const [editing, setEditing] = useState<'vix' | 'dxy' | null>(null)
  useEffect(() => {
    watch('markets', [chosen?.vix, chosen?.dxy].filter((s): s is string => !!s))
    return () => watch('markets', [])
  }, [chosen?.vix, chosen?.dxy])

  const values = y?.source.on ? y.values : []
  const [last, before] = [values.at(-1), values.at(-2)]
  const change = last && before ? last.tenYears - before.tenYears : null
  const yieldSays = change === null ? null : change >= 0.005 ? w.rates.rises : change <= -0.005 ? w.rates.falls : w.rates.stays
  const mood = vix.value === null ? null : vix.value < 20 ? 'calm' : vix.value <= 30 ? 'nervous' : 'fear'
  const says = yieldSays ? (mood ? `${yieldSays}, ${w.rates[mood]}.` : `${yieldSays}.`) : mood ? `${w.rates.marketOnly[mood]}.` : w.rates.none
  const rate = days ? together(values, days.map((d) => ({ time: d.time * 1000, close: d.close }))) : null

  const gauge = (id: 'vix' | 'dxy', name: string, g: typeof vix, change: (value: number, before: number) => string) => {
    const symbol = chosen?.[id]
    if (chosen && (editing === id)) return <Choose key={id} list={list} id={id} name={name} chosen={chosen} onDone={() => setEditing(null)} />
    if (!symbol) {
      return (
        <div className="published" key={id}>
          <p><span>{name}</span><strong>–</strong></p>
          <p className="unset"><small>{w.rates.noSymbol}</small><button type="button" className="link" disabled={!chosen} onClick={() => setEditing(id)}>{w.rates.choose}</button></p>
        </div>
      )
    }
    return (
      <Line
        key={id} name={<button type="button" title={w.rates.change(name)} onClick={() => setEditing(id)}>{name}</button>} value={g.value === null ? '–' : indexText(g.value)} values={g.values} title={w.rates.cfd(symbol)}
        change={g.value !== null && g.before ? change(g.value, g.before) : '–'} from={g.loading ? w.rates.loading : g.value === null ? w.rates.noPrice : g.fresh ? w.rates.live : w.rates.last} changeTitle={w.rates.sinceClose}
      />
    )
  }
  return (
    <Card says={says} hint={w.rates.hint}>
      <div className="publications">
        {last ? (
          <Line
            name="US10Y" value={yieldText(last.tenYears)} values={values.slice(-most).map((v) => v.tenYears)} tone="blue" change={change === null ? '–' : moved(change, 2)} from={w.rates.day(shortDay(last.asOf))}
            title={`${y!.source.origin}${y!.source.failure ? `. ${w.source.old} ${w.source[y!.source.failure]}` : ''}`} changeTitle={w.rates.points}
          />
        ) : <div className="published"><p><span>US10Y</span><strong>–</strong></p><div className="unset"><Missing source={y?.source} id="treasury" answered={y !== undefined} /></div></div>}
        {gauge('vix', 'VIX', vix, (v, b) => moved(v - b, 1))}
        {gauge('dxy', 'DXY', dxy, (v, b) => inPercent((v / b - 1) * 100))}
      </div>
      {last && days && <p className="pair" title={w.rates.withHint}><small>{w.rates.with(a.symbol, rate?.days ?? most)}</small><span>{rate ? shareText(rate.value) : w.rates.tooFew}</span></p>}
    </Card>
  )
}

/** Names differ from broker to broker, so nothing is guessed. */
function Choose({ list, id, name, chosen, onDone }: { list: string; id: 'vix' | 'dxy'; name: string; chosen: Gauges; onDone: () => void }) {
  const [symbols, setSymbols] = useState<string[]>([])
  const [text, setText] = useState(chosen[id] ?? '')
  const [problem, setProblem] = useState('')
  useEffect(() => {
    let left = false
    api.symbols().then((all) => left || setSymbols(all.map((s) => s.name)), () => {})
    return () => void (left = true)
  }, [])
  const save = async (e: FormEvent) => {
    e.preventDefault()
    const wanted = text.trim()
    const found = symbols.find((s) => s === wanted) ?? symbols.find((s) => s.toLowerCase() === wanted.toLowerCase())
    if (wanted && !found) return setProblem(w.rates.unknownSymbol)
    try {
      await choose({ ...chosen, [id]: found ?? null })
      onDone()
    } catch {
      setProblem(w.rates.unsaved)
    }
  }
  return (
    <form className="choose" onSubmit={(e) => void save(e)} onKeyDown={(e) => e.key === 'Escape' && onDone()}>
      <label><span>{w.rates.chooseFor(name)}</span><input autoFocus list={list} value={text} placeholder={w.rates.which} autoComplete="off" spellCheck={false} onChange={(e) => { setText(e.target.value); setProblem('') }} /></label>
      <datalist id={list}>{symbols.map((s) => <option key={s} value={s} />)}</datalist>
      <p className={`hint ${problem ? 'warn' : ''}`} role={problem ? 'alert' : undefined}>{problem || w.rates.without}</p>
      <p className="buttons"><button type="button" className="second" onClick={onDone}>{w.rates.cancel}</button><button className="primary">{w.rates.save}</button></p>
    </form>
  )
}

const weeks = 26

export function CotReport({ a }: Props) {
  const c = useFollowed(cotOf(a.symbol))
  const [at, setAt] = useState(0)
  const badge = <Badge>{w.cot.badge}</Badge>
  const markets = c?.markets ?? []
  if (c && markets.length === 0) return <Card badge={badge} says={w.cot.none(a.symbol)} />
  const market = markets[at] ?? markets[0]
  const reports = c?.source?.on === false ? [] : (market?.reports ?? [])
  if (!c || !market || reports.length === 0) return <Card badge={badge} says={c === undefined ? undefined : w.cot.empty}><Missing source={c?.source} id="cot" answered={c !== undefined} /></Card>
  const shown = reports.slice(-weeks)
  return (
    <Card badge={badge} says={w.cot.says[moodOf(shown.map((r) => net(r.speculators)))](w.cot.markets[market.id] ?? market.name)}>
      {markets.length > 1 && <Pick markets={markets} at={market.id} set={(id) => setAt(markets.findIndex((m) => m.id === id))} />}
      <Weeks reports={shown} />
      <Table now={reports.at(-1)!} before={reports.at(-2)} />
      <p className="hint origin">{about(market, reports.at(-1)!)}{c.source?.failure && ` ${w.source.old} ${w.source[c.source.failure]}`}</p>
    </Card>
  )
}

const about = (market: Cot['markets'][number], r: Report) => w.cot.about(w.cot.futures[market.id] ?? market.name, r.asOf, r.published.at, r.published.certain)

const Pick = ({ markets, at, set }: { markets: Cot['markets']; at: string; set: (id: string) => void }) => (
  <div className="exchange-markets" role="group" aria-label={w.cot.market}>{markets.map((m) => <button key={m.id} type="button" aria-pressed={m.id === at} onClick={() => set(m.id)}>{m.id}</button>)}</div>
)

/** The net position of the speculators, one bar for each week. */
function Weeks({ reports }: { reports: Report[] }) {
  const { title } = useContext(Frame)
  const nets = reports.map((r) => net(r.speculators))
  const top = round(Math.max(...nets.map(Math.abs)))
  const marks = [top, 0, -top].filter((m) => m === 0 || nets.some((n) => n * m > 0))
  const [high, low] = [marks[0]! > 0 ? 1.125 * top : 0.1 * top, marks.at(-1)! < 0 ? -1.375 * top : -0.1 * top]
  const y = (v: number) => 8 + ((high - v) / (high - low)) * 100
  const step = 100 / weeks
  return (
    <figure className="weeks" role="img" aria-label={`${title}: ${w.cot.history(reports.length)}`}>
      <svg viewBox="0 0 100 130" preserveAspectRatio="none">
        <path d={`M0 ${y(0)}H100`} vectorEffect="non-scaling-stroke" />
        {nets.map((n, i) => (
          <rect
            key={reports[i]!.asOf} className={`${n >= 0 ? 'up' : 'down'} ${i === nets.length - 1 ? 'now' : ''}`} x={(weeks - nets.length + i) * step + 0.3} width={step - 0.9} y={y(Math.max(n, 0))} height={Math.max(0.5, y(Math.min(n, 0)) - y(Math.max(n, 0)))}
          ><title>{`${shortDay(reports[i]!.asOf)} ${contracts(n)}`}</title></rect>
        ))}
      </svg>
      {marks.map((m) => <span key={m} style={{ top: y(m) }}>{contractsShort(m)}</span>)}
      <figcaption><span>{month(reports[0]!.asOf)}</span><span>{shortDay(reports.at(-1)!.asOf)}</span></figcaption>
    </figure>
  )
}

function Table({ now, before }: { now: Report; before: Report | undefined }) {
  return (
    <table className="cot">
      <thead><tr><th>{w.cot.net}</th><th>{w.cot.now}</th><th>{w.cot.week}</th></tr></thead>
      <tbody>
        {groups.map((g) => {
          const change = before ? net(now[g]) - net(before[g]) : null
          return <tr key={g}><th>{w.cot.groups[g]}</th><td>{contracts(net(now[g]))}</td><td className={change ? (change > 0 ? 'green' : 'red') : ''}>{change === null ? '–' : contracts(change)}</td></tr>
        })}
      </tbody>
    </table>
  )
}
