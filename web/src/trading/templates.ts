import type { Contract, Rules, Side } from '../core/trade'
import { pipOf } from './pips'
import { toTick } from './rules'

// Order templates: how large, where the stops go and what happens afterwards.
// They only ever make a draft. Free of state, the desk stores them.

export interface Template {
  id: string
  name: string
  /** `risk` in percent of the equity, or fixed lots. */
  size: { by: 'risk' | 'lots'; value: number }
  /** `swing`: behind the latest high or low of the chart, `value` is the room in pips. */
  stop: { by: 'pips' | 'swing'; value: number } | null
  /** `ratio`: that many times the way to the stop loss. */
  target: { by: 'pips' | 'ratio'; value: number } | null
  care: CareIdea | null
}

/** What runs once the position is there. */
export interface CareIdea {
  /** Break-even once the profit is this many times the risk. */
  breakEven: number | null
  /** Trailing stop, in pips. */
  trail: number | null
}

export const maxTemplates = 30

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const positive = (x: unknown): x is number => typeof x === 'number' && Number.isFinite(x) && x > 0

/** Those that a new user begins with. The names come from outside, as all texts. */
export const firstTemplates = (names: { swing: string; pips: string }): Template[] => [
  { id: 'swing', name: names.swing, size: { by: 'risk', value: 1 }, stop: { by: 'swing', value: 2 }, target: { by: 'ratio', value: 2 }, care: null },
  { id: 'pips', name: names.pips, size: { by: 'risk', value: 0.5 }, stop: { by: 'pips', value: 20 }, target: { by: 'ratio', value: 2 }, care: { breakEven: 1, trail: null } },
]

function readOne(t: unknown): Template | null {
  if (!isRecord(t) || typeof t.id !== 'string' || typeof t.name !== 'string' || !isRecord(t.size) || !positive(t.size.value)) return null
  const { size, stop, target, care } = t
  // A template that lost its stop loss while being read would be another one.
  if (size.by !== 'risk' && size.by !== 'lots') return null
  if (stop !== null && (!isRecord(stop) || !(stop.by === 'swing' ? stop.value === 0 || positive(stop.value) : stop.by === 'pips' && positive(stop.value)))) return null
  if (target !== null && (!isRecord(target) || (target.by !== 'pips' && target.by !== 'ratio') || !positive(target.value))) return null
  const idea = isRecord(care) ? { breakEven: positive(care.breakEven) ? care.breakEven : null, trail: positive(care.trail) ? care.trail : null } : null
  return {
    id: t.id, name: t.name, size: { by: size.by, value: size.value as number }, stop: stop as Template['stop'], target: target as Template['target'],
    care: idea && (idea.breakEven !== null || idea.trail !== null) ? idea : null,
  }
}

/** null: nothing was ever stored. Takes what it understands. */
export function readTemplates(value: unknown): Template[] | null {
  if (!Array.isArray(value)) return null
  const seen = new Set<string>()
  return value.flatMap((x) => {
    const t = readOne(x)
    if (!t || seen.has(t.id)) return []
    seen.add(t.id)
    return [t]
  }).slice(0, maxTemplates)
}

export type NoStops = 'noSwing' | 'noStop' | 'noPrice'

interface Place {
  side: Side
  symbol: string
  digits: number
  contract: Contract | null
  /** Where the position would open. */
  entry: number | null
  /** Between bid and ask. */
  spread: number
  swings: { time: number; price: number; high: boolean }[]
}

/** The stops of a template for an order. Never without the stop loss that it asks for. */
export function stopsOf(t: Template, { side, symbol, digits, contract, entry, spread, swings }: Place): { sl: number | null; tp: number | null } | { why: NoStops } {
  if (entry === null || !(entry > 0)) return { why: 'noPrice' }
  const { size } = pipOf(symbol, digits)
  const way = side === 'buy' ? 1 : -1
  const tick = (price: number) => toTick(price, contract?.tickSize ?? null, digits)
  let sl: number | null = null
  if (t.stop?.by === 'pips') sl = tick(entry - way * t.stop.value * size)
  else if (t.stop) {
    const behind = swings.filter((s) => s.high === (side === 'sell') && (entry - s.price) * way > 0)
    if (behind.length === 0) return { why: 'noSwing' }
    const last = behind.reduce((a, b) => (b.time >= a.time ? b : a))
    // Candles are made of the bid, but a sale is closed at the ask.
    sl = tick(last.price - way * (t.stop.value * size + (side === 'sell' ? spread : 0)))
  }
  if (t.target?.by === 'ratio' && sl === null) return { why: 'noStop' }
  const tp = t.target === null ? null : tick(entry + way * (t.target.by === 'pips' ? t.target.value * size : Math.abs(entry - sl!) * t.target.value))
  return { sl, tp }
}

/** The plan for a position or order that came out of a template. null: without its stop loss there is no risk to count in. */
export function careOf(idea: CareIdea, at: { open: number; sl: number | null; symbol: string; digits: number }): Rules | null {
  if (idea.breakEven !== null && at.sl === null) return null
  const clean = (value: number) => Number(value.toFixed(10))
  const { size } = pipOf(at.symbol, at.digits)
  return {
    breakEven: idea.breakEven === null ? null : { at: clean(Math.abs(at.open - at.sl!) * idea.breakEven), afterTarget: false, plus: 0 },
    trail: idea.trail === null ? null : { distance: clean(idea.trail * size), from: 0, step: size },
    targets: [],
  }
}
