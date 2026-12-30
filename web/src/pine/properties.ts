import type { Contract } from '../core/trade'
import { t } from '../strings'
import type { InputSpec, Value } from './protocol'

const names = t.pine.properties
const money = { type: 'float', min: 0 } as const

/** What a strategy can take from the broker. */
export type Terms = Pick<Contract, 'unitValue' | 'contractSize' | 'leverage'>

/**
 * The settings of a strategy, with the values its script declares. What the user chose in `own` can change
 * the default of another one: a size meant as percent makes no sense in lots.
 */
export function propertySpecs(declared: Record<string, Value>, own: Record<string, Value> = {}, terms: Terms | null = null): InputSpec[] {
  const lots = own.default_qty_type === 'lots'
  const spec = (key: keyof typeof names, more: Omit<InputSpec, 'key' | 'title' | 'defval'>, defval?: Value | null): InputSpec =>
    ({ key, title: names[key], defval: defval ?? declared[key] ?? 0, ...more })
  const margin = lots && terms?.leverage ? Number((100 / terms.leverage).toFixed(4)) : null
  return [
    spec('initial_capital', { ...money, min: 1 }),
    spec('default_qty_type', { type: 'string', options: ['lots', 'percent_of_equity', 'cash', 'fixed'] }),
    spec('default_qty_value', money, lots ? 0.1 : null),
    spec('pyramiding', { type: 'int', min: 0 }),
    spec('spread', { ...money, tooltip: t.pine.spreadHint }),
    spec('slippage', { type: 'int', min: 0, tooltip: t.pine.slippageHint }),
    spec('commission_type', { type: 'string', options: ['cash_per_lot', 'percent', 'cash_per_contract', 'cash_per_order'] }),
    spec('commission_value', { ...money, tooltip: t.pine.commissionHint }, otherCommission(declared, own) ? 0 : null),
    spec('margin_long', { ...money, tooltip: t.pine.marginHint }, margin),
    spec('margin_short', { ...money, tooltip: t.pine.marginHint }, margin),
    spec('process_orders_on_close', { type: 'bool' }),
  ]
}

/** The number the script declares means something else then. */
const otherCommission = (declared: Record<string, Value>, own: Record<string, Value>) =>
  own.commission_type !== undefined && own.commission_type !== declared.commission_type

/** Changes settings. A number belongs to its kind: fifty percent must not become fifty lots. */
export function choose(own: Record<string, Value>, change: Record<string, Value>): Record<string, Value> {
  const out = { ...own, ...change }
  for (const [kind, value] of [['default_qty_type', 'default_qty_value'], ['commission_type', 'commission_value']] as const) {
    if (kind in change && change[kind] !== own[kind] && !(value in change)) delete out[value]
  }
  return out
}

const sizesInLots = (own: Record<string, Value>) => own.default_qty_type === 'lots'
const paysPerLot = (own: Record<string, Value>) => own.commission_type === 'cash_per_lot'
/** Whether `forEngine` can do nothing without the broker's terms. */
export const needsTerms = (own: Record<string, Value>) => sizesInLots(own) || paysPerLot(own)

/** What the engine understands: units instead of lots, prices instead of points. null: the broker's terms are missing. */
export function forEngine(declared: Record<string, Value>, own: Record<string, Value>, mintick: number, terms: Terms | null): Record<string, Value> | null {
  const { spread, ...out } = own
  if (Number(spread) > 0) out.spread = Number(spread) * mintick
  if (otherCommission(declared, own)) out.commission_value ??= 0
  if (!needsTerms(own)) return out
  const all = Object.fromEntries(propertySpecs(declared, own, terms).map((s) => [s.key, own[s.key] ?? s.defval]))
  if (sizesInLots(own)) {
    if (!terms?.contractSize) return null
    out.default_qty_type = 'fixed'
    out.default_qty_value = Number(all.default_qty_value) * terms.contractSize
    for (const key of ['margin_long', 'margin_short']) out[key] = all[key]!
  }
  if (paysPerLot(own)) {
    // The commission is in the account's money, the test in that of the price.
    if (!terms?.unitValue) return null
    out.commission_type = 'cash_per_contract'
    out.commission_value = Number(all.commission_value) / terms.unitValue
  }
  return out
}
