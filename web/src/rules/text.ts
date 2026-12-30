import type { Contract, OrderRequest } from '../core/trade'
import { lotsDown } from '../core/trade'
import { lots, withPercent } from '../format'
import { lang, locale } from '../lang'
import { parse } from '../trading/numbers'
import type { Amount, Entry, LimitStatus, Limit, Profile, Status, Verdict, Zone } from './model'
import { w } from './words'

// What the numbers of the rules say in words. Free of state.

const wholes = new Map<string, Intl.NumberFormat>()
/** Money without cents. */
export function whole(value: number, currency: string): string {
  if (!currency) return Math.round(value).toLocaleString(locale).replace(/^-0?$/, '0').replace(/^-/, '−')
  let f = wholes.get(currency)
  if (!f) {
    try {
      f = new Intl.NumberFormat(locale, { style: 'currency', currency, maximumFractionDigits: 0 })
    } catch {
      // Some accounts use invented currencies.
      return `${Math.round(value).toLocaleString(locale)} ${currency}`.trim()
    }
    wholes.set(currency, f)
  }
  return f.format(value).replace(/^-/, '−')
}

/** With a plus or a minus in front. */
export const signedWhole = (value: number, currency: string) => `${Math.round(value) > 0 ? '+' : ''}${whole(value, currency)}`

/** What is left, never more than there is. */
export const left = (value: number | null, currency: string) => (value === null ? w.unknown : whole(Math.max(0, Math.floor(value)), currency))
/** What is missing, never less than it is. */
const missing = (value: number, currency: string) => whole(Math.ceil(value - 1e-9), currency)

const some = (value: number) => value.toLocaleString(locale, { maximumFractionDigits: 2 })
export const share = (value: number) => withPercent(some(value))
export const amountText = (a: Amount, currency: string) => (a.percent ? share(a.value) : whole(a.value, currency))

export const duration = (ms: number) => {
  const minutes = Math.max(0, Math.ceil(ms / 60_000))
  return w.hours(Math.floor(minutes / 60), minutes % 60)
}

/** The hour of the reset on the clock that the user chose. */
export const clockTime = (minutes: number) => `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`

const places: Record<Exclude<Zone, 'broker'>, string> = { utc: 'UTC', london: 'Europe/London', berlin: 'Europe/Berlin', newYork: 'America/New_York' }
/** The day that ends at `end`, as a date. A day that begins in the evening is that of the next morning. */
export function dayOf(end: number, zone: Zone, clockOffset: number | null): string {
  const middle = end - 12 * 3_600_000
  const [at, timeZone] = zone === 'broker' ? [middle + (clockOffset ?? 0) * 1000, 'UTC'] : [middle, places[zone]]
  return new Intl.DateTimeFormat(locale, { day: 'numeric', timeZone }).format(at) + (lang === 'de' ? '.' : '')
}

export const date = (at: number) => new Date(at).toLocaleDateString(locale, { day: '2-digit', month: '2-digit' })

/** How far the target is, in whole percent. */
export function goal(s: Status): number | null {
  const { target } = s
  return target && (target.reached ? 100 : Math.max(0, Math.min(99, Math.round((target.gained / target.target) * 100))))
}

export type Mood = 'fine' | 'warn' | 'broken' | 'unknown'

/** The worst of everything that can be broken. */
export function mood(s: Status | null): Mood {
  if (!s) return 'unknown'
  const levels = [s.daily, s.max].flatMap((l) => (l ? [l.level] : []))
  const wrong = s.tooManyLots.length > 0 || s.hedged.length > 0 || s.openAtWeekend || s.lots?.kept === false || s.openTrades?.kept === false
  if (s.locked || wrong || levels.includes('broken')) return 'broken'
  return levels.includes('unknown') ? 'unknown' : levels.includes('warn') ? 'warn' : 'fine'
}

const worst = (s: Status, level: LimitStatus['level']): Limit | null => (s.max?.level === level ? 'max' : s.daily?.level === level ? 'daily' : null)

/** The first line of the card. */
export function sentence(s: Status | null): string {
  if (!s) return w.reading
  const broken = s.locked ?? worst(s, 'broken')
  if (broken) return s.locked ? w.brokeLocked(w.limits[broken]) : `${w.broke(w.limits[broken])}.`
  const now = mood(s)
  if (now === 'broken') return `${w.notKept}.`
  if (now === 'unknown') return `${w.notKnown}.`
  const warned = worst(s, 'warn')
  if (warned) return `${w.used(w.limits[warned], share(Math.floor(s[warned]!.used ?? 0)))}.`
  const at = goal(s)
  return at === null ? `${w.kept}.` : s.target!.reached ? w.keptAndReached : w.keptAt(share(at))
}

export function dailySays(l: LimitStatus, s: Status, at: number, currency: string) {
  return `${w.floor(whole(l.floor, currency))}. ${w.newIn(duration(s.nextReset - at))}`
}

