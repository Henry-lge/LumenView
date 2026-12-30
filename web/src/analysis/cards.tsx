import { type ComponentType, useContext } from 'react'
import type { State, SymbolInfo } from '../api'
import { BookCard, WallCard } from '../depth/Cards'
import { WallDialog } from '../depth/Dialogs'
import { Sentiment, SentimentSettings } from '../feeds/Sentiment'
import { price } from '../format'
import { Icon } from '../icons'
import { live, now, useCell } from '../live'
import { CotReport, Rates } from '../markets/Cards'
import { DaysCard, HistoryCard, LogCard, RulesCard } from '../rules/Cards'
import { t } from '../strings'
import { distance as apart } from '../trading/pips'
import { Badge, Card, Frame } from './Card'
import { Arrow, Bars, Meter } from './graphics'
import type { OwnId } from './own'
import { isNow, isPast } from './plan'
import { PulseDialog } from './PulseDialog'
import { SetupDialog } from './SetupDialog'
import { SimulationDialog } from './SimulationDialog'
import type { AnalysisStore } from './store'
import type { Analysis, Level } from './types'
import { Correlation, ExcursionCard, Expected, ExposureCard, Hours, LeadLag, MonteCarloCard, PulseCard, RegimeCard, Sessions, SmtCard, Spots, Strength, useFlow, Volatility } from './studyCards'
import { s } from './studyWords'
import { BarrierCard, DivergenceCard, EquityCard, SourceCard, TriggerCard, VolumeDivergence } from './tradeCards'
import type { CardId } from './views'
import {
  atrs, biasNames, checkShort, distance, gradeNames, levelName, levelShort, lotsText, moment, number, pips, riskText, say, stateNames,
  structureOf, sweepFor, trendNames, w,
} from './words'

export interface CardProps {
  a: Analysis
  state: State
  /** Everything the broker has. */
  symbols: ReadonlyMap<string, SymbolInfo>
  /** Puts the plan into the chart as a draft. null while no order can go out. */
  onPlan: ((a: Analysis) => void) | null
  /** Moves the chart to a time on the server's clock. */
  onShow: (time: number) => void
  /** Opens the rules for the risk. */
  onRules: () => void
  /** The symbols of the watchlist. */
  watched: string[]
  /** Opens the data sources. */
  onSources: () => void
  /** Opens the settings of this card, if it has some. */
  onConfig: () => void
}

interface Kind {
  body: ComponentType<CardProps>
  /** What its menu offers besides the usual. */
  rules?: true
  /** It has a window of its own for that. */
  config?: ComponentType<{ store: AnalysisStore; onClose: () => void }>
  alarm?: true
  /** Settings of its own, shown in the menu. */
  settings?: ComponentType<{ store: AnalysisStore; onSources: () => void; onClose: () => void }>
  /** The indicator that draws the same into the chart. */
  lines?: OwnId
}

const tones = { active: 'green', watch: 'yellow', none: '', noTrade: 'red' }

function Setup({ a, onPlan }: CardProps) {
  const { title: name, open, toggle, menu } = useContext(Frame)
  const { setup: s, risk: r } = a
  const tone = tones[s.state]
  const p = s.plan
  const title = <p className="title"><span className={tone === 'green' ? '' : tone}>{say.setup(a)}</span>{s.side && <b>{w.points(s.score)}</b>}</p>
  const score = (
    <div className={`confluence ${tone}`} role="img" aria-label={`${w.score} ${w.points(s.score)}`}>
      {s.checks.map((c) => <i key={c.check} className={c.met ? 'met' : ''} />)}
    </div>
  )
  if (!open) return <section className="setup brief" aria-label={name}><h2><button aria-expanded={false} title={name} onClick={toggle}>{title}{score}</button></h2>{menu}</section>
  const boxes = p && [
    [w.stop, p.stop, atrs(p.stopDistance, a.unit), distance(p.stopDistance, a.unit)],
    [w.entry, p.entry, isNow(a) ? w.atEntry : apart(p.entry - (a.price ?? p.entry), a.symbol, a.digits), undefined],
    [w.target, p.target, atrs(p.targetDistance, a.unit), distance(p.targetDistance, a.unit)],
  ] as const
  return (
    <section className="setup" aria-label={name}>
      <header><h2><button aria-expanded onClick={toggle}>{name}</button></h2><span className="space" />{menu}<span className={`chip ${tone}`}>{stateNames[s.state]}</span></header>
      {title}
      {score}
      <ul className="checks">
        {s.checks.map((c) => {
          const state = c.met === null ? w.checkOpen : c.met ? w.checkMet : w.checkMissing
          return (
            <li key={c.check} className={c.met ? 'met' : ''} title={`${c.check === 'sweep' && s.side ? sweepFor(s.side) : checkShort[c.check][1]}: ${state}`}>
              {c.met === null ? <i>?</i> : <Icon name={c.met ? 'check' : 'minus'} size={13} width={2.5} />}{checkShort[c.check][0]}<span className="sr-only">, {state}</span>
            </li>
          )
        })}
      </ul>
      {s.kind && !p && <p className="hint">{w.noPlan}</p>}
      {boxes && <dl className="plan-boxes">{boxes.map(([name, at, far, hint]) => <div key={name} title={hint}><dt>{name}</dt><dd>{price(at, a.digits)}</dd><dd>{far}</dd></div>)}</dl>}
      {p && (
        <p className="pair">
          {r.lots !== null ? <b>{lotsText(a)}</b> : <span>{r.percent === null ? w.noRisk : w.noLots(lotsText(a))}</span>}
          <small>{r.lots !== null && `${w.risk} ${riskText(a)} · `}{w.reward(p.reward)}</small>
        </p>
      )}
      {isPast(a) && <p className="hint warn">{w.past}</p>}
      {p && <button className="primary" disabled={!onPlan || isPast(a)} title={onPlan ? undefined : t.trade.offline} onClick={() => onPlan?.(a)}>{w.planIt}</button>}
    </section>
  )
}

