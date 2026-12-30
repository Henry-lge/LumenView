import type { Chart, Label, StudyContent } from '../chart/api'
import { theme } from '../chart/view'
import type { Notice, PineStore } from '../pine/store'

/** A bell below each candle in which an alarm on this symbol told something. */
export function bellsOf(notices: readonly Notice[], { market, bars }: Pick<Chart, 'market' | 'bars'>): StudyContent {
  if (bars.length === 0) return { start: 0 }
  const at = new Map<number, string[]>()
  for (const n of notices) {
    if (n.alarm === undefined || n.symbol !== market.symbol || n.time < bars.time(0)) continue
    const time = bars.time(Math.max(0, bars.find(n.time)))
    at.set(time, [...(at.get(time) ?? []), n.text])
  }
  const labels = [...at].map(([time, texts]): Label => ({
    bars: false, overlay: true, x: time, y: bars.low(bars.find(time)), yloc: 'belowbar', text: '', style: 'bell', color: theme.buy, textColor: null, size: '26', align: 'center', bold: false, tooltip: texts.join('\n'),
  }))
  return { start: bars.time(0), labels }
}

const attached = new Map<string, () => void>()

/** Keeps the bells of a chart up to date. null: it closed. */
export function attachBells(pine: PineStore, chart: Chart | null, id: string) {
  attached.get(id)?.()
  attached.delete(id)
  if (!chart) return
  const study = chart.addStudy({ id: 'alarms', title: '', area: 'price' })
  let last: readonly Notice[] = []
  const draw = () => study.draw(bellsOf(last, chart))
  const news = () => {
    const { notices } = pine.snapshot()
    if (notices === last) return
    last = notices
    draw()
  }
  news()
  const off = [pine.subscribe(news), chart.on('market', draw), chart.on('bars', (what) => what !== 'live' && draw())]
  attached.set(id, () => {
    off.forEach((f) => f())
    study.remove()
  })
}
