import { isBuiltIn } from '../analysis/windows'
import { levelName, pips, spanNames } from '../analysis/words'
import { timeframes } from '../feed'
import { price, withPercent } from '../format'
import { locale } from '../lang'
import { suppliedName, titleNow } from '../pine/library'
import type { Notice } from '../pine/store'
import { t } from '../strings'
import { type Alarm, closing, type Fired, type IndicatorAlarm, type PriceAlarm, type Trouble } from './store'
import { w } from './texts'

export { w }

const label = (name: string) => timeframes.find((x) => x.name === name)?.label ?? name
/** Values of indicators can be prices, or anything else. */
const number = (value: number) => value.toLocaleString(locale, { maximumSignificantDigits: 6 })

/** A note can be a whole page. */
const short = (text: string) => {
  const line = text.trim().replace(/\s+/g, ' ')
  return line.length > 120 ? `${line.slice(0, 119)}…` : line
}

const priceName = (a: PriceAlarm) => (a.rises === null ? t.alarms.reaches : a.rises ? t.alarms.rises : t.alarms.falls)(price(a.price, a.digits))
const lineName = (a: IndicatorAlarm, name: string) => (name === closing ? w.close : titleNow(a.script, name))
const indicatorName = (a: IndicatorAlarm) =>
  w.crosses(suppliedName(a.script) ?? a.name, label(a.timeframe), lineName(a, a.plot), w.crossings[a.when], typeof a.than === 'number' ? number(a.than) : lineName(a, a.than))

export const windowName = (name: string) => (isBuiltIn(name) ? spanNames[name] : name)

export function nameOf(a: Alarm): string {
  switch (a.kind) {
    case 'price': return priceName(a)
    case 'setup': return t.alarms.setup(label(a.timeframe))
    case 'line': return w.line(a.what, label(a.timeframe))
    case 'zone': return w.zone(a.what)
    case 'zones': return w.anyZone(label(a.timeframe))
    case 'indicator': return indicatorName(a)
    case 'note': return w.note
    case 'spread': return w.spread(number(a.times))
    case 'structure': return a.what === 'sweep' ? `${w.sweepOf}${a.way ? `, ${w.ways[a.way]}` : ''}` : `${w.structures[a.what]}${a.way ? ` ${w.way[a.way]}` : ''}`
    case 'imbalance': return w.imbalance[a.side](withPercent(number(a.percent)))
    case 'session': return w.sessionBegins(w.sessions[a.session])
    case 'killzone': return w.sessionBegins(`${w.killzone} ${windowName(a.window)}`)
    case 'trades': return w.trades(number(a.ticks))
    case 'divergence': return w.divergence(label(a.timeframe))
    case 'news': return w.news(w.minutes(a.minutes))
    case 'rule': return w.rule(withPercent(number(a.percent)))
  }
}

export const troubleText = (a: Alarm, trouble: Trouble) => (trouble.kind === 'error' ? w.failed(trouble.message) : trouble.kind === 'unavailable' ? w.noDepth : trouble.kind === 'noCalendar' ? w.noCalendar : trouble.kind === 'noLimit' ? w.noLimit : a.kind === 'killzone' ? w.goneWindow : a.kind === 'indicator' ? w.goneScript : w.goneDrawing)
export const endText = (at: number) => new Date(at).toLocaleString(locale, { day: 'numeric', month: 'numeric', year: '2-digit', hour: '2-digit', minute: '2-digit' })

/** What the user reads when it fires. */
export function noticeOf(f: Fired): Omit<Notice, 'id' | 'at' | 'time'> {
  const { id, note, by } = f.alarm
  return { ...plainNotice(f), alarm: id, ...(note && { note }), ...(by && { by }) }
}

function plainNotice(f: Fired): Omit<Notice, 'id' | 'at' | 'time'> {
  const { symbol } = f.alarm
  const text = nameOf(f.alarm)
  switch (f.kind) {
    case 'price': return { from: t.alarms.price, symbol, text, detail: price(f.price, f.alarm.digits) }
    case 'line': return { from: w.fromLine, symbol, timeframe: f.alarm.timeframe, text, detail: price(f.price, f.alarm.digits) }
    case 'zone': {
      const { digits } = f.alarm
      return { from: w.fromZone, symbol, text, detail: `${price(f.price, digits)} · ${w.range(price(f.bottom, digits), price(f.top, digits))}` }
    }
    case 'zones': {
      const { digits, timeframe } = f.alarm
      const { kind, bottom, top } = f.zone
      return { from: w.fromZone, symbol, timeframe, text, detail: `${price(f.price, digits)} · ${w.zoneNames[kind]} ${w.range(price(bottom, digits), price(top, digits))}` }
    }
    case 'note': return { from: w.fromNote, symbol, text: f.text.trim() ? w.noteSays(short(f.text)) : text, detail: price(f.price, f.alarm.digits) }
    case 'spread': return { from: w.fromSpread, symbol, text, detail: `${w.spreadNow(pips(f.spread, f.unit), number(f.ratio))}${f.alarm.seconds ? `, ${f.seconds} ${w.seconds}` : ''}` }
    case 'structure': {
      const { digits, level, up, alarm: { what, timeframe } } = f
      const news = level ? w.sweepAt(levelName(level, !up), up) : `${w.structures[what]} ${w.way[up ? 'up' : 'down']}`
      return { from: w.fromStructure, symbol, timeframe, text: news, detail: price(f.price, digits) }
    }
    case 'imbalance': return { from: w.fromImbalance, symbol, text, detail: w.shares(withPercent(number(Math.round(f.bids))), withPercent(number(100 - Math.round(f.bids)))) }
    case 'session': return { from: w.session, symbol, text }
    case 'killzone': return { from: w.killzone, symbol, text }
    case 'trades': return { from: w.chips.trades, symbol, text, detail: w.tradesNow(number(f.found.ticks), number(f.found.price), withPercent(number(Math.round(f.found.up)))) }
    case 'divergence': return { from: w.chips.divergence, symbol, timeframe: f.alarm.timeframe, text: `${text}, ${w.ways[f.up ? 'up' : 'down']}` }
    case 'news': return { from: w.chips.news, symbol, text: w.newsIn(f.title, w.minutes(f.minutes)), detail: f.currency }
    case 'rule': return { from: w.account, symbol: '', text: w.ruleNow[f.which](withPercent(number(f.percent))) }
    case 'indicator': return { from: w.indicator, symbol, timeframe: f.alarm.timeframe, text, detail: number(f.value) }
    case 'setup': {
      const { side, score, price: now, digits } = f.setup
      return {
        about: 'setups', from: t.alarms.setups, symbol, timeframe: f.alarm.timeframe,
        text: t.alarms.setup(label(f.alarm.timeframe), side ? (side === 'buy' ? 'long' : 'short') : undefined),
        detail: `${now === null ? '' : `${price(now, digits)} · `}${t.alarms.points(score.toLocaleString(locale))}`,
      }
    }
  }
}
