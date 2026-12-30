import { withPercent } from '../format'
import { locale, pick } from '../lang'
import type { Group } from './figures'
import type { Mood } from './reckon'

const fixed = (digits: number) => new Intl.NumberFormat(locale, { minimumFractionDigits: digits, maximumFractionDigits: digits })
const [whole, one, two] = [fixed(0), fixed(1), fixed(2)]
const some = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 })
const sign = (v: number, f: Intl.NumberFormat) => {
  const text = f.format(Math.abs(v))
  // What rounds to nothing has no direction.
  return !/[1-9]/.test(text) ? text : `${v < 0 ? '−' : '+'}${text}`
}
const thousand = pick('T', 'K')

export const yieldText = (v: number) => withPercent(two.format(v))
export const contracts = (v: number) => sign(v, whole)
/** For an axis: +40T. */
export const contractsShort = (v: number) => (Math.abs(v) < 1000 ? sign(v, whole) : `${sign(v / 1000, some)}${thousand}`)
export const moved = (v: number, digits: 1 | 2) => (sign(v, digits === 1 ? one : two))
export const inPercent = (v: number) => withPercent(sign(v, one))
export const shareText = (v: number) => two.format(v).replace('-', '−')
/** Numbers of an index: 15,2 and 104,1. */
export const indexText = (v: number) => one.format(v)

const utc = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(locale, { timeZone: 'UTC', ...options })
const [dayMonth, monthName, weekday] = [utc({ day: '2-digit', month: '2-digit' }), utc({ month: 'long' }), utc({ weekday: 'long' })]
export const shortDay = (ms: number) => dayMonth.format(ms)
export const month = (ms: number) => monthName.format(ms)

