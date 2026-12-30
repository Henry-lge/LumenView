import type { RiskRules } from '../analysis/store'
import { parse, shown } from '../trading/numbers'
import type { Amount, Base, Follows, Own, Profile, Unlock, Zone } from './model'
import { clockTime, readMoney, typedMoney } from './text'
import { w } from './words'

// What stands in the form, and the rules that it makes. Free of state.

/** Rules that can be turned off keep what was typed. */
export type Switch = 'daily' | 'max' | 'target' | 'tradingDays' | 'gainDays' | 'bestDay' | 'lots' | 'openTrades' | 'noHedging' | 'requireStop' | 'news' | 'weekend'
export type Unit = 'daily' | 'max' | 'target' | 'gain'
export type Field = 'start' | 'daily' | 'max' | 'target' | 'tradingDays' | 'gain' | 'gainCount' | 'bestDay' | 'lots' | 'openTrades' | 'news' | 'warnAt' | 'early'

export interface Draft {
  name: string
  /** The day on which it began, as YYYY-MM-DD here. */
  day: string
  on: Record<Switch, boolean>
  text: Record<Field, string>
  percent: Record<Unit, boolean>
  base: Base
  time: string
  zone: Zone
  follows: Follows
  stops: boolean
  lock: boolean
  unlock: Unlock
  own: Own[]
}

