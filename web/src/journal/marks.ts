import type { Chart, Study, StudyContent } from '../chart/api'
import { theme, themed } from '../chart/view'
import { lots, signed } from '../format'
import { t } from '../strings'
import type { Trade } from './trades'

/** Arrows where a symbol was traded, and a line from each opening to its closing. */
export function contentOf(trades: Trade[], symbol: string, start: number, currency: string): StudyContent {
  const own = trades.filter((x) => x.symbol === symbol)
  return {
    start,
    trades: own.flatMap((x) => x.fills.map((f) => ({
      time: f.time, price: f.price, qty: f.side === 'buy' ? f.volume : -f.volume, exit: f.exit, label: f.profit === null ? lots(f.volume) : signed(f.profit, currency),
    }))),
    lines: own.flatMap((x) => (x.openTime === null || x.openPrice === null ? [] : x.fills.filter((f) => f.exit).map((f) => ({
      bars: false, overlay: true, x1: x.openTime!, y1: x.openPrice!, x2: f.time, y2: f.price, extend: 'none', style: 'dashed', width: 1,
      color: f.profit! > 0 ? theme.up : f.profit! < 0 ? theme.down : theme.text,
    })))),
  }
}

/** Shows what was traded in every chart, if the user wants it. */
export class TradeMarks {
  private charts = new Map<string, { chart: Chart; study: Study | null; off: () => void }>()
  private trades: Trade[] = []
  private currency = ''
  private on = false
  private drawAll = () => [...this.charts.keys()].forEach((id) => this.draw(id))
  /** The user took it off a chart. */
  onOff = () => {}

  constructor() {
    themed.add(this.drawAll)
  }

  attach(chart: Chart | null, id: string) {
    this.charts.get(id)?.off()
    this.charts.delete(id)
    if (!chart) return
    const offs = [chart.on('bars', (what) => what !== 'live' && this.draw(id))]
    this.charts.set(id, { chart, study: null, off: () => offs.forEach((off) => off()) })
    this.draw(id)
  }

  show(trades: Trade[], currency: string) {
    this.trades = trades
    this.currency = currency
    this.drawAll()
  }

  turn(on: boolean) {
    if (on === this.on) return
    this.on = on
    this.drawAll()
  }

  private draw(id: string) {
    const own = this.charts.get(id)!
    const { chart } = own
    const wanted = this.on && chart.bars.length > 0 && this.trades.some((x) => x.symbol === chart.market.symbol)
    if (!wanted) {
      own.study?.remove()
      own.study = null
      return
    }
    own.study ??= chart.addStudy({ id: 'journal', title: t.journal.marks, area: 'price', onRemove: () => this.onOff() })
    own.study.draw(contentOf(this.trades, chart.market.symbol, chart.bars.time(0), this.currency))
    own.study.setStatus({ kind: 'ready' })
  }
}