function Bias({ a }: CardProps) {
  const c = w.columns
  return (
    <Card says={say.bias(a)}>
      <table className="matrix" aria-label={w.matrix}>
        <thead><tr>{[c.timeframe, c.trend, c.structure, c.volume, c.bias].map((h) => <th key={h}>{h}</th>)}</tr></thead>
        <tbody>
          {a.matrix.map((r) => {
            const broke = r.structure !== 'ranging' ? r.lastBreak : null
            return (
              <tr key={r.timeframe}>
                <th>{r.timeframe}</th>
                <td>{r.trend ? <Arrow way={r.trend} label={trendNames[r.trend]} /> : w.unknown}</td>
                <td title={structureOf(r)}>{broke ? <>{broke.kind === 'bos' ? 'BOS' : 'CHoCH'} <Arrow way={broke.direction} /></> : structureOf(r)}</td>
                <td title={r.volume && r.volumeRatio !== null ? w.volumeOf(r.timeframe, gradeNames[r.volume], r.volumeRatio) : w.unknown}><Bars grade={r.volume} /></td>
                <td className={r.bias === 'neutral' || !r.bias ? 'muted' : undefined}>{r.bias ? biasNames[r.bias] : w.unknown}</td>
              </tr>
            )
          })}
        </tbody>
      </table>
    </Card>
  )
}

/** How many on each side. The nearest matter, all of them are in the data. */
const mostRungs = 3

/** The nearest levels on both sides, and those just swept. */
function rungs(levels: Level[], near: number): { level: Level; names: string; full: string }[] {
  const known = levels.filter((l) => l.distance && (l.state === 'open' || l.state === 'testing' || (l.state === 'swept' && l.kind !== 'swing')))
  const out: { level: Level; of: Level[] }[] = []
  for (const level of known) {
    const last = out.at(-1)
    if (last && last.level.state === level.state && last.level.price - level.price <= near) last.of.push(level)
    else out.push({ level, of: [level] })
  }
  const above = out.filter((x) => x.level.distance!.pips > 0).slice(-mostRungs)
  const below = out.filter((x) => x.level.distance!.pips <= 0).slice(0, mostRungs)
  const all = (of: Level[], name: typeof levelName) => [...new Set(of.map((l) => name(l.kind, l.high)))].join(', ')
  // Several only fit by their short names.
  return [...above, ...below].map(({ level, of }) => {
    const full = all(of, levelName)
    return { level, full, names: full.includes(',') ? all(of, levelShort) : full }
  })
}

function Liquidity({ a }: CardProps) {
  const atr = a.levels.find((l) => l.distance?.atr)?.distance
  const near = atr?.atr && a.price !== null ? Math.abs((atr.pips / atr.atr) * 0.05) : 0
  const far = a.levels.find((x) => x.distance && x.distance.pips !== 0)
  const perPip = far && a.price !== null ? Math.abs((far.price - a.price) / far.distance!.pips) : 0
  const all = rungs(a.levels, near * perPip)
  if (a.price === null || all.length === 0) return <Card says={say.nearest(a)} />
  const split = all.filter((x) => x.level.distance!.pips > 0).length
  return (
    <Card says={say.nearest(a)}>
      <ol className="map">
        {[...all.slice(0, split), null, ...all.slice(split)].map((x) => (
          <li key={x ? `${x.level.kind} ${x.level.high} ${x.level.price}` : 'price'} className={x ? x.level.state : 'price'}>
            <b>{price(x ? x.level.price : a.price!, a.digits)}</b>
            <i />
            <span title={x?.full}>{x ? x.names : w.priceNow}{x?.level.state === 'swept' && `, ${w.swept}`}</span>
            <small title={x ? distance(x.level.distance!, a.unit) : undefined}>{x && atrs(x.level.distance!, a.unit)}</small>
          </li>
        ))}
      </ol>
    </Card>
  )
}

