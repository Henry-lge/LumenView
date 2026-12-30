import { type ReactNode, useContext, useState, useSyncExternalStore } from 'react'
import { buyers } from '../depth/book'
import { useBook } from '../depth/use'
import { w as depthWords } from '../depth/words'
import { money, price, withPercent } from '../format'
import { Icon } from '../icons'
import { live, now, useCell } from '../live'
import type { Closed } from '../practice/book'
import { venue } from '../practice/venue'
import { pipOf } from '../trading/pips'
import { Badge, Card, Loading, Missing } from './Card'
import type { CardProps } from './cards'
import { choices, compared, finder, hoursOf, partnerOf } from './partners'
import { Absent, Gauge, Key, path, Plot, Sides, spread, W } from './plots'
import type { Basis, LevelKind, MonteCarlo, Studied, SweepOdds, Trade } from './studies'
import type { Origin } from './store'
import { type Answer, Asking, useBars, useStudy } from './study'
import { leadingLag, mainWindow, num, s, signed, swingsOf, tell } from './studyWords'
import { levelShort, pips, shortMoment, unitName, w } from './words'

/** The day only if it is not today. */
const momentOf = (time: number, at: number) => (shortMoment(time, at) === clock(time) ? clock(time) : `${shortMoment(time, at)} ${clock(time)}`)
const clock = (time: number) => new Date(time).toISOString().slice(11, 16)

/** Its source has to be told, as most of this is no measurement. */
function badgeOf({ caveats }: Basis): ReactNode {
  if (caveats.length === 0) return null
  const hint = caveats.map((c) => s.reasons[c]).join(' ')
  if (caveats.every((c) => c === 'bidOnly')) return <Badge hint={hint}>{s.fromBid}</Badge>
  return <Badge hint={hint}>{caveats.every((c) => c === 'estimate' || c === 'bidOnly' || c === 'fewSamples') ? s.estimate : s.near}</Badge>
}

interface GivenProps<T> {
  answer: Answer<T>
  says: (value: T) => string
  /** Instead of where the values come from. */
  badge?: (value: T) => ReactNode
  /** What to tell while there is too little. */
  few?: ReactNode
  /** What to tell while the first answer is on its way. */
  loads?: string
  /** Above the values, also without any. */
  top?: ReactNode
  /** Below them, also without any. */
  below?: ReactNode
  children: (value: T) => ReactNode
}

/** A card for the answer to a question, in every state that one can have. */
export function Given<T extends { basis: Basis }>({ answer: x, says, badge, few = s.fewCandles, loads, top, below, children }: GivenProps<T>) {
  if (x.kind === 'loading') return <Card>{top}<Loading text={loads} />{below}</Card>
  if (x.kind === 'few') return <Card badge={<Badge>{s.few}</Badge>}>{top}<div className="hint">{few}</div>{below}</Card>
  if (x.kind === 'failed') return <Card badge={<Badge>{s.unavailable}</Badge>}>{top}{x.code === 'unknownSymbol' ? <Missing>{s.noSymbol}</Missing> : <p className="hint">{x.code === 'notConnected' ? s.offline : s.noAnswer}</p>}{below}</Card>
  const { value } = x
  const time = new Date(x.at).toTimeString().slice(0, 5)
  return (
    <Card says={says(value)} badge={x.stale ? <Badge tone="yellow">{s.stale}</Badge> : <>{badge?.(value)}{badgeOf(value.basis)}</>}>
      {top}
      {children(value)}
      {below}
      {x.stale && <p className="card-note plain"><Icon name="wifi-off" size={14} />{s.staleSince(time)}</p>}
    </Card>
  )
}

export const Pair = ({ name, children, hint }: { name: string; children: ReactNode; hint?: string }) => <p className="pair" title={hint}><small>{name}</small><span>{children}</span></p>
export const Note = ({ quiet, children }: { quiet?: boolean; children: ReactNode }) => <p className={quiet ? 'card-note quiet' : 'card-note'}><Icon name="info" size={14} />{children}</p>

// Markets

export function Strength() {
  const x = useStudy<'currencyStrength'>({ tool: 'currencyStrength', timeframe: 'H1', candles: 24 })
  return (
    <Given answer={x} says={tell.strength} badge={() => <Badge>{s.hours(24)}</Badge>}>
      {(v) => (
        <>
          <Sides rows={v.currencies.map((c) => ({ name: c.currency, value: c.change, text: withPercent(signed(c.change, 2, 2)) }))} />
          {v.missing.length > 0 && <Note>{s.missing(v.missing.join(', '))}</Note>}
        </>
      )}
    </Given>
  )
}

const shortOf = (name: string) => (/^[A-Z]{6}/.test(name) && name.includes('USD') ? name.slice(0, 6).replace('USD', '') : name.slice(0, 6))

