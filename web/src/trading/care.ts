import type { CarePlan, CarePlans, Contract, Position, Rules, Side } from '../core/trade'
import { shareOf } from './account'
import { parse, shown } from './numbers'
import { pipOf } from './pips'
import { exit, type Prices, toTick } from './rules'

// What the forms for looking after a position need to know. The program does
// the work and checks everything again, see crates/manager.

const up = (side: Side) => (side === 'buy' ? 1 : -1)
const clean = (value: number) => Number(value.toFixed(10))

export type NoBreakEven = 'loading' | 'already' | 'early'

/** Where the stop loss goes for a break-even, or why it cannot go there now. */
export function breakEvenOf(p: Position, c: Contract | null, q: Prices | null, digits: number): { sl: number } | { why: NoBreakEven } {
  if (!c || !q?.fresh) return { why: 'loading' }
  const sl = toTick(p.openPrice, c.tickSize, digits)
  if (p.sl !== null && (p.sl - sl) * up(p.side) >= 0) return { why: 'already' }
  const gap = (exit(p.side, q) - sl) * up(p.side)
  return gap > 0 && gap >= c.stopsDistance - sl * 1e-10 ? { sl } : { why: 'early' }
}

/** Everything as typed. Distances in pips, or points where a symbol has none. */
export interface CareForm {
  breakEven: { on: boolean; at: string; afterTarget: boolean; plus: string }
  trail: { on: boolean; distance: string; from: string; step: string }
  targets: { price: string; percent: string }[]
}

export type CareProblem = 'nothing' | 'number' | 'moment' | 'noTarget' | 'plus' | 'distance' | 'order' | 'share' | 'part' | 'tooMuch'

export const maxTargets = 5

export function formOf(plan: CarePlan | null, volume: number, symbol: string, digits: number): CareForm {
  const { size } = pipOf(symbol, digits)
  const pips = (value: number | null) => shown(value === null ? null : clean(value / size))
  const { breakEven: b, trail, targets = [] } = plan?.rules ?? {}
  // A new plan counts from the volume that is left, so what is done is not in it.
  const base = plan?.volume ?? volume
  let left = 100
  const open = targets.filter((_, i) => (plan?.progress[i]?.is ?? 'waiting') === 'waiting').map((g) => {
    // Rounded up, or the lots would come out one step smaller.
    const percent = Math.min(left, Math.ceil(clean((g.percent * base * 100) / volume)) / 100)
    left = clean(left - percent)
    return { price: shown(g.price), percent: shown(percent) }
  })
  return {
    breakEven: b ? { on: true, at: pips(b.at), afterTarget: b.afterTarget && open.length > 0, plus: pips(b.plus) } : { on: false, at: '20', afterTarget: false, plus: '0' },
    trail: trail ? { on: true, distance: pips(trail.distance), from: pips(trail.from), step: pips(trail.step) } : { on: false, distance: '20', from: '0', step: '1' },
    targets: open,
  }
}

/** What it is about: a position, or an order that will become one. */
export interface Cared { side: Side; volume: number; open: number; contract: Contract | null; /** Where it could be closed now. */ now: number | null }

/** As the program checks it, so that the button is only on when it will take it. */
export function rulesOf(form: CareForm, about: Cared, symbol: string, digits: number): { rules: Rules } | { problem: CareProblem } {
  const { size } = pipOf(symbol, digits)
  const pips = (text: string) => {
    const value = parse(text)
    return value === null ? null : clean(value * size)
  }
  const good = (value: number | null): value is number => value !== null && Number.isFinite(value)
  const rules: Rules = { breakEven: null, trail: null, targets: [] }
  if (!form.breakEven.on && !form.trail.on && form.targets.length === 0) return { problem: 'nothing' }
  if (form.breakEven.on) {
    const { afterTarget } = form.breakEven
    const [at, plus] = [pips(form.breakEven.at), pips(form.breakEven.plus) ?? 0]
    if ((at !== null && !good(at)) || !good(plus)) return { problem: 'number' }
    if (at === null && !afterTarget) return { problem: 'moment' }
    if (afterTarget && form.targets.length === 0) return { problem: 'noTarget' }
    if (at !== null && at <= plus) return { problem: 'plus' }
    rules.breakEven = { at, afterTarget, plus }
  }
  if (form.trail.on) {
    const [distance, from, step] = [pips(form.trail.distance), pips(form.trail.from) ?? 0, pips(form.trail.step) ?? 0]
    if (Number.isNaN(distance) || !good(from) || !good(step)) return { problem: 'number' }
    if (!distance || distance < (about.contract?.stopsDistance ?? 0)) return { problem: 'distance' }
    rules.trail = { distance, from, step }
  }
  const way = up(about.side)
  let last = about.now !== null && (about.now - about.open) * way > 0 ? about.now : about.open
  let [left, percents] = [about.volume, 0]
  for (const g of form.targets) {
    const [price, percent] = [parse(g.price, digits), parse(g.percent)]
    if (!good(price) || !good(percent)) return { problem: 'number' }
    if ((price - last) * way <= 0) return { problem: 'order' }
    if (percent <= 0) return { problem: 'share' }
    percents += percent
    if (percents > 100.000001) return { problem: 'tooMuch' }
    // Of what there was at first, and what stays must be possible as well.
    const lots = shareOf(about.volume, percent, about.contract)
    const rest = lots === null ? -1 : clean(left - lots)
    if (lots === null || rest < 0 || (rest > 0 && rest < (about.contract?.volumeMin ?? 0))) return { problem: 'part' }
    left = rest
    last = price
    rules.targets.push({ price, percent })
  }
  return { rules }
}

/** The plan of a ticket, if it belongs to the account that is shown. */
export const planOf = (plans: CarePlans | null, accountId: string | undefined, ticket: string): CarePlan | null =>
  (plans && plans.accountId === accountId && plans.plans.find((p) => p.ticket === ticket)) || null

export type Closable = 'all' | 'winners' | 'losers'

/** Which positions a filter picks. Those of other programs only by hand. */
export function pick(which: Closable, positions: { ticket: string; ours: boolean; profit: number | null }[]): Set<string> {
  const fits = (profit: number | null) => which === 'all' || (profit !== null && (which === 'winners' ? profit > 0 : profit < 0))
  return new Set(positions.filter((p) => p.ours && fits(p.profit)).map((p) => p.ticket))
}