export function maxSays(l: LimitStatus, p: Profile, currency: string) {
  return `${w.floor(whole(l.floor, currency))}, ${!p.max || p.max.follows === 'nothing' ? w.fixed : w.trails(whole(l.from, currency))}`
}

/** The days with a gain, or null without that rule. */
export function gainSays(s: Status, currency: string): string | null {
  const g = s.gainDays
  if (!g) return null
  const done = g.done + (g.today ? 1 : 0)
  const rest = g.today ? null : done < g.needed && g.gain !== null ? w.missingToday(missing(g.gain - s.today, currency)) : null
  return [w.of(String(done), String(g.needed)), rest].filter(Boolean).join(', ')
}
export const gainName = (p: Profile, currency: string) => w.daysFrom(p.gainDays ? amountText(p.gainDays.gain, currency) : '')

/** `open`: nothing is broken, but it is not reached yet. */
export interface Row { name: string; value: string; is: 'ok' | 'open' | 'bad' }

/** Friday, on the clock of the server. */
export const isFriday = (at: number, clockOffset: number | null) => new Date(at + (clockOffset ?? 0) * 1000).getUTCDay() === 5

/** Every rule that is neither a limit nor the target. */
export function rowsOf(p: Profile, s: Status, currency: string, positions: number, friday: boolean, newsKnown: boolean): Row[] {
  const rows: Row[] = []
  const add = (name: string, value: string, is: Row['is']) => rows.push({ name, value, is })
  if (s.tradingDays) {
    const done = s.tradingDays.done + (s.tradingDays.today ? 1 : 0)
    add(w.rowDays, w.of(String(done), String(s.tradingDays.needed)), done >= s.tradingDays.needed ? 'ok' : 'open')
  }
  if (s.gainDays) add(gainName(p, currency), gainSays(s, currency)!, s.gainDays.done + (s.gainDays.today ? 1 : 0) >= s.gainDays.needed ? 'ok' : 'open')
  if (s.bestDay) {
    const { percent: now, limit, kept } = s.bestDay
    add(w.bestDay, now === null ? w.noProfit : w.bestAllowed(share(Math.round(now)), share(limit)), kept ? 'ok' : 'open')
  }
  if (p.lots.total !== null) add(w.lots, s.lots ? w.of(lots(s.lots.now), lots(s.lots.limit)) : w.unknown, s.lots ? (s.lots.kept ? 'ok' : 'bad') : 'open')
  for (const x of s.tooManyLots) add(w.lotsOf(x.symbol), w.of(lots(x.volume), lots(p.lots.perSymbol ?? 0)), 'bad')
  if (p.openTrades !== null) add(w.open, s.openTrades ? w.of(String(s.openTrades.now), String(s.openTrades.limit)) : w.unknown, s.openTrades ? (s.openTrades.kept ? 'ok' : 'bad') : 'open')
  // Without positions that are certain nobody knows of a hedge.
  if (p.noHedging) add(w.hedging, s.equity === null ? w.unknown : s.hedged.join(', ') || w.noHedge, s.equity === null ? 'open' : s.hedged.length ? 'bad' : 'ok')
  if (p.news !== null) add(w.news, newsKnown ? w.newsAround(p.news) : w.noCalendar, newsKnown ? 'ok' : 'open')
  if (p.weekend !== null) {
    if (s.openAtWeekend) add(w.weekend, w.stillOpen, 'bad')
    else if (positions > 0) add(w.weekend, friday ? w.closeToday : w.stillOpen, 'open')
    else add(w.weekend, w.nothingOpen, 'ok')
  }
  for (const o of p.own) add(o.name, o.text, o.done ? 'ok' : 'open')
  return rows
}

/** One line of the log. */
export function eventText(e: Entry, p: Profile | null): string {
  if (e.kind === 'warned') return w.events.warned(w.limits[e.limit], share(p?.warnAt ?? 80))
  if (e.kind === 'broken') return w.events.broken(w.limits[e.limit])
  if (e.kind !== 'refused') return w.events[e.kind]
  const limit = e.problems.includes('lotsPerOrder') ? p?.lots.perOrder : e.problems[0] === 'lotsTotal' ? p?.lots.total : null
  return w.events.refused(limit ? w.tooManyLots(lots(e.volume), lots(limit)) : w.problems[e.problems[0] ?? 'unknown'])
}