export function Correlation({ a, symbols }: CardProps) {
  const names = compared(a.symbol, finder(symbols.keys()))
  const x = useStudy<'correlations'>(names.length > 1 ? { tool: 'correlations', symbols: names, timeframe: 'H1', window: 100 } : null)
  if (names.length < 2) return <Card badge={<Badge>{s.unavailable}</Badge>}><Missing>{s.noPartner}</Missing></Card>
  return (
    <Given answer={x} loads={s.loadsSymbols(names.length)} says={tell.correlation} badge={(v) => <Badge>{s.candles('H1', v.window)}</Badge>}>
      {(v) => (
        <>
          <table className="heat">
            <tbody>
              {v.symbols.map((name, i) => (
                <tr key={name}>
                  <th>{name}</th>
                  {v.symbols.map((other, j) => {
                    const r = i === j ? null : (v.now[i]?.[j] ?? null)
                    return <td key={other} title={`${name}, ${other}`} style={r === null ? undefined : { background: `color-mix(in srgb, var(${r > 0 ? '--blue' : '--warn'}) ${Math.round((0.08 + Math.abs(r) * 0.55) * 100)}%, transparent)` }}>{r !== null && num(r, 2, 2)}</td>
                  })}
                </tr>
              ))}
            </tbody>
            <tfoot><tr><td />{v.symbols.map((name) => <th key={name}>{shortOf(name)}</th>)}</tr></tfoot>
          </table>
          <Key items={[['blue', s.sameWay], ['warn', s.otherWay]]} />
          {v.missing.length > 0 && <Note>{s.missing(v.missing.join(', '))}</Note>}
        </>
      )}
    </Given>
  )
}

/** The second symbol of a comparison: the usual one until the user chooses another. */
function usePartner(card: 'leadLag' | 'smt', { a, symbols }: CardProps): [string | null, ReactNode] {
  const store = useContext(Asking)!
  const { partners } = useSyncExternalStore(store.subscribe, store.snapshot)
  const find = finder(symbols.keys())
  const key = `${card} ${a.symbol}`
  const kept = partners[key]
  const chosen = kept && symbols.has(kept) ? kept : partnerOf(a.symbol, find, card === 'leadLag')
  const all = [...new Set([...(chosen ? [chosen] : []), ...choices(a.symbol, find)])]
  return [chosen, chosen && (
    <label className="against"><span>{s.against}</span><select value={chosen} onChange={(e) => void store.change({ partners: { ...partners, [key]: e.target.value } })}>{all.map((n) => <option key={n}>{n}</option>)}</select></label>
  )]
}

/** At most this many bars, around the largest. */
const mostLags = 11

export function LeadLag(props: CardProps) {
  const { a } = props
  const [partner, choose] = usePartner('leadLag', props)
  const x = useStudy<'leadLag'>(partner ? { tool: 'leadLag', a: partner, b: a.symbol, timeframe: 'M1' } : null)
  const mine = useBars(a.symbol, 'M1', 60)
  const other = useBars(partner, 'M1', 60)
  if (!partner) return <Card badge={<Badge>{s.unavailable}</Badge>}><Missing>{s.noPartner}</Missing></Card>
  return (
    <Given answer={x} says={tell.leadLag} badge={() => <Badge>M1</Badge>}>
      {(v) => {
        const best = leadingLag(v) ?? { lag: 0, correlation: 0 }
        const from = Math.max(0, Math.min(v.lags.indexOf(best) - Math.floor(mostLags / 2), v.lags.length - mostLags))
        const shown = v.lags.slice(from, from + mostLags)
        const top = Math.max(...shown.map((l) => Math.abs(l.correlation)), v.noise, 0.01)
        const wide = W / shown.length
        const flip = best.correlation < 0
        const lines = mine && other && mine.length > 1 && other.length > 1
        return (
          <>
            {lines && (
              <>
                <Plot height={96} label={`${partner}, ${a.symbol}`}>
                  <path className="warn" d={path(spread(other.map((b) => (flip ? -b.close : b.close)), 96))} />
                  <path className="blue" d={path(spread(mine.map((b) => b.close), 96))} />
                </Plot>
                <Key items={[['warn', flip ? s.flipped(partner) : partner, true], ['blue', a.symbol, true]]} />
              </>
            )}
            <div>
              <p className="caption">{s.perLag}</p>
              <Plot height={58} label={s.perLag}>
                {shown.map((l, i) => {
                  const high = (Math.abs(l.correlation) / top) * 36
                  const on = v.leader !== 'none' && l === best
                  return <g key={l.lag}><rect className={on ? 'fill-blue' : 'fill-faint'} x={i * wide + 4} y={40 - high} width={wide - 8} height={high} /><text className={on ? 'on' : ''} x={(i + 0.5) * wide} y={54} textAnchor="middle">{num(l.lag, 0)}</text></g>
                })}
              </Plot>
            </div>
            <Pair name={s.lead}>{v.leader === 'none' ? s.noLead : s.leadOf(v.by, num(Math.abs(best.correlation), 2, 2))}</Pair>
            {choose}
          </>
        )
      }}
    </Given>
  )
}

