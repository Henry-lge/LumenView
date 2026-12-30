import { type RefObject, useEffect, useState } from 'react'
import type { AnalysisStore } from './analysis'
import type { CandleChart } from './chart/engine'
import type { Flow } from './chart/flow'
import { type ChartStyle, isFlow } from './chart/look'
import type { Frame } from './core/frames'
import { isOwn, serverFrame } from './core/frames'
import { pick } from './lang'
import { t } from './strings'

const zero = (n: number) => String(n).padStart(2, '0')
/** The clock, and the day if that was not today. */
function since(time: number, newest: number): string {
  const [a, b] = [new Date(time), new Date(newest)]
  const clock = `${zero(a.getUTCHours())}:${zero(a.getUTCMinutes())}`
  if (a.toISOString().slice(0, 10) === b.toISOString().slice(0, 10)) return clock
  return pick(`${zero(a.getUTCDate())}.${zero(a.getUTCMonth() + 1)}. ${clock}`, `${zero(a.getUTCMonth() + 1)}/${zero(a.getUTCDate())} ${clock}`)
}

export interface FlowState {
  /** Since when ticks are recorded. */
  since: string | null
  /** Why there are candles instead. */
  why: string | null
}

/** Asks for what tick bars, a footprint and a market profile show, as long as the chart shows one. */
export function useFlow(chart: RefObject<CandleChart | null>, analysis: AnalysisStore, on: { style: ChartStyle; symbol: string; timeframe: Frame; amount: number | null; past: boolean; ready: boolean }): FlowState {
  const { style, symbol, timeframe, amount, past, ready } = on
  const [state, setState] = useState<FlowState>({ since: null, why: null })
  const wanted = (isFlow(style) || style === 'ticks') && ready
  // The size of a bar only matters to tick bars.
  const size = style === 'ticks' ? amount : null
  useEffect(() => {
    setState({ since: null, why: null })
    if (!wanted) return
    const show = (flow: Flow | null, next: FlowState) => {
      chart.current?.setFlow(flow)
      setState((old) => (old.since === next.since && old.why === next.why ? old : next))
    }
    // Ticks of now would tell what comes.
    if (past) return show(null, { since: null, why: t.look.noPast })
    if (style === 'footprint' && isOwn(timeframe)) return show(null, { since: null, why: t.look.noFrame })
    if (style === 'marketProfile' && ['D1', 'W1', 'MN1'].includes(serverFrame(timeframe))) return show(null, { since: null, why: t.look.noFrame })
    const none = { since: null, why: t.look.noTicks }
    if (style === 'ticks') {
      if (size === null) return
      return analysis.study({ tool: 'tickBars', symbol, rule: { by: 'ticks', size }, count: 3000 }, (x) => {
        if (x instanceof Error || x.tool !== 'tickBars') return
        const { result } = x
        show(result && { kind: 'ticks', bars: result.bars }, result ? { since: since(result.bars[0]!.time, result.bars.at(-1)!.time), why: null } : none)
      }, 2000)
    }
    if (style === 'footprint') {
      return analysis.study({ tool: 'footprint', symbol, timeframe: serverFrame(timeframe), count: 200 }, (x) => {
        if (x instanceof Error || x.tool !== 'footprint') return
        const { result } = x
        show(result && { kind: 'footprint', bars: result.bars, step: result.step }, result ? { since: since(result.basis.from ?? result.bars[0]!.time, result.bars.at(-1)!.time), why: null } : none)
      }, 2000)
    }
    return analysis.study({ tool: 'marketProfile', symbol, days: 30 }, (x) => {
      if (x instanceof Error || x.tool !== 'marketProfile') return
      show(x.result && { kind: 'marketProfile', days: x.result.days }, { since: null, why: null })
    }, 30_000)
  }, [chart, analysis, wanted, style, symbol, timeframe, size, past])
  return state
}

/** Beside the button with the indicators. */
export function FlowLegend({ style, state }: { style: ChartStyle; state: FlowState }) {
  if (state.why) return <p className="flow-legend">{state.why}</p>
  if (style === 'footprint' && state.since) return <p className="flow-legend"><b>{t.look.approximation}</b>{t.look.recorded(state.since)}</p>
  if (style !== 'marketProfile') return null
  const { balance, single, poc } = t.look.legend
  return <p className="flow-legend"><span><i className="balance" />{balance}</span><span><i className="single" />{single}</span><span><i className="poc" />{poc}</span></p>
}
