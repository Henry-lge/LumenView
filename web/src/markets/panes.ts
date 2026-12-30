import type { Box, LinePlot, StudyContent } from '../chart/api'
import { theme } from '../chart/view'
import type { Value } from '../pine/protocol'
import { type Cot, type Group, net, type Yields } from './figures'
import { knownAt } from './reckon'

// US10Y and COT in areas of their own below the candles. Every candle shows
// what was known when it began.

type Bars = { length: number; time(i: number): number }

export const plot = (title: string, values: LinePlot['values'], color: string, part: Partial<LinePlot> = {}): LinePlot => ({
  kind: 'line', title, values, color, width: 1.6, offset: 0, pane: true, priceScale: false, legend: true, overlay: false, bridged: false, colors: null, dash: 'solid', base: 0, ...part,
})

export function yieldPane(y: Yields, bars: Bars, offset: number, inputs: Record<string, Value>): StudyContent {
  if (bars.length === 0) return { start: 0 }
  const values = knownAt(y.values, bars, offset).map((i) => (i < 0 ? null : y.values[i]!.tenYears))
  return { start: bars.time(0), plots: [plot('US10Y', values, theme.accent, { kind: inputs.steps === true ? 'step' : 'line' })] }
}

/** The market that a COT pane is about. */
export const marketOf = (c: Cot, inputs: Record<string, Value>) => (inputs.side === 'second' ? c.markets[1] : undefined) ?? c.markets[0]

export function cotPane(c: Cot, bars: Bars, offset: number, inputs: Record<string, Value>): StudyContent {
  const reports = marketOf(c, inputs)?.reports ?? []
  if (bars.length === 0 || reports.length === 0) return { start: bars.length ? bars.time(0) : 0 }
  const known = knownAt(reports, bars, offset)
  const values = known.map((i) => (i < 0 ? null : net(reports[i]![inputs.group as Group])))
  const boxes: Box[] = []
  for (let from = 0; from < known.length;) {
    let to = from + 1
    while (to < known.length && known[to] === known[from]) to++
    const value = values[from]
    if (value != null) {
      boxes.push({
        // One block for each report, with a narrow gap to the next.
        bars: true, left: from - 0.5, right: to - 0.5 - 0.13, top: Math.max(value, 0), bottom: Math.min(value, 0), background: `${value >= 0 ? theme.up : theme.down}a6`,
        overlay: false, extend: 'none', border: null, borderWidth: 0, borderStyle: 'solid', text: '', textColor: null, textSize: 'tiny', hAlign: 'center', vAlign: 'center', wrap: false, bold: false,
      })
    }
    from = to
  }
  return {
    start: bars.time(0), boxes,
    plots: [
      // The first only makes room for the blocks, the second only tells the number.
      plot('', values, '#00000000', { kind: 'columns', legend: false }),
      plot('COT', values, theme.up, { pane: false, colors: { palette: [theme.up, theme.down], at: values.map((v) => (v == null ? -1 : v >= 0 ? 0 : 1)) } }),
    ],
    levels: [{ title: '', price: 0, color: theme.crosshair, dash: 'solid', width: 1, visible: true }],
  }
}