/** What the order does to each rule, what it breaks first. */
export function checkRows(p: Profile, s: Status, v: Verdict, o: OrderRequest, currency: string, newsKnown: boolean): Row[] {
  const has = (x: Verdict['problems'][number]) => v.problems.includes(x)
  const rows: Row[] = []
  const add = (name: string, bad: boolean, value: string) => rows.push({ name, value, is: bad ? 'bad' : 'ok' })
  if (has('unknown')) add(w.title, true, w.notNow)
  if (has('noStop')) add('Stop Loss', true, w.notLimited)
  // Without a stop loss it can be the others alone that use up what is left.
  const all = v.loss === null && !v.others ? null : (v.loss ?? 0) + (v.others ?? 0)
  const loss = (name: string, l: LimitStatus | null, bad: boolean) => {
    if (l) add(name, bad, bad && all !== null ? w.needs(left(l.left, currency), whole(all, currency)) : left(l.left, currency))
  }
  loss(w.leftToday, s.daily, has('dailyLoss'))
  loss(w.leftAll, s.max, has('maxLoss'))
  if (p.lots.perOrder !== null && has('lotsPerOrder')) add(w.units.lots, true, w.of(lots(o.volume), lots(p.lots.perOrder)))
  if (p.lots.perSymbol !== null && has('lotsPerSymbol')) add(w.lotsOf(o.symbol), true, w.tooManyLots(lots(o.volume), lots(p.lots.perSymbol)))
  if (s.lots) add(w.lots, has('lotsTotal'), w.of(lots(s.lots.now + o.volume), lots(s.lots.limit)))
  if (s.openTrades) add(w.open, has('openTrades'), w.of(String(s.openTrades.now + 1), String(s.openTrades.limit)))
  if (p.noHedging) add(w.hedging, has('hedging'), has('hedging') ? w.against : w.noHedge)
  if (p.news !== null && has('news')) add(w.news, true, w.near(p.news))
  if (p.news !== null && has('unknown') && !newsKnown) add(w.news, true, w.noCalendar)
  if (has('weekend')) add(w.weekend, true, w.closed)
  return rows.sort((a, b) => Number(b.is === 'bad') - Number(a.is === 'bad'))
}

/** Whether an order without a stop loss passes a limit that nobody can compare it with. */
export const notCompared = (p: Profile, o: OrderRequest) => o.sl == null && (p.daily !== null || p.max !== null)

/** The most lots that keep every rule, or null if fewer lots do not help. */
export function fitting(p: Profile, s: Status, v: Verdict, o: OrderRequest, c: Contract | null): { lots: number; loss: number } | null {
  const sized: Verdict['problems'] = ['dailyLoss', 'maxLoss', 'lotsPerOrder', 'lotsPerSymbol', 'lotsTotal']
  if (!c?.volumeStep || c.volumeMin === null || v.problems.length === 0 || v.problems.some((x) => !sized.includes(x))) return null
  // How many are open in the symbol is not told here.
  if (v.problems.includes('lotsPerSymbol')) return null
  let most = o.volume
  if (p.lots.perOrder !== null) most = Math.min(most, p.lots.perOrder)
  if (p.lots.total !== null && s.lots) most = Math.min(most, p.lots.total - s.lots.now)
  const each = v.loss === null ? null : v.loss / o.volume
  for (const l of [s.daily, s.max]) {
    if (!l) continue
    if (l.left === null || each === null || v.others === null) return null
    // At the limit is too much already, and prices move on while one thinks.
    if (each > 0) most = Math.min(most, ((l.left - (p.lock ? p.early : 0) - v.others) * 0.995) / each)
  }
  if (!(most > 0)) return null
  const fit = lotsDown(most, c.volumeStep)
  return fit >= c.volumeMin && fit < o.volume ? { lots: fit, loss: each === null ? 0 : each * fit } : null
}

/** Money as people type it, also with a mark between the thousands. */
export function readMoney(text: string): number | null {
  const s = text.trim()
  const grouped = lang === 'en' ? /^[1-9]\d{0,2}(,\d{3})+(\.\d+)?$/ : /^[1-9]\d{0,2}(\.\d{3})+(,\d+)?$/
  return parse(grouped.test(s) ? s.replaceAll(lang === 'en' ? ',' : '.', '') : s, 2)
}
export const typedMoney = (value: number | null) => (value === null ? '' : value.toLocaleString(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 }))

interface Booked { time: number; profit: number; commission: number; swap: number }

/**
 * When an account with this balance began with `start`: before the trade from
 * which on all results make the difference. In UTC, null if there is none.
 */
export function beginOf(start: number, balance: number, deals: Booked[], clockOffset: number): number | null {
  const all = [...deals].sort((a, b) => a.time - b.time)
  let at: number | null = null
  let rest = balance
  for (let i = all.length - 1; i >= 0; i--) {
    const d = all[i]!
    rest -= d.profit + d.commission + d.swap
    if (Math.abs(rest - start) < 0.005) at = i
  }
  if (at === null) return null
  // The server's clock may have been an hour further in summer.
  const before = all[at]!.time - 3_660_000
  return Math.max(before, at > 0 ? all[at - 1]!.time + 1000 : before) - clockOffset * 1000
}