export function SmtCard(props: CardProps) {
  const { a, state, onShow } = props
  const [partner, choose] = usePartner('smt', props)
  const x = useStudy<'smtDivergence'>(partner ? { tool: 'smtDivergence', a: a.symbol, b: partner, timeframe: 'M15' } : null)
  const mine = useBars(a.symbol, 'M15', 150)
  const other = useBars(partner, 'M15', 150)
  const at = useCell(now) + (state.clockOffset ?? 0) * 1000
  if (!partner) return <Card badge={<Badge>{s.unavailable}</Badge>}><Missing>{s.noPartner}</Missing></Card>
  return (
    <Given answer={x} says={tell.smt} badge={() => <Badge>M15</Badge>}>
      {(v) => {
        const d = v.weak ? undefined : v.divergences[0]
        const draw = (side: 'a' | 'b', bars: typeof mine) => {
          if (!d || !bars) return null
          const first = bars.findIndex((b) => b.time * 1000 >= d.from)
          const last = bars.findIndex((b) => b.time * 1000 >= d.to)
          // Too long ago for the candles at hand.
          if (first < 1 || last <= first) return null
          const seen = bars.slice(Math.max(0, first - 14), last + 12)
          const [i, j] = [first - Math.max(0, first - 14), last - Math.max(0, first - 14)]
          const ys = spread([...seen.map((b) => b.close), d[side][0], d[side][1]], 70, 14)
          const x = (n: number) => (n / Math.max(1, seen.length - 1)) * W
          const [p, q] = [ys.at(-2)![1], ys.at(-1)![1]]
          const text = `${side === 'a' ? v.a : v.b}: ${swingsOf(d, side, v.inverse)}`
          return (
            <Plot height={70} label={text}>
              <path className="ink" d={path(seen.map((_, n) => [x(n), ys[n]![1]]))} />
              <path className="warn thick" d={path([[x(i), p], [x(j), q]])} />
              <circle className="fill-warn" cx={x(i)} cy={p} r={3} /><circle className="fill-warn" cx={x(j)} cy={q} r={3} />
              <text className="on" x={0} y={10}>{text}</text>
            </Plot>
          )
        }
        return (
          <>
            {draw('a', mine)}
            {d && <hr />}
            {draw('b', other)}
            {d && <p className="pair"><small>{(d.direction === 'down' ? s.bearishSign : s.bullishSign)(momentOf(d.to, at))}</small><button className="link" onClick={() => onShow(d.to)}>{s.inChart}</button></p>}
            {choose}
          </>
        )
      }}
    </Given>
  )
}

// Statistics

const odds = (o: SweepOdds, hour: number): number => ((o.hours.find((h) => h.at === hour)?.swept ?? 0) / o.cases) * 100

export function Sessions({ a, state }: CardProps) {
  const x = useStudy<'sessionStatistics'>({ tool: 'sessionStatistics', symbol: a.symbol })
  const at = useCell(now) + (state.clockOffset ?? 0) * 1000
  const today = a.volatility.dayRange
  return (
    <Given answer={x} says={(v) => (v.days ? tell.dayRange(v.days, today)[0] : s.fewCandles)}>
      {({ days, sweeps, asiaSweeps = [] }) => {
        const asia = sweeps.filter((o) => o.kind === 'asia' && o.cases > 0).sort((p, q) => Number(q.high) - Number(p.high))
        const hours = Array.from({ length: 11 }, (_, i) => i + 7)
        const most = Math.max(...asia.flatMap((o) => hours.map((h) => odds(o, h))), 1)
        const week = asiaSweeps.filter((d) => d.days > 0)
        const mostOfWeek = Math.max(...week.flatMap((d) => hours.map((h) => d.hours[h] ?? 0)), 1)
        const bins = days?.histogram ?? []
        const top = Math.max(...bins.map((b) => b.days), 1)
        const wide = W / Math.max(1, bins.length)
        const [low, high] = [bins[0]?.from ?? 0, bins.at(-1)?.to ?? 1]
        const middle = days ? ((days.range.median - low) / (high - low || 1)) * W : 0
        return (
          <>
            {days && (
              <div>
                <p className="caption">{s.dayRanges(days.basis.count)}</p>
                <Plot height={84} label={s.dayRanges(days.basis.count)}>
                  {bins.map((b, i) => {
                    const height = (b.days / top) * 52
                    const here = today !== null && today >= b.from && (today < b.to || i === bins.length - 1)
                    return <g key={b.from}><rect className={here ? 'fill-blue' : 'fill-soft'} x={i * wide + 2} y={66 - height} width={wide - 4} height={height} />{i % 2 === 0 && <text x={i * wide} y={80}>{num(b.from, 0)}</text>}</g>
                  })}
                  <path className="ink dashed" d={`M${middle.toFixed(1)} 0V66`} />
                  <text className="on" x={middle > W * 0.65 ? middle - 6 : middle + 6} y={9} textAnchor={middle > W * 0.65 ? 'end' : 'start'}>{s.middle(pips(days.range.median, a.unit))}</text>
                </Plot>
                {today !== null && <Pair name={s.todayRange(pips(today, a.unit))}>{tell.dayRange(days, today)[1]}</Pair>}
              </div>
            )}
            {week.length > 0 && (
              <div>
                <p className="caption">{s.asiaSweeps}</p>
                <table className="heat hours">
                  <tbody>
                    {week.map((d) => (
                      <tr key={d.weekday} className={d.weekday === new Date(at).getUTCDay() ? 'today' : ''}>
                        <th>{s.weekdays[d.weekday - 1]}</th>
                        {hours.map((h) => <td key={h} className={d.weekday === new Date(at).getUTCDay() && new Date(at).getUTCHours() === h ? 'now' : ''} style={{ background: `color-mix(in srgb, var(--blue) ${Math.round(5 + ((d.hours[h] ?? 0) / mostOfWeek) * 65)}%, transparent)` }}>{num(d.hours[h] ?? 0, 0)}</td>)}
                      </tr>
                    ))}
                  </tbody>
                  <tfoot><tr><td />{hours.map((h) => <th key={h}>{h}</th>)}</tr></tfoot>
                </table>
              </div>
            )}
            {week.length === 0 && asia.length > 0 && (
              <div>
                <p className="caption">{s.asiaSweeps}</p>
                <table className="heat hours">
                  <tbody>
                    {asia.map((o) => (
                      <tr key={String(o.high)}>
                        <th>{o.high ? s.high : s.low}</th>
                        {hours.map((h) => <td key={h} className={new Date(at).getUTCHours() === h ? 'now' : ''} style={{ background: `color-mix(in srgb, var(--blue) ${Math.round(5 + (odds(o, h) / most) * 65)}%, transparent)` }}>{num(odds(o, h), 0)}</td>)}
                      </tr>
                    ))}
                  </tbody>
                  <tfoot><tr><td />{hours.map((h) => <th key={h}>{h}</th>)}</tr></tfoot>
                </table>
              </div>
            )}
          </>
        )
      }}
    </Given>
  )
}

