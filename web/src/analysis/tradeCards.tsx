import { useContext, useState, useSyncExternalStore } from 'react'
import { Exporting } from '../export'
import { money, withPercent } from '../format'
import { pick } from '../lang'
import { live, now, useCell } from '../live'
import { venue } from '../practice/venue'
import type { Timeframe } from '../core/feed'
import { Badge, Card } from './Card'
import type { CardProps } from './cards'
import { Key, path, Plot, W } from './plots'
import { readRule } from './store'
import type { BarrierSum, Divergence, Divergences, Equity, EquityPoint, Share, Trigger, TripleBarrier } from './studies'
import { Asking, Together, useStudy } from './study'
import { Given, Note, Pair, useOrigin } from './studyCards'
import { num, s, signed } from './studyWords'
import { shortMoment } from './words'

// Divergences, what became of setups, and what became of the user's own trades.

const c = pick({
  kinds: { delta: 'Delta', volume: 'Volumen', rsi: 'RSI' }, bearish: 'bearish', bullish: 'bullish', none: 'Zurzeit keine Divergenz.',
  behind: { delta: { down: 'Käufer', up: 'Verkäufer' }, volume: { down: 'Volumen', up: 'Volumen' }, rsi: { down: 'Schwung', up: 'Schwung' } },
  less: (high: boolean, time: string, what: string) => `Das ${high ? 'Hoch' : 'Tief'} um ${time} hatte weniger ${what}.`,
  hint: 'Eine Divergenz ist ein Hinweis, kein Signal. Bestätigt ist sie erst, wenn das zweite Hoch oder Tief feststeht.',
  volumeSince: 'Volumen-Divergenz', since: (way: string, time: string) => `${way}, seit ${time}`,

  target: 'Ziel', stop: 'Stop', time: 'Zeit', candles: 'Kerzen', setups: 'Setups', setupsSince: (n: string, day: string) => `${n}, seit ${day}`, mean: 'Im Schnitt', likely: 'Bereich, in dem es liegen kann', to: 'bis',
  both: 'Trifft eine Kerze Ziel und Stop zugleich, zählt sie als Stop. Mit Ticks wird genau geprüft.', fewSetups: 'Noch zu wenig Setups für eine Aussage.', noSetups: 'In diesen Kerzen gab es kein Setup, dessen Zeit schon um ist.',
  labels: 'Als ML-Labels exportieren',
  edge: (rule: string) => `Nach ${rule} bleibt ein Vorteil.`, loss: (rule: string) => `Nach ${rule} bleibt ein Verlust.`, unproven: (rule: string) => `Nach ${rule} ist kein Vorteil belegt.`, ratio: (a: string, b: string) => `${a} zu ${b}`,
  trigger: 'Auslöser', count: 'Anzahl', average: 'Schnitt', triggers: { sweepChoch: 'Sweep und CHoCH', gapRetest: 'FVG-Retest', bos: 'BOS' },
  best: (name: string) => `${name} ist am besten.`, ahead: (name: string) => `${name} lag bisher vorn, belegt ist das nicht.`, allLose: 'Kein Auslöser lag bisher im Plus.', fewEach: 'Noch zu wenig je Auslöser.', from30: 'Weniger als 30, das sagt noch nichts.',

  sinceDay: (day: string) => `Seit ${day}`, balance: 'Kontostand je Trade', gain: 'Gewinn je Trade', fall: 'Rückgang vom Höchststand', trades: 'Trades', won: 'Treffer', factor: 'Profitfaktor', down: 'Rückgang',
  payments: 'Ein- und Auszahlungen zählen nicht als Gewinn.', noStart: 'Ohne bekannten Kontostand beginnt die Kurve bei 0.',
  steady: 'Stetig nach oben, kleine Rückgänge.', rough: 'Im Plus, mit großen Rückgängen.', flat: 'Unterm Strich etwa bei null.', losing: 'Unterm Strich im Minus.',
  by: { sessions: 'Session', symbols: 'Symbol', weekdays: 'Wochentag', days: 'Tag' }, byWhat: 'Gewinn nach', most: (name: string) => `${name} bringt am meisten.`, nothingWins: 'Bisher bringt nichts Gewinn.', noClock: 'Die Uhr des Brokers ist noch nicht bekannt.',
  sessions: { asia: 'Asia', london: 'London', overlap: 'London/NY', newYork: 'New York', none: 'Dazwischen' }, weekdays: { monday: 'Montag', tuesday: 'Dienstag', wednesday: 'Mittwoch', thursday: 'Donnerstag', friday: 'Freitag', saturday: 'Samstag', sunday: 'Sonntag' },
}, {
  kinds: { delta: 'Delta', volume: 'Volume', rsi: 'RSI' }, bearish: 'bearish', bullish: 'bullish', none: 'No divergence right now.',
  behind: { delta: { down: 'buyers', up: 'sellers' }, volume: { down: 'volume', up: 'volume' }, rsi: { down: 'momentum', up: 'momentum' } },
  less: (high: boolean, time: string, what: string) => `The ${high ? 'high' : 'low'} at ${time} had less ${what}.`.replace('less buyers', 'fewer buyers').replace('less sellers', 'fewer sellers'),
  hint: 'A divergence is a hint, not a signal. It is confirmed only once the second high or low is certain.',
  volumeSince: 'Volume divergence', since: (way: string, time: string) => `${way}, since ${time}`,

  target: 'Target', stop: 'Stop', time: 'Time', candles: 'Candles', setups: 'Setups', setupsSince: (n: string, day: string) => `${n}, since ${day}`, mean: 'On average', likely: 'Range it can lie in', to: 'to',
  both: 'If a candle reaches target and stop at once, it counts as a stop. With ticks the order is checked.', fewSetups: 'Too few setups to say anything yet.', noSetups: 'These candles had no setup whose time is over.',
  labels: 'Export as ML labels',
  edge: (rule: string) => `At ${rule} an edge remains.`, loss: (rule: string) => `At ${rule} a loss remains.`, unproven: (rule: string) => `At ${rule} no edge is proven.`, ratio: (a: string, b: string) => `${a} to ${b}`,
  trigger: 'Trigger', count: 'Count', average: 'Average', triggers: { sweepChoch: 'Sweep and CHoCH', gapRetest: 'FVG retest', bos: 'BOS' },
  best: (name: string) => `${name} is the best.`, ahead: (name: string) => `${name} was ahead so far, which is not proven.`, allLose: 'No trigger made a profit so far.', fewEach: 'Too few for each trigger yet.', from30: 'Fewer than 30, that tells nothing yet.',

  sinceDay: (day: string) => `Since ${day}`, balance: 'Balance after each trade', gain: 'Profit after each trade', fall: 'Fall from the high', trades: 'Trades', won: 'Won', factor: 'Profit factor', down: 'Drawdown',
  payments: 'Money paid in or out is no profit.', noStart: 'Without a known balance the curve begins at 0.',
  steady: 'Steadily up, small falls.', rough: 'In profit, with large falls.', flat: 'About nothing in the end.', losing: 'At a loss in the end.',
  by: { sessions: 'Session', symbols: 'Symbol', weekdays: 'Weekday', days: 'Day' }, byWhat: 'Profit by', most: (name: string) => `${name} brings the most.`, nothingWins: 'Nothing makes a profit so far.', noClock: 'The clock of the broker is not known yet.',
  sessions: { asia: 'Asia', london: 'London', overlap: 'London/NY', newYork: 'New York', none: 'In between' }, weekdays: { monday: 'Monday', tuesday: 'Tuesday', wednesday: 'Wednesday', thursday: 'Thursday', friday: 'Friday', saturday: 'Saturday', sunday: 'Sunday' },
})

