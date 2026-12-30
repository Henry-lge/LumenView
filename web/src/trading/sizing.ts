import { type Contract, lotsDown, type Side } from '../core/trade'
import { Cell } from '../live'
import { parse } from './numbers'
import type { HowMuch, Planner } from './plan'
import { opens } from './rules'

/** Why there are no lots for a risk. Better none than a wrong number. */
export type SizeProblem = 'percent' | 'stop' | 'price' | 'side' | 'value' | 'equity' | 'small'
export type Sized = { lots: number } | { problem: SizeProblem }

interface Risk {
  percent: number | null
  equity: number | null
  side: Side
  entry: number | null
  stop: number | null
  contract: Contract | null
}

const good = (x: number | null | undefined): x is number => typeof x === 'number' && Number.isFinite(x) && x > 0

/** As `lots` in crates/analysis/src/risk.rs: rounded down, so that it never risks more than wanted. */
export function lotsFor({ percent, equity, side, entry, stop, contract }: Risk): Sized {
  if (!good(percent) || percent > 100) return { problem: 'percent' }
  if (!good(stop)) return { problem: 'stop' }
  if (!good(entry)) return { problem: 'price' }
  const gap = (entry - stop) * (side === 'buy' ? 1 : -1)
  if (gap <= entry * 1e-10) return { problem: 'side' }
  if (!good(equity)) return { problem: 'equity' }
  if (!contract || !good(contract.unitValue) || !good(contract.volumeStep) || !good(contract.volumeMin) || !good(contract.volumeMax)) return { problem: 'value' }
  const wanted = (equity * percent) / 100 / (gap * contract.unitValue)
  if (!Number.isFinite(wanted)) return { problem: 'value' }
  const lots = lotsDown(Math.min(wanted, contract.volumeMax), contract.volumeStep)
  return lots + 1e-9 < contract.volumeMin ? { problem: 'small' } : { lots }
}

export interface Size extends HowMuch {
  /** null while there is no draft. */
  sized: Sized | null
}

/**
 * Keeps the lots of the draft at the risk the user chose. It only writes into
 * the draft and never sends.
 */
export class Sizer extends Cell<Size> {
  /** What the lots were worked out for, without the market and the equity. */
  private basis = ''
  /** What the user chose for all orders. A draft from a template has its own. */
  own: HowMuch = { on: false, percent: null }

  constructor(private planner: Planner, private equity: () => number | null) {
    super({ on: false, percent: null, sized: null })
    planner.subscribe(() => this.run())
  }

  choose(on: boolean, percent: number | null) {
    if (on === this.own.on && percent === this.own.percent) return
    this.own = { on, percent }
    this.run()
  }

  /** For the form of a symbol. The draft of another one is no matter of it. */
  sizeFor(symbol: string): Size {
    return this.planner.snapshot().order.size && !this.planner.orderFor(symbol).size ? { ...this.own, sized: null } : this.value
  }

  private run() {
    const { order } = this.planner.snapshot()
    const { on, percent } = order.size ?? this.own
    if (on !== this.value.on || percent !== this.value.percent) this.set({ on, percent, sized: null })
    if (!on || !order.side) {
      this.basis = ''
      return this.tell(null)
    }
    if (order.phase !== 'open') return
    const { side, symbol } = order
    const { volume: _, ...values } = this.planner.orderValues()
    const quote = this.planner.source.quote(symbol)
    const sized = lotsFor({
      percent, equity: this.equity(), side, stop: values.sl, contract: this.planner.source.contract(symbol),
      entry: values.kind === 'market' && !quote?.fresh ? null : opens({ side, ...values }, quote),
    })
    const basis = JSON.stringify([symbol, side, percent, values])
    const old = parse(order.text.volume)
    // While only the market moves, a little less risk than wanted is better than lots that never rest.
    if (basis === this.basis && old !== null && 'lots' in sized && old <= sized.lots && old >= sized.lots * 0.95) return this.tell({ lots: old })
    this.basis = basis
    this.tell(sized)
    this.planner.sizeOrder('lots' in sized ? sized.lots : null)
  }

  private tell(sized: Sized | null) {
    if (JSON.stringify(sized) !== JSON.stringify(this.value.sized)) this.set({ ...this.value, sized })
  }
}
