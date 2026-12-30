import type { Dataset, Row } from '../analysis/studies'
import type { Candle } from '../core/feed'
import { type Cot, groups, net, type Yields } from '../markets/figures'
import { DAY, knownAt } from '../markets/reckon'

// Figures from outside for the table to train models with. Like all of its
// columns they tell what was known when the candle closed.

export interface Foreign { yields: Yields | null; cot: Cot | null; /** Days of the broker's symbol for the VIX. */ vix: readonly Candle[] | null }

const bars = (times: readonly number[]) => ({ length: times.length, time: (i: number) => times[i]! })

/** `length`: how long a candle lasts. Without the broker's zone nobody knows whether a figure was out, so it stays empty. */
export function withForeign(data: Dataset, { yields, cot, vix }: Foreign, length: number): Dataset {
  const names: string[] = []
  const values: ((number | null)[])[] = []
  const add = (name: string, of: (number | null)[]) => {
    names.push(name)
    values.push(of)
  }
  const { rows } = data
  const zoned = rows.every((r) => r.utc !== null)
  const ends = bars(rows.map((r) => (r.utc ?? r.time) + length))
  const known = (items: Parameters<typeof knownAt>[0]) => (zoned ? knownAt(items, ends, 0) : rows.map(() => -1))
  if (yields) {
    const at = known(yields.values)
    // The change against the day before, by the days that they are for.
    const days = yields.values.map((v, i) => ({ v, i })).sort((a, b) => a.v.asOf - b.v.asOf)
    const before = new Map(days.slice(1).map((d, k) => [d.i, days[k]!.v.tenYears]))
    add('us10y', at.map((i) => (i < 0 ? null : yields.values[i]!.tenYears)))
    add('us10y_change', at.map((i) => (before.has(i) ? Number((yields.values[i]!.tenYears - before.get(i)!).toFixed(4)) : null)))
  }
  for (const { id, reports } of cot?.markets ?? []) {
    const at = known(reports)
    for (const g of groups) add(`cot_${id.toLowerCase()}_${g}`, at.map((i) => (i < 0 ? null : net(reports[i]![g]))))
  }
  if (vix) {
    // Both are on the clock of the broker. A day is known at its end.
    const days = vix.filter((k) => k.closed)
    const at = knownAt(days.map((k) => ({ asOf: k.time, published: { at: k.time + DAY, certain: true } })), bars(rows.map((r) => r.time + length)), 0)
    add('vix', at.map((i) => (i < 0 ? null : days[i]!.close)))
  }
  return { ...data, columns: [...data.columns, ...names], rows: rows.map((r, i): Row => ({ ...r, values: [...r.values, ...values.map((v) => v[i]!)] })) }
}