const serverNow = () => Date.now() + (live.state.value?.clockOffset ?? 0) * 1000
const dayText = (time: number) => new Date(time).toISOString().slice(5, 10).split('-').reverse().join(pick('.', '/')) + pick('.', '')

// Divergences

const next: Partial<Record<Timeframe, Timeframe>> = { M1: 'M5', M5: 'M15', M15: 'H1', M30: 'H1', H1: 'H4', H4: 'D1' }
const day = 86_400_000

export function saysDivergence(d: Divergence | undefined, time: number): string {
  if (!d || time - d.times[1] > day) return c.none
  const high = d.direction === 'down'
  return c.less(high, new Date(d.times[1]).toISOString().slice(11, 16), c.behind[d.of][high ? 'down' : 'up'])
}

export function DivergenceCard({ a }: CardProps) {
  const higher = next[a.timeframe]
  const x = useStudy<'divergences'>({ tool: 'divergences', symbol: a.symbol, timeframe: a.timeframe })
  const y = useStudy<'divergences'>(higher ? { tool: 'divergences', symbol: a.symbol, timeframe: higher } : null)
  const time = useCell(now) + (live.state.value?.clockOffset ?? 0) * 1000
  const all = (v: Divergences) => [...v.divergences.map((d) => ({ d, tf: a.timeframe })), ...(y.kind === 'ready' ? y.value.divergences.map((d) => ({ d, tf: higher! })) : [])].sort((p, q) => q.d.times[1] - p.d.times[1])
  return (
    <Given answer={x} says={(v) => saysDivergence(v.divergences[0], time)}>
      {(v) => (
        <>
          <ul className="spots">
            {all(v).slice(0, 4).map(({ d, tf }) => (
              <li key={`${tf} ${d.of} ${d.times.join()} ${d.direction}`}><time>{shortMoment(d.times[1], time)}</time><i className={d.direction === 'down' ? 'red' : ''} /><span>{c.kinds[d.of]}, {d.direction === 'down' ? c.bearish : c.bullish}</span><small>{tf}</small></li>
            ))}
          </ul>
          <Note quiet>{c.hint}</Note>
        </>
      )}
    </Given>
  )
}