function Execution(props: CardProps) {
  const { a } = props
  const { data: d } = a
  const at = useCell(now)
  const quote = useCell(live.quote(a.symbol))
  const usual = d.spread !== null && d.spreadRatio ? d.spread / d.spreadRatio : null
  const limit = d.spreadOfAtr === null ? null : w.ofLimit(d.spreadOfAtr, d.spreadLimit)
  const { tempo, history, badge } = useFlow(props)
  const boxes = [
    [w.spreadNow, d.spread === null ? w.unknown : pips(d.spread, a.unit), usual === null ? '' : w.usual(number(usual))],
    tempo ? [s.tempo, tempo.rate, tempo.against] : [w.lastTick, quote ? w.ago(Math.max(0, Math.floor((at - quote.received) / 1000))) : w.unknown, w.quality[d.quality]],
  ] as const
  return (
    <Card says={say.execution(a)} light={d.quality === 'delayed' || d.spreadLight === 'red' ? 'red' : d.spreadLight === 'yellow' ? 'yellow' : ''} badge={badge}>
      <dl className="plan-boxes two">{boxes.map(([name, value, hint]) => <div key={name}><dt>{name}</dt><dd>{value}</dd>{hint && <dd>{hint}</dd>}</div>)}</dl>
      {history}
      <div>
        <p className="pair"><small>{w.spreadAtr}</small><span>{limit ?? w.unknown}</span></p>
        {limit && <Meter share={d.spreadOfAtr! / d.spreadLimit} tone={{ green: '', yellow: 'yellow', red: 'red' }[d.spreadLight ?? 'green']} label={limit} />}
      </div>
    </Card>
  )
}

function Volume({ a }: CardProps) {
  const v = a.tickVolume
  return (
    <Card says={say.volume(a)} badge={<Badge hint={w.volumeHint}>Tick Volume</Badge>}>
      {v.ratio !== null && (
        <>
          <p className="big"><strong>{number(v.ratio)}×</strong><small>{w.ofUsualTicks(a.timeframe)}</small></p>
        </>
      )}
      <Hours symbol={a.symbol} />
      <VolumeDivergence a={a} />
      {v.spike && <p className="pair" title={price(v.spike.price, a.digits)}><small>{w.spike}</small><span>{`${number(v.spike.ratio)}×, ${moment(v.spike.time)}`}</span></p>}
    </Card>
  )
}

/** What each card shows. Its words are in `cardWords`. */
export const cards: Record<CardId, Kind> = {
  setup: { body: Setup, rules: true, config: SetupDialog, alarm: true },
  bias: { body: Bias },
  liquidity: { body: Liquidity, alarm: true, lines: 'levels' },
  depth: { body: BookCard, lines: 'heatmap' },
  walls: { body: WallCard, config: WallDialog, lines: 'heatmap' },
  execution: { body: Execution },
  volume: { body: Volume, lines: 'volume' },
  volatility: { body: Volatility, lines: 'atrBands' },
  sentiment: { body: Sentiment, settings: SentimentSettings },
  rates: { body: Rates, lines: 'us10y' },
  cot: { body: CotReport, lines: 'cot' },
  rules: { body: RulesCard, rules: true },
  rulesLog: { body: LogCard },
  rulesHistory: { body: HistoryCard },
  rulesDays: { body: DaysCard },
  pulse: { body: PulseCard, config: PulseDialog },
  spots: { body: Spots },
  strength: { body: Strength },
  correlation: { body: Correlation },
  leadLag: { body: LeadLag },
  smt: { body: SmtCard },
  sessions: { body: Sessions, lines: 'sessions' },
  regime: { body: RegimeCard },
  expected: { body: Expected },
  monteCarlo: { body: MonteCarloCard, config: SimulationDialog },
  excursions: { body: ExcursionCard },
  exposure: { body: ExposureCard },
  divergences: { body: DivergenceCard, lines: 'divergences' },
  barrier: { body: BarrierCard, lines: 'barriers' },
  triggers: { body: TriggerCard },
  equity: { body: EquityCard },
  sources: { body: SourceCard },
}