const two = (n: number) => String(n).padStart(2, '0')
export const dayText = (at: number) => {
  const d = new Date(at)
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`
}

const typed = (a: Amount) => (a.percent ? shown(a.value) : typedMoney(a.value))

/** Everything is off, for nobody but the user knows the contract. What stands in the fields are only examples until then. */
export function emptyDraft(balance: number | null, now: number): Draft {
  return {
    name: '', day: dayText(now),
    on: { daily: false, max: false, target: false, tradingDays: false, gainDays: false, bestDay: false, lots: false, openTrades: false, noHedging: false, requireStop: false, news: false, weekend: false },
    text: { start: typedMoney(balance), daily: '', max: '', target: '', tradingDays: '', gain: shown(0.5), gainCount: '', bestDay: '', lots: '', openTrades: '', news: '', warnAt: '80', early: '0' },
    percent: { daily: true, max: true, target: true, gain: true },
    base: 'higher', time: '00:00', zone: 'broker', follows: 'nothing', stops: false, lock: true, unlock: 'nextDay', own: [],
  }
}

export function draftOf(p: Profile, now: number): Draft {
  const none = emptyDraft(null, now)
  const { text, percent } = none
  text.start = typedMoney(p.startBalance)
  const amount = (name: Unit, a: Amount | undefined | null) => {
    if (!a) return
    text[name] = typed(a)
    percent[name] = a.percent
  }
  amount('daily', p.daily?.limit)
  amount('max', p.max?.limit)
  amount('target', p.target)
  amount('gain', p.gainDays?.gain)
  text.tradingDays = shown(p.tradingDays)
  text.gainCount = shown(p.gainDays?.count ?? null)
  text.bestDay = shown(p.bestDay)
  text.lots = typedMoney(p.lots.total)
  text.openTrades = shown(p.openTrades)
  text.news = shown(p.news)
  text.warnAt = shown(p.warnAt)
  text.early = shown(p.early)
  return {
    ...none, text, percent, name: p.name, day: dayText(p.since),
    on: {
      daily: p.daily !== null, max: p.max !== null, target: p.target !== null, tradingDays: p.tradingDays !== null, gainDays: p.gainDays !== null,
      bestDay: p.bestDay !== null, lots: p.lots.total !== null, openTrades: p.openTrades !== null, noHedging: p.noHedging, requireStop: p.requireStop === true, news: p.news !== null, weekend: p.weekend !== null,
    },
    base: p.daily?.base ?? none.base, time: clockTime(p.reset.minutes), zone: p.reset.zone,
    follows: p.max?.follows ?? none.follows, stops: p.max?.stopsAtStart ?? false,
    lock: p.lock, unlock: p.unlock, own: p.own.map((o) => ({ ...o })),
  }
}

/** The limits that the user had set for all accounts before there were rules for each. */
export function takeOver(d: Draft, risk: RiskRules): Draft {
  const next: Draft = { ...d, on: { ...d.on }, text: { ...d.text }, percent: { ...d.percent } }
  if (risk.startBalance !== null) next.text.start = typedMoney(risk.startBalance)
  for (const name of ['daily', 'max'] as const) {
    const limit = risk[name]
    if (!limit) continue
    next.on[name] = true
    next.text[name] = typed(limit)
    next.percent[name] = limit.percent
  }
  return next
}
export const hasLimits = (risk: RiskRules) => risk.daily !== null || risk.max !== null

/** The values of another account, but neither its begin nor what the user has ticked off. */
export const copyOf = (p: Profile, d: Draft, now: number): Draft => ({
  ...draftOf(p, now), name: d.name || (p.name && w.copied(p.name).slice(0, 60)), day: d.day, own: p.own.map((o) => ({ ...o, done: false })),
})

const beginOfDay = (day: string) => {
  const [y, m, d] = day.split('-').map(Number)
  return y && m && d ? new Date(y, m - 1, d).getTime() : NaN
}

/** The rules, or the fields that say nothing useful. `before` keeps what the form does not show. */
export function readDraft(d: Draft, before: Profile | null, now: number, begin: number | null = null): { profile: Profile } | { wrong: Set<Field | 'day' | 'time' | 'own'> } {
  const wrong = new Set<Field | 'day' | 'time' | 'own'>()
  const number = (field: Field, on: boolean, good: (n: number) => boolean, money = false): number => {
    const n = money ? readMoney(d.text[field]) : parse(d.text[field])
    if (n !== null && Number.isFinite(n) && good(n)) return n
    if (on) wrong.add(field)
    return 0
  }
  const amount = (name: Unit, on: boolean, most: number): Amount => {
    const percent = d.percent[name]
    return { value: number(name, on, (n) => n > 0 && (!percent || n <= most), !percent), percent }
  }
  const count = (field: Field, on: boolean, most: number) => number(field, on, (n) => Number.isInteger(n) && n >= 1 && n <= most)
  const { on } = d
  const startBalance = number('start', true, (n) => n > 0, true)
  const [daily, max, target, gain] = [amount('daily', on.daily, 100), amount('max', on.max, 100), amount('target', on.target, 1000), amount('gain', on.gainDays, 100)]
  const [tradingDays, gainCount, openTrades, news] = [
    count('tradingDays', on.tradingDays, 365), count('gainCount', on.gainDays, 365), count('openTrades', on.openTrades, 1000), count('news', on.news, 1440),
  ]
  const bestDay = number('bestDay', on.bestDay, (n) => n > 0 && n <= 100)
  const lots = number('lots', on.lots, (n) => n > 0)
  // Empty: no warning.
  const warnAt = d.text.warnAt.trim() ? number('warnAt', true, (n) => n > 0 && n < 100) : null
  const early = d.text.early.trim() ? number('early', d.lock, (n) => n >= 0, true) : 0
  // What was not touched stays exact.
  const since = before && dayText(before.since) === d.day ? before.since : begin !== null && dayText(begin) === d.day ? begin : beginOfDay(d.day)
  if (!(since > now - 3 * 365 * 86_400_000 && since <= now)) wrong.add('day')
  const time = /^([01]?\d|2[0-3])[:.]([0-5]\d)$/.exec(d.time.trim())
  if (!time) wrong.add('time')
  if (d.own.some((o) => !o.name.trim())) wrong.add('own')
  if (wrong.size > 0) return { wrong }
  return {
    profile: {
      name: d.name.trim(), startBalance, since, reset: { minutes: Number(time![1]) * 60 + Number(time![2]), zone: d.zone },
      daily: on.daily ? { limit: daily, base: d.base } : null,
      max: on.max ? { limit: max, follows: d.follows, stopsAtStart: d.follows !== 'nothing' && d.stops } : null,
      target: on.target ? target : null,
      tradingDays: on.tradingDays ? tradingDays : null,
      gainDays: on.gainDays ? { count: gainCount, gain } : null,
      bestDay: on.bestDay ? bestDay : null,
      lots: { perOrder: before?.lots.perOrder ?? null, perSymbol: before?.lots.perSymbol ?? null, total: on.lots ? lots : null },
      openTrades: on.openTrades ? openTrades : null,
      noHedging: on.noHedging,
      ...(on.requireStop && { requireStop: true }),
      news: on.news ? news : null,
      weekend: on.weekend ? (before?.weekend ?? 60) : null,
      own: d.own.map((o) => ({ ...o, name: o.name.trim(), text: o.text.trim() })),
      warnAt, lock: d.lock, early, unlock: d.unlock,
    },
  }
}