export function RegimeCard({ a, state }: CardProps) {
  const at = useCell(now) + (state.clockOffset ?? 0) * 1000
  const x = useStudy<'regime'>({ tool: 'regime', symbol: a.symbol, timeframe: a.timeframe })
  return (
    <Given answer={x} says={(v) => tell.regime(v, at)} badge={() => <Badge>{a.timeframe}</Badge>}>
      {(v) => {
        const ratio = v.variance.reduce<(typeof v.variance)[number] | null>((m, r) => (!m || Math.abs(r.z) > Math.abs(m.z) ? r : m), null)
        const states = v.states?.distinct ? v.states : null
        const sure = states && Math.round(states.volatileNow)
        const p = v.phases
        return (
          <>
            {p && (
              <div>
                <div className="shares">{([['trend', p.trend, 'full'], ['range', p.range, 'soft'], ['highVolatility', p.highVolatility, 'faint']] as const).map(([name, share, kind]) => <span key={name} className={kind} title={`${s.phases[name]} ${withPercent(num(share, 0))}`} style={{ flex: `${Math.max(12, share)} 1 0` }}>{share >= 20 && name !== 'highVolatility' ? `${s.phases[name]} ${withPercent(num(share, 0))}` : withPercent(num(share, 0))}</span>)}</div>
                <p className="pair"><small>{s.threeStates}</small><small>{s.volatile} {withPercent(num(p.highVolatility, 0))}</small></p>
              </div>
            )}
            {!p && sure !== null && (
              <div>
                <div className="shares">{[[s.calm, 100 - sure, 'soft'], [s.volatile, sure, 'full']].map(([name, share, kind]) => <span key={name} className={kind as string} style={{ flex: `${Math.max(12, share as number)} 1 0` }}>{(share as number) >= 30 ? `${name} ${withPercent(String(share))}` : withPercent(String(share))}</span>)}</div>
                <p className="pair"><small>{s.twoStates}</small><small>{s.volatile} {withPercent(String(sure))}</small></p>
              </div>
            )}
            <Pair name={s.hurst}>{num(v.hurst, 2, 2)}, {v.hurst > 0.55 ? s.ratherTrend : v.hurst < 0.45 ? s.ratherRange : s.chance}</Pair>
            {ratio && <Pair name={s.variance}>{num(ratio.ratio, 2, 2)}, {Math.abs(ratio.z) < 2 ? s.chance : ratio.ratio > 1 ? s.ratherTrend : s.ratherRange}</Pair>}
            {p && <Pair name={s.since}>{momentOf(p.since, at)}{p.before && p.before !== 'unclear' && `, ${s.before(s.phases[p.before])}`}</Pair>}
            {p && !p.distinct && <p className="hint">{s.notDistinct}</p>}
          </>
        )
      }}
    </Given>
  )
}

export function Expected({ a }: CardProps) {
  const x = useStudy<'expectedMove'>({ tool: 'expectedMove', symbol: a.symbol })
  const bars = useBars(a.symbol, 'M15', 24)
  return (
    <Given answer={x} says={(v) => tell.expected(v, a.unit)}>
      {(v) => {
        const height = 110
        const pip = pipOf(a.symbol, a.digits).size
        const past = (bars ?? []).map((b) => (b.close - v.price) / pip)
        const most = Math.max(v.wide, ...past.map(Math.abs), 0.1) * 1.1
        const y = (far: number) => height / 2 - (far / most) * (height / 2)
        const [from, to] = [W * 0.36, W - 46]
        const steps = Array.from({ length: 25 }, (_, i) => i / 24)
        const side = (far: number) => steps.map((k): [number, number] => [from + k * (to - from), y(far * Math.sqrt(k))])
        const area = (far: number) => `${path(side(far))}${path(side(-far).reverse()).replace('M', 'L')}z`
        // Two numbers need their height of text.
        const outer = Math.max(y(v.wide), 8)
        const inner = Math.max(y(v.usual), outer + 13)
        return (
          <>
            <Plot height={height} label={tell.expected(v, a.unit)}>
              <path className="area faint" d={area(v.wide)} /><path className="area" d={area(v.usual)} />
              {past.length > 1 && <path className="ink" d={path(past.map((far, i) => [(i / (past.length - 1)) * from, y(far)]))} />}
              <path className="dashed muted" d={`M${from} ${height / 2}H${to}`} />
              {[[outer, v.wide], [inner, v.usual]].map(([at, far]) => <g key={at}><text x={W} y={at! + 4} textAnchor="end">+{num(far!)}</text><text x={W} y={height - at! + 4} textAnchor="end">−{num(far!)}</text></g>)}
            </Plot>
            <Key items={[['area', s.in68], ['area faint', s.in90]]} />
            <Pair name={s.until(clock(v.until))}>{s.range(price(v.low, a.digits), price(v.high, a.digits))}</Pair>
          </>
        )
      }}
    </Given>
  )
}