/** Beside the relative volume: the newest one of the last day. */
export function VolumeDivergence({ a }: Pick<CardProps, 'a'>) {
  const x = useStudy<'divergences'>({ tool: 'divergences', symbol: a.symbol, timeframe: a.timeframe })
  const time = serverNow()
  const d = x.kind === 'ready' ? x.value.divergences.find((d) => d.of === 'volume') : undefined
  if (!d || time - d.times[1] > day) return null
  const down = d.direction === 'down'
  return <Pair name={c.volumeSince}><span className={down ? 'red' : 'green'}>{c.since(down ? c.bearish : c.bullish, shortMoment(d.times[1], time))}</span></Pair>
}

// Triple barrier

const r = (v: number) => `${signed(v, 2, 2)} R`
const tone = (v: number) => (v > 0 ? 'green' : v < 0 ? 'red' : '')
const few = 30

export function saysBarrier({ sum, rule }: TripleBarrier): string {
  if (!sum) return c.noSetups
  if (!sum.likely) return c.fewSetups
  const name = c.ratio(num(rule.profit / rule.stop), '1')
  // As long as nothing lies in the range, it may be chance.
  return sum.likely[0] > 0 ? c.edge(name) : sum.likely[1] < 0 ? c.loss(name) : c.unproven(name)
}

export function saysTriggers({ triggers }: TripleBarrier): string {
  const known = triggers.flatMap((t) => (t.sum && t.sum.count >= few ? [{ name: c.triggers[t.trigger], sum: t.sum }] : [])).sort((a, b) => b.sum.mean - a.sum.mean)
  const [first] = known
  if (!first) return c.fewEach
  if (first.sum.mean <= 0) return c.allLose
  return (first.sum.likely?.[0] ?? 0) > 0 ? c.best(first.name) : c.ahead(first.name)
}

/** The rule belongs to the page and not to one card, so that both and the chart tell the same. */
function useRule() {
  const store = useContext(Asking)!
  const { barrier } = useSyncExternalStore(store.subscribe, store.snapshot)
  return [barrier, (part: Partial<typeof barrier>) => void store.change({ barrier: readRule({ ...barrier, ...part }) })] as const
}

function Field({ name, unit, value, onChange, whole }: { name: string; unit: string; value: number; onChange: (v: number) => void; whole?: boolean }) {
  const shown = num(value, 2, whole ? 0 : 1)
  const [text, setText] = useState(shown)
  const done = () => {
    const v = Number(text.trim().replace(',', '.'))
    const good = v > 0 && v <= (whole ? 1000 : 100) && (!whole || Number.isInteger(v))
    if (good && v !== value) onChange(v)
    else setText(shown)
  }
  return <label>{name}<span className="unit"><input inputMode={whole ? 'numeric' : 'decimal'} value={text} onChange={(e) => setText(e.target.value)} onBlur={done} onKeyDown={(e) => e.key === 'Enter' && done()} /><i>{unit}</i></span></label>
}

function Outcomes({ sum }: { sum: BarrierSum }) {
  const parts = [['up', sum.profit, c.target, 'green'], ['down', sum.stop, c.stop, 'red'], ['warn', sum.time, c.time, 'yellow']] as const
  return (
    <div>
      <div className="outcomes" aria-hidden="true">{parts.map(([kind, share]) => share > 0 && <i key={kind} className={kind} style={{ flex: `${share} 1 0` }} />)}</div>
      <p className="pair outcome-names">{parts.map(([kind, share, name, color]) => <span key={kind}><b className={color}>{withPercent(num(share, 0))}</b> {name}</span>)}</p>
    </div>
  )
}

