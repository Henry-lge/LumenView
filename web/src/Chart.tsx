import { type ReactNode, useEffect, useRef, useState } from 'react'
import type { AnalysisStore } from './analysis'
import type { State, SymbolInfo } from './api'
import { CandleChart } from './chart/engine'
import { isByPrice, isByVolume, isFlow, type Look } from './chart/look'
import type { Tools } from './chart/tools'
import { endOf, type Frame, isOwn } from './core/frames'
import type { Times } from './desk'
import { clockFor } from './chart/zone'
import { createSource } from './feed'
import { FlowLegend, useFlow } from './flow'
import { price } from './format'
import { now, useCell } from './live'
import { backdrop, useRecorded } from './practice/recorded'
import { replay } from './practice/replay'
import { venue } from './practice/venue'
import { locale } from './lang'
import { t } from './strings'
import { Tip } from './Tip'
import { Quick } from './trading/Quick'

interface Ohlc {
  open: number
  high: number
  low: number
  close: number
}

interface Props {
  id: string
  /** The program remembers what this one shows. */
  main: boolean
  info: SymbolInfo
  timeframe: Frame
  look: Look
  /** Other symbols as lines. */
  compare: string[]
  times: Times
  onUncompare: (symbol: string, id: string) => void
  /** Names the timeframe, for several charts at once. */
  label: boolean
  state: State
  tools: Tools
  /** Sell and buy above the candles. */
  quick: boolean
  /** The button with the indicators of this chart. */
  list: ReactNode
  /** The two get the id back. They have to stay the same functions. */
  onReady: (chart: CandleChart | null, id: string) => void
  onPoint: (time: number | null, id: string) => void
  analysis: AnalysisStore
}

export function Chart({ id, main, info, timeframe, look, compare, times, onUncompare, label, state, tools, quick, list, onReady, onPoint, analysis }: Props) {
  const box = useRef<HTMLDivElement>(null)
  const chart = useRef<CandleChart | null>(null)
  const [load, setLoad] = useState<'loading' | 'ready' | 'empty'>('loading')
  const [bar, setBar] = useState<Ohlc | null>(null)
  const market = { symbol: info.name, timeframe, digits: info.digits }
  const shown = useRef(market)
  /** The volume of a bar, if the bars go by it. */
  const [amount, setAmount] = useState<number | null>(null)

  useEffect(() => {
    const source = createSource(main)
    const others = createSource(false)
    const own = new CandleChart(box.current!, shown.current, source, tools, others)
    own.on('uncompare', (symbol) => onUncompare(symbol, id))
    chart.current = own
    let hovered: number | null = null
    const read = () => {
      const { bars } = own
      setAmount(own.amount)
      const i = hovered ?? bars.length - 1
      setBar(i < 0 ? null : { open: bars.open(i), high: bars.high(i), low: bars.low(i), close: bars.close(i) })
    }
    own.on('market', () => {
      setLoad('loading')
      hovered = null
      read()
    })
    own.on('bars', () => {
      setLoad(own.bars.length > 0 ? 'ready' : 'empty')
      read()
    })
    own.on('hover', (at) => {
      onPoint(at?.time ?? null, id)
      const next = at?.index ?? null
      if (next === hovered) return
      hovered = next
      read()
    })
    onReady(own, id)
    const detach = replay.attach(own)
    return () => {
      detach()
      onReady(null, id)
      chart.current = null
      source.close()
      others.close()
      own.destroy()
    }
  }, [id, main, tools, onReady, onPoint, onUncompare])

  useEffect(() => {
    shown.current = market
    chart.current?.setMarket(market)
  }, [market.symbol, market.timeframe, market.digits])

  useEffect(() => {
    chart.current?.setLook(look)
    setAmount(chart.current?.amount ?? null)
  }, [look, id, main, tools, onReady, onPoint])

  useEffect(() => chart.current?.setCompare(compare), [compare, id, main, tools, onReady, onPoint])
  // The measured offset moves by seconds, the clock of the axis must not.
  const offset = state.clockOffset === null ? null : Math.round(state.clockOffset / 900) * 900
  useEffect(() => chart.current?.setClock(clockFor(times.zone, offset)), [times.zone, offset, id, main, tools, onReady, onPoint])

  const { phase, at: past } = useCell(replay.state)
  const recorded = useRecorded(info.name)
  const since = recorded?.since ?? null
  useEffect(() => chart.current?.setBackdrop(phase === 'on' ? backdrop(since, past, recorded?.earlier ?? false, recorded?.origin ?? null) : null),
    [phase, since, past, recorded?.earlier, recorded?.origin, id, main, tools, onReady, onPoint])
  // Up to and including the candle that was clicked.
  useEffect(() => (phase === 'choosing' ? chart.current?.on('pick', ({ time }) => void replay.start(endOf(shown.current.timeframe, time) / 1000)) : undefined),
    [phase, id, main, tools, onReady, onPoint])

  const flow = useFlow(chart, analysis, { style: look.style, symbol: info.name, timeframe, amount, past: phase === 'on', ready: load === 'ready' })

  const quote = useCell(venue.quote(info.name))
  const at = useCell(now)
  const stale = quote !== null && !venue.isFresh(quote, at)
  useEffect(() => {
    chart.current?.setQuote(quote && !stale ? { bid: quote.bid || null, ask: quote.ask || null } : null)
  }, [quote, stale, id, main, tools, onReady, onPoint])

  // A market that rests has no candle that ends, and the replay goes by steps.
  const clock = times.countdown && phase !== 'on' && quote && !stale && state.clockOffset !== null ? at + state.clockOffset * 1000 : null
  useEffect(() => chart.current?.setNow(clock), [clock, load, timeframe, id, main, tools, onReady, onPoint])

  return (
    <section className="chart">
      <div className="readout">
        <strong>{info.name}</strong>
        {(label || isOwn(timeframe)) && <span>{timeframe}</span>}
        <span className="description">{info.description}{amount !== null && ` · ${t.look.styles[look.style]} ${amount.toLocaleString(locale)}`}{isFlow(look.style) && ` · ${timeframe} · ${t.look.styles[look.style]}`}</span>
        {bar && (
          <span className={`ohlc ${bar.close >= bar.open ? 'up' : 'down'}`}>
            {([[t.open, bar.open], [t.high, bar.high], [t.low, bar.low], [t.close, bar.close]] as const).map(([name, value]) => (
              <span key={name}><i>{name}</i>{price(value, info.digits)}</span>
            ))}
          </span>
        )}
        {phase === 'on' && recorded?.origin === 'import' && <em className="tag" title={t.practice.replay.fromFileHint}>{t.practice.replay.fromFile}</em>}
        {stale && <em className="tag" title={state.phase === 'online' ? t.staleHint : t.staleOffline}>{t.stale}</em>}
      </div>
      <div className="chart-bar">{quick && <Quick info={info} state={state} />}{list}<FlowLegend style={look.style} state={flow} /></div>
      <div className="canvas" ref={box} />
      {/* Bars of another kind hold other candles than the one it tells of. */}
      {look.tip && !isByPrice(look.style) && !isFlow(look.style) && load === 'ready' && <Tip id={id} chart={chart} canvas={box} analysis={analysis} />}
      {amount !== null && load === 'ready' && (isByVolume(look.style) || flow.since) && <p className="bar-note">{isByVolume(look.style) ? t.look.volumeNote(amount.toLocaleString(locale)) : t.look.ticksNote(amount.toLocaleString(locale), flow.since!)}</p>}
      {load !== 'ready' && <p className="overlay">{load === 'loading' ? t.loadingChart : t.noBars}</p>}
    </section>
  )
}