/** The cones, and below them what the analysis knows without them. */
export function Volatility({ a }: CardProps) {
  const x = useStudy<'volatilityCones'>({ tool: 'volatilityCones', symbol: a.symbol })
  const { dayRange, dayExpected, atr } = a.volatility
  const mine = atr.find((t) => t.timeframe === a.timeframe) ?? atr[0]
  const below = (
    <>
      {dayRange !== null && dayExpected !== null && <Pair name={w.dayRange}>{w.usually(num(dayRange), pips(dayExpected, a.unit))}</Pair>}
      {mine && <Pair name={`ATR ${mine.timeframe}`} hint={w.atrHint}>{pips(mine.pips, a.unit)}</Pair>}
    </>
  )
  return (
    <Given answer={x} says={(v) => tell.cone(v.cones[0]?.rank ?? 50)} below={below}>
      {({ cones, ranges }) => {
        const [low, high] = [Math.min(...cones.flatMap((c) => [c.low, c.now])), Math.max(...cones.flatMap((c) => [c.high, c.now]))]
        const at = (i: number) => 14 + (i / Math.max(1, cones.length - 1)) * (W - 36)
        const line = (of: 'low' | 'high' | 'median' | 'now') => path(cones.map((c, i) => [at(i), 6 + ((high - c[of]) / (high - low || 1)) * 76]))
        return (
          <>
            <Plot height={104} label={s.tenth}>
              <path className="faint" d={line('high')} /><path className="dashed muted" d={line('median')} /><path className="faint" d={line('low')} /><path className="blue thick" d={line('now')} />
              {cones.map((c, i) => <text key={c.days} x={at(i)} y={100} textAnchor="middle">{s.daysShort(c.days)}</text>)}
            </Plot>
            <Key items={[['blue', s.now, true], ['muted', s.median, true], ['faint', s.tenth, true]]} />
            {ranges && <Pair name="Parkinson / Garman-Klass" hint={s.ofDays(ranges.days)}>{s.perYear(`${withPercent(num(ranges.parkinson))} / ${withPercent(num(ranges.garmanKlass))}`)}</Pair>}
          </>
        )
      }}
    </Given>
  )
}

/** The ticks of each hour, today and usually. */
export function Hours({ symbol }: { symbol: string }) {
  const bars = useBars(symbol, 'H1', 24 * 30)
  const all = bars ? hoursOf(bars) : []
  const until = all.findLastIndex((h) => h.now !== null)
  const shown = all.slice(0, Math.min(24, Math.max(until + 2, 12)))
  const most = Math.max(...shown.flatMap((h) => [h.now ?? 0, h.usual ?? 0]))
  if (until < 0 || most <= 0) return null
  const wide = W / shown.length
  const y = (v: number) => 80 - (v / most) * 74
  return (
    <div>
      <Plot height={96} label={`${s.today}, ${s.usualThen}`}>
        {shown.map((h, i) => h.now !== null && <rect key={h.hour} className={i === until ? 'fill-blue' : 'fill-soft'} x={i * wide + 2} y={y(h.now)} width={wide - 4} height={80 - y(h.now)} />)}
        <path className="ink" d={path(shown.flatMap((h, i): [number, number][] => (h.usual === null ? [] : [[(i + 0.5) * wide, y(h.usual)]])))} />
        {shown.map((h, i) => h.hour % 6 === 0 && <text key={h.hour} x={i * wide} y={93}>{String(h.hour).padStart(2, '0')}:00</text>)}
      </Plot>
      <Key items={[['blue', s.today], ['ink', s.usualThen, true]]} />
    </div>
  )
}

// The account

const toTrade = (c: Closed): Trade => ({
  symbol: c.symbol, side: c.side, volume: c.volume, openTime: c.openTime * 1000, openPrice: c.openPrice, closeTime: c.closeTime * 1000, closePrice: c.closePrice, profit: c.profit, stopLoss: c.stopLoss ?? null,
})

/** Which trades count. The simulated ones are only there in their mode. */
interface Chosen { origin: Origin; trades: Trade[] | null; can: (o: Origin) => boolean; of: (o: Exclude<Origin, 'broker'>) => Trade[]; pick: ReactNode; usePaper: (least: number) => ReactNode }
export function useOrigin(kept?: [Origin, (o: Origin) => void]): Chosen {
  const mode = useCell(venue.mode)
  // A closed trade changes the account.
  useCell(venue.portfolio)
  useCell(venue.paperAccount)
  const own = useState<Origin>('broker')
  const [chosen, setChosen] = kept ?? own
  const paper = venue.paperTrades()
  // The past is gone when it is left, the paper account stays.
  const can = (o: Origin) => o === 'broker' || o === mode || (o === 'paper' && paper.length > 0)
  const origin = can(chosen) ? chosen : 'broker'
  const of = (o: Exclude<Origin, 'broker'>) => (o === 'paper' ? paper : mode === 'replay' ? venue.book()?.saved().closed ?? [] : []).map(toTrade).slice(-2000)
  const trades = origin === 'broker' ? null : of(origin)
  return {
    origin, trades, can, of,
    pick: <div className="segments" role="group" aria-label={s.source}>{(['broker', 'paper', 'replay'] as const).map((o) => <button key={o} aria-pressed={o === origin} disabled={!can(o)} onClick={() => setChosen(o)}>{s.sources[o]}</button>)}</div>,
    usePaper: (least) => origin === 'broker' && paper.length >= least && <div className="paper"><span>{s.paperWorks}</span><button type="button" className="second" onClick={() => setChosen('paper')}>{s.takePaper}</button></div>,
  }
}

/** Fewer trades tell too little. */
const least = 30

/** With a limit or a target of the account rules there is something to reach or to break. */
const byRules = (v: MonteCarlo) => v.byRules && (v.targetReached !== null || v.anyBroken !== null)