/** Below the last one of the two cards about the setups. */
function Labels() {
  const exporting = useContext(Exporting)
  return (
    <>
      <Note quiet>{c.both}</Note>
      {exporting && <button className="second to-labels" onClick={() => exporting.open('ml')}>{c.labels}</button>}
    </>
  )
}

export function BarrierCard({ a }: CardProps) {
  const cards = useContext(Together)
  const [rule, change] = useRule()
  const x = useStudy<'tripleBarrier'>({ tool: 'tripleBarrier', symbol: a.symbol, timeframe: a.timeframe, ...rule })
  const fields = (
    <div className="barrier-fields">
      <Field key={`p${rule.profit}`} name={c.target} unit="ATR" value={rule.profit} onChange={(profit) => change({ profit })} />
      <Field key={`s${rule.stop}`} name={c.stop} unit="ATR" value={rule.stop} onChange={(stop) => change({ stop })} />
      <Field key={`c${rule.candles}`} name={c.time} unit={c.candles} value={rule.candles} whole onChange={(candles) => change({ candles })} />
    </div>
  )
  return (
    <Given answer={x} says={saysBarrier} top={fields}>
      {({ sum, basis }) => sum && (
        <>
          <Outcomes sum={sum} />
          <Pair name={c.setups}>{basis.from === null ? num(sum.count, 0) : c.setupsSince(num(sum.count, 0), dayText(basis.from))}</Pair>
          <Pair name={c.mean}><span className={sum.likely ? tone(sum.mean) : ''}>{r(sum.mean)}</span></Pair>
          {sum.likely && <Pair name={c.likely}>{signed(sum.likely[0], 2, 2)} {c.to} {r(sum.likely[1])}</Pair>}
          {!cards.includes('triggers') && <Labels />}
        </>
      )}
    </Given>
  )
}

export function TriggerCard({ a }: CardProps) {
  const [rule] = useRule()
  const x = useStudy<'tripleBarrier'>({ tool: 'tripleBarrier', symbol: a.symbol, timeframe: a.timeframe, ...rule })
  const row = (trigger: Trigger, sum: BarrierSum | null) => {
    const enough = sum !== null && sum.count >= few
    return <tr key={trigger} title={enough ? undefined : c.from30}><th>{c.triggers[trigger]}</th><td className="muted">{sum?.count ?? 0}</td><td className={enough ? '' : 'muted'}>{sum ? withPercent(num(sum.profit, 0)) : '–'}</td><td className={enough ? tone(sum.mean) : 'muted'}>{sum ? r(sum.mean) : '–'}</td></tr>
  }
  return (
    <Given answer={x} says={saysTriggers}>
      {({ triggers }) => (<>
        <table className="triggers">
          <thead><tr>{[c.trigger, c.count, c.target, c.average].map((h) => <th key={h}>{h}</th>)}</tr></thead>
          <tbody>{[...triggers].sort((p, q) => (q.sum?.mean ?? -Infinity) - (p.sum?.mean ?? -Infinity)).map((t) => row(t.trigger, t.sum))}</tbody>
        </table>
        <Labels />
      </>)}
    </Given>
  )
}

// The user's own trades

/** The question about the trades that the user chose. null while there are none to ask about. */
function useEquity() {
  const { origin, trades, pick: choose } = useOrigin()
  const balance = useCell(venue.portfolio)?.balance ?? null
  const none = trades !== null && trades.length === 0
  return { none, choose, origin, x: useStudy<'equity'>(none ? null : { tool: 'equity', ...(trades && { trades, balance }) }) }
}

export function saysEquity({ profit, drawdown }: Equity): string {
  if (profit < 0) return c.losing
  if (profit === 0) return c.flat
  return drawdown <= profit / 2 ? c.steady : c.rough
}

const [chartHeight, right] = [150, W - 46]