export const w = pick({
  rates: {
    rises: 'Rendite steigt', falls: 'Rendite fällt', stays: 'Rendite kaum verändert',
    calm: 'der Markt ist ruhig', nervous: 'der Markt ist nervös', fear: 'der Markt hat Angst',
    marketOnly: { calm: 'Der Markt ist ruhig', nervous: 'Der Markt ist nervös', fear: 'Der Markt hat Angst' },
    none: 'Noch keine Werte zu Zinsen und Risiko.',
    hint: 'US10Y ist die Rendite der US-Staatsanleihe mit zehn Jahren Laufzeit. VIX unter 20 gilt als ruhig, über 30 als Angst.',
    day: (d: string) => `Tag, ${d}`, points: 'Prozentpunkte gegenüber dem Tag davor', live: 'live, Broker', last: 'zuletzt, Broker', noPrice: 'keine Kurse', loading: 'wird geladen',
    cfd: (symbol: string) => `${symbol} bei deinem Broker. Das ist ein CFD und nicht der Index selbst.`, sinceClose: 'gegenüber dem letzten Tagesschluss',
    noSymbol: 'kein Symbol gewählt', choose: 'Symbol wählen', chooseFor: (n: string) => `Symbol für ${n}`, change: (n: string) => `Anderes Symbol für ${n} wählen`,
    which: 'So heißt es bei deinem Broker', without: 'Dein Broker führt kein passendes Symbol? Dann lass das Feld leer.', unknownSymbol: 'Dieses Symbol gibt es bei deinem Broker nicht.',
    save: 'Übernehmen', cancel: 'Abbrechen', unsaved: 'Nicht gespeichert, versuche es noch einmal.',
    with: (symbol: string, days: number) => `US10Y gegen ${symbol}, ${days} Tage`, withHint: 'Korrelation der täglichen Veränderungen: 1 heißt gemeinsam, −1 heißt gegenläufig', tooFew: 'zu wenige Tage',
  },
  source: {
    off: 'Diese Quelle ist ausgeschaltet.', on: 'Einschalten', loading: 'Wird geladen …',
    unreachable: 'Die Quelle ist zurzeit nicht erreichbar.', refused: 'Die Quelle nimmt zurzeit keine Anfragen an.', unreadable: 'Die Antwort der Quelle ist nicht lesbar.', failed: 'Zurzeit keine Werte.',
    old: 'Nicht aktuell:',
  },
  cot: {
    badge: 'Wöchentlich', none: (symbol: string) => `Für ${symbol} gibt es keinen COT-Report.`, empty: 'Noch kein Report geladen.',
    net: 'Kontrakte netto', now: 'Stand', week: 'Woche', groups: { speculators: 'Spekulanten', hedgers: 'Absicherer', small: 'Kleine Trader' } as Record<Group, string>,
    says: { forNew: (m: string) => `Spekulanten setzen wieder auf ${m}.`, for: (m: string) => `Spekulanten setzen auf ${m}.`, againstNew: (m: string) => `Spekulanten setzen wieder gegen ${m}.`, against: (m: string) => `Spekulanten setzen gegen ${m}.`, even: (m: string) => `Spekulanten sind bei ${m} unentschieden.` } as Record<Mood, (m: string) => string>,
    markets: {
      EUR: 'den Euro', GBP: 'das Pfund', JPY: 'den Yen', CHF: 'den Franken', CAD: 'den kanadischen Dollar', AUD: 'den australischen Dollar', NZD: 'den Neuseeland-Dollar', MXN: 'den Peso', USD: 'den US-Dollar',
      XAU: 'Gold', XAG: 'Silber', OIL: 'Öl', US500: 'den S&P 500', NAS100: 'den Nasdaq 100', US30: 'den Dow Jones', US2000: 'den Russell 2000', BTC: 'Bitcoin',
    } as Record<string, string>,
    futures: {
      EUR: 'Euro-Future an der CME', GBP: 'Pfund-Future an der CME', JPY: 'Yen-Future an der CME', CHF: 'Franken-Future an der CME', CAD: 'CAD-Future an der CME', AUD: 'AUD-Future an der CME', NZD: 'NZD-Future an der CME', MXN: 'Peso-Future an der CME', USD: 'Dollar-Index-Future an der ICE',
      XAU: 'Gold-Future an der COMEX', XAG: 'Silber-Future an der COMEX', OIL: 'WTI-Future an der NYMEX', US500: 'S&P-500-Future an der CME', NAS100: 'Nasdaq-100-Future an der CME', US30: 'Dow-Jones-Future am CBOT', US2000: 'Russell-2000-Future an der CME', BTC: 'Bitcoin-Future an der CME',
    } as Record<string, string>,
    about: (future: string, asOf: number, at: number, certain: boolean) => `${future}. Stand ${weekday.format(asOf)}, ${shortDay(asOf)}, ${certain ? 'veröffentlicht am' : 'üblicherweise veröffentlicht bis'} ${shortDay(at)} Kommt freitags, an Feiertagen später.`,
    history: (weeks: number) => `Spekulanten netto, die letzten ${weeks} Wochen`, market: 'Währung',
  },
  pane: {
    yield: 'Tageswert, ab heute vom Vortag', cot: 'sichtbar ab Veröffentlichung, nicht ab Stichtag', cotTitle: (group: string) => `COT, ${group} netto`,
    noCot: 'kein COT-Report für dieses Symbol', steps: 'Als Stufen', group: 'Gruppe', side: 'Bei zwei Währungen', sides: { first: 'die erste', second: 'die zweite' } as Record<string, string>,
  },
}, {
  rates: {
    rises: 'The yield is rising', falls: 'The yield is falling', stays: 'The yield hardly moved',
    calm: 'the market is calm', nervous: 'the market is nervous', fear: 'the market is afraid',
    marketOnly: { calm: 'The market is calm', nervous: 'The market is nervous', fear: 'The market is afraid' },
    none: 'No figures on rates and risk yet.',
    hint: 'US10Y is the yield of the ten-year US government bond. A VIX below 20 counts as calm, above 30 as fear.',
    day: (d: string) => `day, ${d}`, points: 'Percentage points against the day before', live: 'live, broker', last: 'last, broker', noPrice: 'no prices', loading: 'loading',
    cfd: (symbol: string) => `${symbol} at your broker. That is a CFD and not the index itself.`, sinceClose: 'since the last daily close',
    noSymbol: 'no symbol chosen', choose: 'Choose symbol', chooseFor: (n: string) => `Symbol for ${n}`, change: (n: string) => `Choose another symbol for ${n}`,
    which: 'Its name at your broker', without: 'Your broker has no suitable symbol? Then leave the field empty.', unknownSymbol: 'Your broker does not have this symbol.',
    save: 'Apply', cancel: 'Cancel', unsaved: 'Not saved, please try again.',
    with: (symbol: string, days: number) => `US10Y against ${symbol}, ${days} days`, withHint: 'Correlation of the daily changes: 1 means together, −1 means opposite', tooFew: 'too few days',
  },
  source: {
    off: 'This source is switched off.', on: 'Switch on', loading: 'Loading …',
    unreachable: 'The source cannot be reached right now.', refused: 'The source accepts no requests right now.', unreadable: 'The answer of the source cannot be read.', failed: 'No figures right now.',
    old: 'Not up to date:',
  },
  cot: {
    badge: 'Weekly', none: (symbol: string) => `There is no COT report for ${symbol}.`, empty: 'No report loaded yet.',
    net: 'Contracts, net', now: 'Now', week: 'Week', groups: { speculators: 'Speculators', hedgers: 'Hedgers', small: 'Small traders' } as Record<Group, string>,
    says: { forNew: (m: string) => `Speculators bet on ${m} again.`, for: (m: string) => `Speculators bet on ${m}.`, againstNew: (m: string) => `Speculators bet against ${m} again.`, against: (m: string) => `Speculators bet against ${m}.`, even: (m: string) => `Speculators are undecided about ${m}.` } as Record<Mood, (m: string) => string>,
    markets: {
      EUR: 'the euro', GBP: 'the pound', JPY: 'the yen', CHF: 'the franc', CAD: 'the Canadian dollar', AUD: 'the Australian dollar', NZD: 'the New Zealand dollar', MXN: 'the peso', USD: 'the US dollar',
      XAU: 'gold', XAG: 'silver', OIL: 'oil', US500: 'the S&P 500', NAS100: 'the Nasdaq 100', US30: 'the Dow Jones', US2000: 'the Russell 2000', BTC: 'bitcoin',
    } as Record<string, string>,
    futures: {
      EUR: 'Euro future at the CME', GBP: 'Pound future at the CME', JPY: 'Yen future at the CME', CHF: 'Franc future at the CME', CAD: 'CAD future at the CME', AUD: 'AUD future at the CME', NZD: 'NZD future at the CME', MXN: 'Peso future at the CME', USD: 'Dollar index future at the ICE',
      XAU: 'Gold future at the COMEX', XAG: 'Silver future at the COMEX', OIL: 'WTI future at the NYMEX', US500: 'S&P 500 future at the CME', NAS100: 'Nasdaq 100 future at the CME', US30: 'Dow Jones future at the CBOT', US2000: 'Russell 2000 future at the CME', BTC: 'Bitcoin future at the CME',
    } as Record<string, string>,
    about: (future: string, asOf: number, at: number, certain: boolean) => `${future}. As of ${weekday.format(asOf)}, ${shortDay(asOf)}, ${certain ? 'published on' : 'usually published by'} ${shortDay(at)}. Comes on Fridays, later around holidays.`,
    history: (weeks: number) => `Speculators net, the last ${weeks} weeks`, market: 'Currency',
  },
  pane: {
    yield: 'Daily figure, from today that of the day before', cot: 'visible from its publication, not from its date', cotTitle: (group: string) => `COT, ${group} net`,
    noCot: 'no COT report for this symbol', steps: 'As steps', group: 'Group', side: 'With two currencies', sides: { first: 'the first', second: 'the second' } as Record<string, string>,
  },
})