export function MonteCarloCard({ onConfig }: CardProps) {
  const store = useContext(Asking)!
  const { simulation: sim } = useSyncExternalStore(store.subscribe, store.snapshot)
  const { origin, trades: all, pick, usePaper } = useOrigin([sim.trades, (trades) => void store.change({ simulation: { ...store.snapshot().simulation, trades } })])
  // The broker does not tell the first stop of a closed trade.
  const risk = origin === 'broker' ? null : sim.risk
  const trades = risk === null ? all : all!.filter((t) => t.stopLoss)
  const none = trades !== null && trades.length < least
  const rules = useCell(live.rules).profile
  const got = useStudy<'monteCarlo'>(none ? null : {
    tool: 'monteCarlo', horizon: sim.days, ...(trades && { trades }), ...(sim.perDay && { tradesPerDay: sim.perDay }), ...(risk && { riskPerTrade: risk }),
  }, JSON.stringify(rules))
  const x: typeof got = got.kind === 'ready' && got.value.trades < least ? { kind: 'few' } : got
  const currency = live.portfolio.value?.currency ?? ''
  const link = <button className="link" onClick={onConfig}><Icon name="sliders" size={13} />{s.rules}</button>
  if (none) return <Card says={s.stillTrades(least - trades.length)}>{pick}<progress max={least} value={trades.length} /><p className="hint">{risk === null ? s.ofTrades(trades.length) : s.ofStops(trades.length)}</p>{link}</Card>
  return (
    <Given answer={x} few={<>{s.needTrades}{usePaper(least)}</>} top={pick} says={(v) => (byRules(v) ? s.withRules : v.dailyBroken !== null ? tell.risk(v.dailyBroken, 'daily') : v.maxBroken !== null ? tell.risk(v.maxBroken, 'max') : tell.risk(null, 'daily'))}>
      {(v) => {
        const steps = v.path?.length > 1 ? v.path : [{ day: 0, balance: [v.start, v.start, v.start, v.start, v.start] }, { day: v.horizon, balance: v.balance }]
        const all = [...steps.flatMap((p) => [p.balance[0]!, p.balance[4]!]), v.start, ...(v.maxFloor === null ? [] : [v.maxFloor])]
        const [low, high] = [Math.min(...all), Math.max(...all)]
        const right = W - 58
        const y = (value: number) => 8 + ((high - value) / (high - low || 1)) * 120
        const along = (of: number): [number, number][] => steps.map((p) => [(p.day / Math.max(1, v.horizon)) * right, y(p.balance[of]!)])
        const wedge = (a: number, b: number) => `${path([...along(a), ...along(b).reverse()])}z`
        const p50 = v.balance[2]
        const whole = (value: number) => num(value, 0)
        const labels = [[y(v.start), whole(v.start), ''], [y(p50), whole(p50), 'blue'], ...(v.maxFloor === null ? [] : [[y(v.maxFloor), whole(v.maxFloor), 'red']])] as [number, string, string][]
        const apartLabels = labels.sort((a, b) => a[0] - b[0]).reduce<[number, string, string][]>((done, l) => [...done, [Math.max(l[0], (done.at(-1)?.[0] ?? -99) + 13), l[1], l[2]]], [])
        return (
          <>
            {byRules(v) ? (
              <dl className="plan-boxes chances">
                {([[s.reached, v.targetReached], [s.brokenBefore, v.anyBroken], [s.stillOpen, v.stillOpen]] as const).map(([name, share]) => (
                  <div key={name}><dd>{share === null ? '–' : withPercent(num(share, 0))}</dd><dt>{name}</dt></div>
                ))}
              </dl>
            ) : <dl className="plan-boxes two large">
              {([[s.dailyBroken, v.dailyBroken], [s.maxBroken, v.maxBroken]] as const).map(([name, share]) => (
                <div key={name}><dt>{name}</dt><dd className={share !== null && share > 10 ? 'yellow' : ''}>{share === null ? '–' : withPercent(num(share, share < 10 ? 1 : 0))}</dd><dd>{share === null ? s.notSet : s.inDays(v.horizon)}</dd></div>
              ))}
            </dl>}
            <Plot height={150} label={s.fan}>
              <path className="area faint" d={wedge(0, 4)} /><path className="area" d={wedge(1, 3)} /><path className="blue thick" d={path(along(2))} />
              <path className="dashed muted" d={`M0 ${y(v.start)}H${right}`} />
              {v.maxFloor !== null && <path className="red" d={`M0 ${y(v.maxFloor)}H${right}`} />}
              {apartLabels.map(([at, text, kind]) => <text key={text + kind} className={kind} x={W} y={at + 4} textAnchor="end">{text}</text>)}
              <text x={0} y={147}>{s.today}</text><text x={right} y={147} textAnchor="end">{s.days(v.horizon)}</text>
            </Plot>
            <p className="pair"><small>{s.tradesPerDay(v.trades, num(sim.perDay ?? v.trades / Math.max(1, v.days)))}</small>{link}</p>
            <p className="hint">{s.fan}. {origin === 'broker' ? s.simNote : `${s.sources[origin]}, ${currency}. ${s.simNote}`}{risk !== null && ` ${s.inR(num(risk, 2))}`}</p>
          </>
        )
      }}
    </Given>
  )
}

const isInR = (t: { withRisk?: number; trades: number }) => (t.withRisk ?? 0) * 2 > t.trades