/** The balance, and red where it is below its high. */
function Curve({ points, start }: { points: EquityPoint[]; start: number }) {
  const all = [{ value: start, down: 0, time: points[0]!.time }, ...points]
  const values = all.flatMap((p) => [p.value, p.value + p.down])
  const [low, high] = [Math.min(...values), Math.max(...values)]
  const x = (i: number) => (i / (all.length - 1)) * right
  const y = (v: number) => 8 + ((high - v) / (high - low || 1)) * (chartHeight - 16)
  const fall = `${path(all.map((p, i) => [x(i), y(p.value + p.down)]))}${path(all.map((p, i): [number, number] => [x(i), y(p.value)]).reverse()).replace('M', 'L')}z`
  const days = [0, 1, 2, 3].map((k) => Math.round((k * (all.length - 1)) / 3)).filter((i, k, list) => list.findIndex((o) => dayText(all[o]!.time) === dayText(all[i]!.time)) === k)
  const last = all.at(-1)!
  const near = Math.abs(y(last.value) - y(start)) < 12
  return (
    <Plot height={chartHeight + 20} label={`${c.balance}: ${num(start, 0)}, ${num(last.value, 0)}`}>
      <path className="fall" d={fall} />
      <path className="dashed" d={`M0 ${y(start)}H${right}`} />
      <path className="ink" d={path(all.map((p, i) => [x(i), y(p.value)]))} />
      <text className="on" x={W} y={y(last.value) + 4} textAnchor="end">{num(last.value, 0)}</text>
      {!near && <text x={W} y={y(start) + 4} textAnchor="end">{num(start, 0)}</text>}
      {days.map((i) => <text key={i} x={x(i)} y={chartHeight + 16} textAnchor={i === 0 ? 'start' : i === all.length - 1 ? 'end' : 'middle'}>{dayText(all[i]!.time)}</text>)}
    </Plot>
  )
}

export function EquityCard() {
  const { none, choose, x } = useEquity()
  const currency = useCell(venue.portfolio)?.currency ?? ''
  if (none) return <Card badge={<Badge>{s.few}</Badge>}>{choose}<p className="hint">{s.noTrades}</p></Card>
  return (
    <Given answer={x} few={s.noTrades} top={choose} says={saysEquity} badge={(v) => v.points[0] && <Badge>{c.sinceDay(dayText(v.points[0].time))}</Badge>}>
      {(v) => (
        <>
          <Curve points={v.points} start={v.start ?? 0} />
          <Key items={[['ink', v.start === null ? c.gain : c.balance], ['down', c.fall]]} />
          <dl className="plan-boxes four">
            {[[c.trades, num(v.trades, 0)], [c.won, withPercent(num(v.won, 0))], [c.factor, v.factor === null ? '–' : num(v.factor)], [c.down, v.drawdown > 0 ? `−${money(v.drawdown, currency, 0)}` : money(0, currency, 0)]].map(([name, value]) => <div key={name}><dt>{name}</dt><dd>{value}</dd></div>)}
          </dl>
          <p className="hint">{v.start === null ? c.noStart : c.payments}</p>
        </>
      )}
    </Given>
  )
}

type By = 'sessions' | 'symbols' | 'weekdays' | 'days'
const nameOf = (by: By, key: string) => (by === 'symbols' ? key : by === 'days' ? dayText(Number(key)) : by === 'sessions' ? c.sessions[key as keyof typeof c.sessions] : c.weekdays[key as keyof typeof c.weekdays]) ?? key

export function saysSources(by: By, list: Share[]): string {
  if (by === 'sessions' && list.length === 0) return c.noClock
  const best = [...list].sort((a, b) => b.profit - a.profit)[0]
  return best && best.profit > 0 ? c.most(nameOf(by, best.key)) : c.nothingWins
}

export function SourceCard() {
  const { none, choose, origin, x } = useEquity()
  const [by, setBy] = useState<By>('sessions')
  const currency = useCell(venue.portfolio)?.currency ?? ''
  const what = <div className="segments" role="group" aria-label={c.byWhat}>{(['sessions', 'symbols', 'weekdays', 'days'] as const).map((k) => <button key={k} aria-pressed={k === by} onClick={() => setBy(k)}>{c.by[k]}</button>)}</div>
  // Only who has other trades has to choose.
  const top = <>{origin !== 'broker' || venue.mode.value !== 'broker' ? choose : null}{what}</>
  if (none) return <Card badge={<Badge>{s.few}</Badge>}>{top}<p className="hint">{s.noTrades}</p></Card>
  return (
    <Given answer={x} few={s.noTrades} top={top} says={(v) => saysSources(by, v[by])}>
      {(v) => {
        const shown = by === 'days' ? v.days.slice(0, 10) : by === 'sessions' ? [...v.sessions].sort((a, b) => b.profit - a.profit) : v[by].slice(0, 10)
        const most = Math.max(...shown.map((g) => Math.abs(g.profit)), 1e-9)
        return (
          <ul className="sources">
            {shown.map((g) => <li key={g.key}><span>{nameOf(by, g.key)}</span><small>{g.trades}</small><i aria-hidden="true"><b className={g.profit < 0 ? 'less' : ''} style={{ width: `${(Math.abs(g.profit) / most) * 100}%` }} /></i><em className={tone(g.profit)}>{g.profit > 0 ? '+' : ''}{money(g.profit, currency, 0)}</em></li>)}
          </ul>
        )
      }}
    </Given>
  )
}
