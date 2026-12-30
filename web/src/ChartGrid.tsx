import { useCallback, useRef } from 'react'
import type { State, SymbolInfo } from './api'
import { Chart } from './Chart'
import type { CandleChart } from './chart/engine'
import { cellsOf, chartsIn, comparedOf, type Extra, type DeskStore, lookOf, useDesk } from './desk'
import { areasOf } from './LayoutMenu'
import type { AnalysisStore } from './analysis'
import { ChartList, type Kind, type PineStore } from './pine'
import type { PluginStore } from './plugins/store'
import { t } from './strings'
import { FirstSymbol } from './SymbolSearch'

interface Props {
  store: DeskStore
  pine: PineStore
  analysis: AnalysisStore
  plugins: PluginStore
  symbols: Map<string, SymbolInfo>
  state: State
  onSearch: () => void
  /** Opens the library for a chart. */
  onLibrary: (chart: string, kind: Kind) => void
  /** Every chart that opens. Runs again with null when it closes. */
  onChart?: (chart: CandleChart | null, id: string) => void
  /** Missing: the window of the program. */
  window?: Extra
}

/** Those of all windows, for the crosshair that they share. */
const open = new Map<string, CandleChart>()
/** The page a chart is in, for what opens over it. */
export const pageOf = (chart: string): HTMLElement => open.get(chart)?.page ?? document.body

/** All open charts. */
export function ChartGrid({ store, pine, analysis, plugins, symbols, state, onSearch, onLibrary, onChart, window }: Props) {
  const { scene, active, planning, times } = useDesk(store)
  const { grid } = window ?? scene
  const cells = cellsOf(grid)
  // With several windows it has to be seen in which one the chart in use is.
  const several = cells.length > 1 || window !== undefined || scene.charts.some((c) => c.window)
  const linked = useRef(true)
  linked.current = scene.links.crosshair

  const ready = useCallback((chart: CandleChart | null, id: string) => {
    if (chart) open.set(id, chart)
    else open.delete(id)
    onChart?.(chart, id)
  }, [onChart])
  const point = useCallback((time: number | null, id: string) => {
    for (const [other, chart] of open) if (other !== id) chart.setGhost(linked.current ? time : null)
  }, [])

  const uncompare = useCallback((symbol: string, id: string) => {
    const spec = store.snapshot().scene.charts.find((c) => c.id === id)
    if (spec) store.compare(comparedOf(spec).filter((s) => s !== symbol), id)
  }, [store])

  return (
    <div className="chart-grid" style={{ gridTemplateAreas: areasOf(grid) }}>
      {chartsIn(scene, window).map((spec, i) => {
        const info = symbols.get(spec.symbol)
        return (
          <div
            key={spec.id} data-chart={spec.id} className={`cell ${several && spec.id === active ? 'active' : ''}`} style={{ gridArea: cells[i] }}
            onPointerDownCapture={() => store.activate(spec.id)} onFocusCapture={() => store.activate(spec.id)}
          >
            {info ? (
              <Chart id={spec.id} main={i === 0 && !window} info={info} timeframe={spec.timeframe} look={lookOf(spec)} compare={comparedOf(spec)} times={times} onUncompare={uncompare} label={cells.length > 1 || window !== undefined} state={state} tools={store.tools} quick={planning.quick && !window} list={<ChartList plugins={plugins} pine={pine} analysis={analysis} chart={spec.id} timeframe={spec.timeframe} contentOf={(id) => open.get(spec.id)?.contentOf(id) ?? null} onLibrary={(kind) => onLibrary(spec.id, kind)} />} onReady={ready} onPoint={point} analysis={analysis} />
            ) : spec.symbol ? (
              <section className="chart empty">
                <p>{t.unknownSymbol(spec.symbol)}</p>
                <button className="second" onClick={onSearch}>{t.searchSymbols}</button>
              </section>
            ) : (
              <FirstSymbol symbols={symbols} onSelect={(symbol) => store.show({ symbol })} onSearch={onSearch} />
            )}
          </div>
        )
      })}
    </div>
  )
}