export function ExcursionCard({ a }: CardProps) {
  const { trades, pick } = useOrigin()
  const none = trades !== null && trades.length === 0
  const x = useStudy<'excursions'>(none ? null : { tool: 'excursions', ...(trades && { trades }) })
  if (none) return <Card badge={<Badge>{s.few}</Badge>}>{pick}<p className="hint">{s.noTrades}</p></Card>
  const symbolOf = (all: { symbol: string; trades: number }[]) => all.find((t) => t.symbol === a.symbol) ?? all.toSorted((p, q) => q.trades - p.trades)[0]
  return (
    <Given
      answer={x} few={s.noTrades} top={pick} badge={(v) => { const t = symbolOf(v.symbols); return t && <Badge>{t.symbol}</Badge> }}
      says={(v) => { const t = v.symbols.length ? v.symbols.find((q) => q === symbolOf(v.symbols)) : undefined; return t && isInR(t) ? tell.stop(t.winnersMaeR?.[2] ?? null, 'R') : tell.stop(t?.winnersMae?.[2] ?? null, t ? unitOf(t.symbol) : 'pips') }}
    >
      {(v) => {
        const mine = v.symbols.find((q) => q === symbolOf(v.symbols))
        if (!mine) return <p className="hint">{s.noTrades}</p>
        // Only in R if the stop of most trades is known, else in pips.
        const inR = isInR(mine)
        const dots = v.trades.filter((t) => t.symbol === mine.symbol && (!inR || t.risk)).map((t) => (inR ? { ...t, mae: t.mae / t.risk!, mfe: t.mfe / t.risk! } : t))
        const [right, top] = [Math.max(...dots.map((t) => t.mae), inR ? 0.1 : 1) * 1.08, Math.max(...dots.map((t) => t.mfe), inR ? 0.1 : 1) * 1.08]
        const tick = (value: number) => (inR ? `${num(value, 1, 1)} R` : num(value, value < 10 ? 1 : 0))
        const px = (value: number) => 34 + (value / right) * (W - 40)
        const py = (value: number) => 148 - (value / top) * 136
        const safe = (inR ? mine.winnersMaeR : mine.winnersMae)?.[2] ?? null
        const unit = unitOf(mine.symbol)
        return (
          <>
            <Plot height={170} label={s.axes}>
              <path className="faint" d={`M34 8V148H${W}`} />
              {[0, 0.5, 0.9].map((k) => <g key={k}><text x={28} y={py(top * k) + 4} textAnchor="end">{tick(top * k)}</text>{k > 0 && <text x={px(right * k)} y={164} textAnchor="middle">−{tick(right * k)}</text>}</g>)}
              {dots.map((t, i) => <circle key={i} className={t.result > 0 ? 'fill-up' : 'fill-down'} cx={px(t.mae)} cy={py(t.mfe)} r={2.6} />)}
              {safe !== null && <><path className="warn dashed" d={`M${px(safe)} 14V148`} /><text className="warn" x={Math.min(px(safe), W - 30)} y={9} textAnchor="middle">−{inR ? `${num(safe, 2, 2)} R` : num(safe)}</text></>}
            </Plot>
            <Key items={[['up', s.winners], ['down', s.losers]]} />
            <p className="hint">{s.axes}{inR && ` ${s.whatIsR}`}</p>
            {safe !== null && <Pair name={s.ofWinners}>{s.neverBelow(inR ? `${num(safe, 2, 2)} R` : pips(safe, unit))}</Pair>}
          </>
        )
      }}
    </Given>
  )
}

const unitOf = (symbol: string): 'pips' | 'points' => (pipOf(symbol, /^[A-Z]{6}/.test(symbol) && !/^(BTC|ETH)/.test(symbol) ? 5 : 1).pips ? 'pips' : 'points')

export function ExposureCard() {
  const account = useCell(live.portfolio)
  const practice = useCell(venue.mode) !== 'broker'
  const none = account !== null && account.positions.length === 0
  // Asks at once when a position changes, not only twice a minute. Its price alone changes nothing here.
  const held = account?.positions.map((p) => [p.ticket, p.volume, p.sl].join(' ')).join()
  const x = useStudy<'exposure'>(none ? null : { tool: 'exposure' }, held)
  const badge = practice && <Badge>{s.brokerAccount}</Badge>
  if (none) return <Card says={s.noPositions} badge={badge} />
  return (
    <Given answer={x} few={s.noPositions} says={tell.exposure} badge={() => badge}>
      {(v) => (
        <>
          <Sides rows={[...v.currencies.map((c) => ({ name: c.currency, value: c.net })), ...v.assets.map((q) => ({ name: q.symbol, value: q.net }))].map((r) => ({ ...r, text: `${r.value > 0 ? '+' : ''}${money(Math.round(r.value), v.currency).replace(/[.,]00(?=\D*$)/, '')}` }))} />
          {v.stopRisk !== null && v.stopRisk !== 0 && <Pair name={s.stopRisk}>{money(v.stopRisk, v.currency)}</Pair>}
          {v.withoutStop.length > 0 && <Note>{s.noStop(v.withoutStop.join(', '))}</Note>}
          {v.notComputable.length > 0 && <Note>{s.notComputable(v.notComputable.join(', '))}</Note>}
        </>
      )}
    </Given>
  )
}

// Order flow

const quarter = 15 * 60_000

