import type { OrderKind, Side } from '../core/trade'
import { t } from '../strings'
import { shown } from './numbers'
import type { HowMuch, Planner } from './plan'
import type { Sizer } from './sizing'

export interface Idea {
  symbol: string
  digits: number
  side: Side
  /** Without one a draft that is there keeps its own. */
  kind?: OrderKind
  price?: number
  sl?: number
  tp?: number
}

/** Whether a draft of another symbol waits. It is never replaced without a word, so this tells about it. */
export function waitsElsewhere(planner: Planner, symbol: string): boolean {
  const { order, notices } = planner.snapshot()
  if (!order.side || order.symbol === symbol) return false
  const text = t.plan.busy(order.symbol)
  // Every key in a field asks again.
  if (!notices.some((n) => n.text === text)) planner.notice(text)
  return true
}

/**
 * Puts an idea into the chart as a draft. Nothing is ever sent here, not even
 * without a confirmation. A draft for another symbol stays, and with `fresh`
 * any other. Returns whether it worked.
 */
export function openDraft(planner: Planner, { symbol, digits, side, kind, price, sl, tp }: Idea, fresh = false): boolean {
  const { order } = planner.snapshot()
  if (waitsElsewhere(planner, symbol)) return false
  if (order.side && fresh) {
    planner.notice(t.plan.busy(order.symbol))
    return false
  }
  if (order.phase !== 'open') return false
  if (fresh) planner.editOrder(symbol, digits, { text: { price: '', limit: '', sl: shown(sl ?? null), tp: shown(tp ?? null) } })
  planner.startOrder(symbol, digits, side, kind ?? (order.side ? order.kind : 'market'), price)
  return true
}

/** Where a choice for all orders is kept. */
type Keep = (byRisk: boolean, percent: number | null) => void

/** The user chose how the size is found. With a template that is only for its draft, as is the template. */
export function chooseSize(planner: Planner, symbol: string, { on, percent }: HowMuch, keep: Keep) {
  // The size counts for the draft that waits, whatever symbol the form shows.
  if (waitsElsewhere(planner, symbol)) return
  const { digits, size } = planner.orderFor(symbol)
  if (size) planner.editOrder(symbol, digits, { size: { on, percent, from: size.from } })
  else keep(on, percent)
}

/** These lots, and not what a risk would make of them. */
export function chooseLots(planner: Planner, sizer: Sizer, symbol: string, digits: number, volume: string, keep: Keep) {
  if (waitsElsewhere(planner, symbol)) return
  const { size } = planner.orderFor(symbol)
  chooseSize(planner, symbol, { on: false, percent: size ? size.percent : sizer.own.percent }, (byRisk, percent) => {
    // Not only with the next paint: until then the risk would write over the lots.
    sizer.choose(byRisk, percent)
    keep(byRisk, percent)
  })
  planner.editOrder(symbol, digits, { text: { volume } })
}

/** Drops the draft of a symbol. Returns the lots for the next one, those of a template are gone with it. */
export function lotsAfter(planner: Planner, symbol: string): string {
  if (planner.snapshot().order.symbol === symbol) planner.discardOrder()
  return planner.orderFor(symbol).text.volume
}
