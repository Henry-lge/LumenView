import type { StudyContent } from '../chart/api'
import type { Colors, Line, Result } from './protocol'

/**
 * What the chart draws of a run. A test can begin before the chart's first
 * candle: `skip` candles then stay out, and the rest counts from there.
 */
export function toContent(result: Result, start: number, skip: number): StudyContent {
  const { plots, levels, fills, backgrounds, barColors, lines, boxes, labels, polylines, linefills, tables, tested } = result
  const trades = tested?.fills.filter((f) => f.time >= start)
  if (skip === 0) return { start, plots, levels, fills, backgrounds, barColors, lines, boxes, labels, polylines, linefills, tables, trades }
  const cut = <T,>(all: T[]) => all.slice(skip)
  const colors = (c: Colors): Colors => ({ ...c, at: cut(c.at) })
  const some = (c: Colors | null) => c && colors(c)
  const x = (at: number, bars: boolean) => (bars ? at - skip : at)
  const line = (l: Line): Line => ({ ...l, x1: x(l.x1, l.bars), x2: x(l.x2, l.bars) })
  return {
    start, levels, tables, trades,
    plots: plots.map((p) => {
      if (p.kind === 'shape') return { ...p, marks: p.marks.filter((m) => m.bar + p.offset >= skip).map((m) => ({ ...m, bar: m.bar - skip })) }
      if ('values' in p) return { ...p, values: cut(p.values), colors: some(p.colors) }
      return {
        ...p, open: cut(p.open), high: cut(p.high), low: cut(p.low), close: cut(p.close),
        colors: some(p.colors), wicks: some(p.wicks), borders: some(p.borders),
      }
    }),
    fills: fills.map((f) => ({
      ...f, colors: some(f.colors),
      gradient: f.gradient && {
        top: cut(f.gradient.top), bottom: cut(f.gradient.bottom),
        topColors: colors(f.gradient.topColors), bottomColors: colors(f.gradient.bottomColors),
      },
    })),
    backgrounds: backgrounds.map((b) => ({ ...b, colors: colors(b.colors) })),
    barColors: barColors.map((b) => ({ ...b, colors: colors(b.colors) })),
    lines: lines.map(line),
    linefills: linefills.map((f) => ({ ...f, a: line(f.a), b: line(f.b) })),
    boxes: boxes.map((b) => ({ ...b, left: x(b.left, b.bars), right: x(b.right, b.bars) })),
    labels: labels.map((l) => ({ ...l, x: x(l.x, l.bars) })),
    polylines: polylines.map((p) => ({ ...p, points: p.points.map(([at, y]): [number, number] => [x(at, p.bars), y]) })),
  }
}