export function PulseCard({ a, state: account }: CardProps) {
  const { state, book } = useBook(a.symbol)
  const share = book && buyers(book)
  const x = useStudy<'pulse'>({ tool: 'pulse', symbol: a.symbol })
  const swept = useStudy<'sweeps'>({ tool: 'sweeps', symbol: a.symbol, timeframe: 'M1' })
  const held = useStudy<'absorption'>({ tool: 'absorption', symbol: a.symbol, timeframe: 'M1' })
  const at = useCell(now) + (account.clockOffset ?? 0) * 1000
  const atr = a.volatility.atr.find((t) => t.timeframe === a.timeframe)?.pips
  const store = useContext(Asking)!
  const { pulse: level } = useSyncExternalStore(store.subscribe, store.snapshot)
  return (
    <Given answer={x} few={s.recording} says={(v) => { const m = mainWindow(v); return m ? tell.pulse(m) : s.recording }}>
      {(v) => {
        const m = mainWindow(v)
        if (!m) return <p className="hint">{s.recording}</p>
        const far = atr ? m.deviation / atr : null
        const sweeps = swept.kind === 'ready' ? swept.value.sweeps.filter((e) => e.back >= at - quarter).length : null
        const calm = held.kind === 'ready' ? !held.value.places.some((p) => p.to >= at - quarter) : null
        const buying = (m.pressure + 100) / 2
        return (
          <>
            <div className="gauges">
              <Gauge name={s.gauges.pressure} share={buying / 100} text={withPercent(num(buying, 0))} strong={Math.max(buying, 100 - buying) >= level.pressure} />
              <Gauge name={s.gauges.deviation} share={far === null ? 0.5 : 0.5 + far / 4} text={far === null ? `${signed(m.deviation)} ${unitName(a.unit, m.deviation)}` : `${signed(far)} ATR`} strong={far !== null && Math.abs(far) >= level.deviation} />
              {m.speed !== null && <Gauge name={s.gauges.speed} share={m.speed / 2} text={`${num(m.speed)}×`} strong={m.speed >= level.speed} />}
              {sweeps !== null && <Gauge name={s.gauges.sweeps} share={sweeps / 4} text={s.perQuarter(sweeps)} strong={sweeps >= level.sweeps} />}
              {calm !== null && <Gauge name={s.gauges.absorption} share={calm ? 0.2 : 0.8} text={calm ? s.low2 : s.high2} strong={!calm} />}
              {share === null ? <Absent name={s.gauges.book} text={s.absent} hint={(state === 'live' ? depthWords.begins : depthWords.states[state]).says} /> : <Gauge name={s.gauges.book} share={share / 100} text={withPercent(num(share, 0))} strong={false} />}
            </div>
            <p className="pair"><small>{s.orange}</small><small>{s.ofMinutes(m.minutes)}</small></p>
          </>
        )
      }}
    </Given>
  )
}

/** Sweeps and absorptions of the chart, the newest first. */
export function Spots({ a, state }: CardProps) {
  const x = useStudy<'sweeps'>({ tool: 'sweeps', symbol: a.symbol, timeframe: a.timeframe })
  const y = useStudy<'absorption'>({ tool: 'absorption', symbol: a.symbol, timeframe: a.timeframe })
  const at = useCell(now) + (state.clockOffset ?? 0) * 1000
  const held = y.kind === 'ready' ? y.value.places : []
  const all = (v: Extract<Studied, { tool: 'sweeps' }>['result'] & object) => [
    ...v.sweeps.map((e) => ({ time: e.back, text: tell.swept(e, levelShort(e.kind as LevelKind, e.direction === 'down')), at: e.extreme, kind: e.direction === 'down' ? 'red' : 'green' })),
    ...held.map((p) => ({ time: p.to, text: tell.absorbed(p), at: p.direction === 'down' ? p.high : p.low, kind: 'yellow' })),
  ].sort((p, q) => q.time - p.time).slice(0, 5)
  return (
    <Given answer={x} says={(v) => { const l = all(v); return l[0] ? tell.spots(l.length, shortMoment(l[0].time, at)) : s.noSpots }} badge={() => <Badge>{a.timeframe}</Badge>}>
      {(v) => all(v).length > 0 && <ol className="spots">{all(v).map((e, i) => <li key={i}><time>{shortMoment(e.time, at)}</time><i className={e.kind} /><span>{e.text}</span><small>{price(e.at, a.digits)}</small></li>)}</ol>}
    </Given>
  )
}

/** The speed and the spread of the last hours, as far as they were recorded. */
export function useFlow({ a }: CardProps) {
  const x = useStudy<'flow'>({ tool: 'flow', symbol: a.symbol, timeframe: 'M5', count: 48 })
  const flow = x.kind === 'ready' ? x.value : null
  const latest = flow?.slots.at(-2) ?? flow?.slots.at(-1)
  return {
    tempo: flow && latest && flow.speedNow !== null ? { rate: s.perSecond(num(latest.ticks / 300)), against: s.timesNormal(num(flow.speedNow)) } : null,
    history: flow && flow.slots.length > 1 ? (
      <div>
        <p className="pair"><small>{s.spreadSince(clock(flow.slots[0]!.time))}</small><small>{s.most(pips(Math.max(...flow.slots.map((q) => q.widest)), a.unit))}</small></p>
        <Plot height={54} label={s.spreadSince(clock(flow.slots[0]!.time))}>
          {flow.slots.map((q, i) => {
            const height = (q.widest / Math.max(...flow.slots.map((o) => o.widest), 0.01)) * 50
            return <rect key={q.time} className={(q.spreadRatio ?? 1) >= 2 ? 'fill-warn' : 'fill-muted'} x={(i * W) / 48 + 1} y={54 - height} width={W / 48 - 2} height={height} />
          })}
        </Plot>
      </div>
    ) : null,
    badge: flow ? badgeOf(flow.basis) : null,
  }
}
