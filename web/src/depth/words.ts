import { volume, withPercent } from '../format'
import { pick } from '../lang'
import { shown } from '../trading/numbers'
import { type HeatFilter, isFiltered, type WallRule } from './book'
import type { Shown } from './use'

/** Sizes have no unit here, as nobody has confirmed what the broker counts. */
export const sizeText = volume

export const w = pick({
  live: 'Live',
  /** For all states without steps: a short one for a badge, one sentence, and what to expect. */
  states: {
    waiting: { short: 'Noch nichts da', says: 'Noch ist keine Markttiefe gekommen.', more: 'Sobald dein Broker sie schickt, erscheint sie von selbst. Nicht jeder Broker hat sie für jedes Symbol.' },
    unknown: { short: 'Unbekannt', says: 'Die Markttiefe ist gerade unbekannt.', more: 'LumenView wartet auf einen vollständigen Stand. Das dauert meist bis zu einer halben Minute, manchmal etwa eine Minute.' },
    refused: { short: 'Abgelehnt', says: 'Die Markttiefe ist nicht verfügbar.', more: 'Die Verbindung brach ab, als LumenView danach fragte. Der nächste Versuch kommt bei der nächsten Anmeldung.' },
    full: { short: 'Kein Platz', says: 'Mehr als 4 Symbole gehen nicht gleichzeitig.', more: 'Schließe die Markttiefe eines anderen Symbols, dann erscheint sie hier.' },
    past: { short: 'Nicht im Replay', says: 'Im Replay gibt es keine Markttiefe.', more: 'Dein Broker kennt nur das Orderbuch von jetzt.' },
  } satisfies Record<Exclude<Shown, 'live'>, { short: string; says: string; more: string }>,
  /** The book is there, but nothing of its history yet. */
  begins: { short: 'Beginnt gerade', says: 'Die Aufzeichnung beginnt gerade.', more: 'Walls und Heatmap brauchen den Verlauf. Er kommt gleich.' },
  missing: 'Was fehlt, bleibt in der Liste und erscheint von selbst, sobald die Daten kommen.',
  columnsEmpty: 'Die Spalten Kauf und Verkauf bleiben leer, handeln kannst du trotzdem.',
  size: (size: string) => `Größe ${size}`,
  onlyBroker: 'Die Größen zeigen nur das Buch deines Brokers.',
  book: {
    more: { buy: 'Mehr Kaufinteresse in der Nähe.', sell: 'Mehr Verkaufsinteresse in der Nähe.', even: 'Kauf und Verkauf halten sich die Waage.', one: 'Im Buch steht gerade nur eine Seite.' },
    buy: (share: string) => `Kaufseite ${share}`, sell: (share: string) => `Verkaufseite ${share}`,
    price: 'Preis', sizes: 'Größe', spread: (v: string) => `Spread ${v}`, note: 'Nur das Orderbuch deines Brokers, nicht der ganze Markt',
    unit: 'Die Größen sind Zahlen deines Brokers. In welcher Einheit er zählt, ist nicht bestätigt.',
  },
  walls: {
    one: 'Je eine Wall über und unter dem Preis.', none: 'Zurzeit steht keine Wall.', above: (n: number) => `${n} ${n === 1 ? 'Wall' : 'Walls'} über dem Preis.`, below: (n: number) => `${n} ${n === 1 ? 'Wall' : 'Walls'} unter dem Preis.`,
    both: (a: number, b: number) => `${a} ${a === 1 ? 'Wall' : 'Walls'} über, ${b} unter dem Preis.`,
    sides: { buy: 'Kauf', sell: 'Verkauf' }, since: (time: string) => `steht seit ${time}`, atLeast: (time: string) => `mindestens seit ${time}`, thumb: 'Faustregel',
    rule: ({ times, minutes }: WallRule) => `Eine Wall ist hier eine Stufe, die mindestens ${shown(times)}-mal so groß ist wie üblich an derselben Stelle im Buch und seit mindestens ${shown(minutes)} Min. steht. Das ist eine Faustregel, keine Messung. Nach einer Lücke zählt die Zeit neu.`,
    note: 'Große Orders können jederzeit verschwinden. Markttiefe zeigt Absichten, keine Trades.',
    name: (price: string) => `Wall ${price}`, show: 'Walls zeigen',
  },
  filter: {
    title: 'Heatmap filtern', hint: 'Blendet kleine und flüchtige Liquidität aus, damit nur das Wichtige bleibt.',
    only: 'Nur die größten', onlyHint: 'Preisstufen mit der meisten Liquidität', minutes: 'Mindestens sichtbar', minutesHint: 'Kurz gezeigte Liquidität verschwindet', unit: 'Min.',
    gone: 'Wohl Zurückgezogenes', goneHint: 'Verschwunden, bevor der Preis dort war', near: 'Näherung', whyNear: 'Das Orderbuch sagt nicht, warum eine Größe verschwindet. Wer weiter weg vom Preis steht, als dein Broker zeigt, zählt nicht als zurückgezogen, und auch nicht, was binnen 10 Sekunden wiederkommt.',
    contrast: 'Kontrast automatisch', contrastHint: 'Farben passen sich der Tiefe an', save: 'Als Vorlage sichern', apply: 'Übernehmen',
    wallTimes: 'Wall ab', wallTimesHint: 'So viel mal größer als üblich', wallMinutes: 'Wall steht mindestens', wallMinutesHint: 'Nach einer Lücke zählt die Zeit neu', both: 'Beide Werte für Walls gelten in allen Charts und in der Karte.',
    chip: { only: (p: string) => `Größte ${p}`, minutes: (n: string) => `mindestens ${n} Min.`, gone: 'ohne Zurückgezogenes' }, open: 'Filter ändern', off: 'Filter entfernen',
  },
  tracker: { buy: 'Kaufseite', sell: 'Verkaufseite', all: 'Alle Preisstufen', from: 'Je Preisstufe ab', to: 'Je Preisstufe bis', hint: '0 heißt ohne Grenze. Der Filter gilt je Preisstufe, nicht je Order.', range: (a: string, b: string) => `Je Preisstufe ${a} bis ${b}`, least: (a: string) => `Je Preisstufe ab ${a}`, most: (b: string) => `Je Preisstufe bis ${b}` },
  imbalance: { share: 'Anteil Kaufseite', steps: 'Stufen je Seite', upTo: (n: number) => `Bis zu ${n} Stufen je Seite`, perSide: (n: number) => `${n} ${n === 1 ? 'Stufe' : 'Stufen'} je Seite`, hint: 'Schickt dein Broker weniger, zählen alle, die kommen.' },
  since: (time: string) => `Aufzeichnung läuft seit ${time}. Ältere Markttiefe gibt es beim Broker nicht.`,
  lastHour: (time: string) => `LumenView behält die Markttiefe eine Stunde. Hier beginnt sie um ${time}.`,
}, {
  live: 'Live',
  states: {
    waiting: { short: 'Nothing yet', says: 'No market depth has come yet.', more: 'It appears by itself as soon as your broker sends it. Not every broker has it for every symbol.' },
    unknown: { short: 'Unknown', says: 'The market depth is unknown right now.', more: 'LumenView is waiting for the complete book. This usually takes up to half a minute, sometimes about a minute.' },
    refused: { short: 'Refused', says: 'The market depth is not available.', more: 'The connection broke when LumenView asked for it. It tries again when you log in the next time.' },
    full: { short: 'No room', says: 'No more than 4 symbols work at the same time.', more: 'Close the market depth of another symbol, then it appears here.' },
    past: { short: 'Not in the replay', says: 'There is no market depth in the replay.', more: 'Your broker only knows the order book of now.' },
  },
  begins: { short: 'Just starting', says: 'The recording is just starting.', more: 'Walls and heatmap need the history. It comes in a moment.' },
  missing: 'What is missing stays in the list and appears by itself as soon as the data comes.',
  columnsEmpty: 'The columns Buy and Sell stay empty, you can trade anyway.',
  size: (size: string) => `size ${size}`,
  onlyBroker: 'The sizes only show the book of your broker.',
  book: {
    more: { buy: 'More interest to buy nearby.', sell: 'More interest to sell nearby.', even: 'Buyers and sellers are about even.', one: 'Only one side is in the book right now.' },
    buy: (share: string) => `Buy side ${share}`, sell: (share: string) => `Sell side ${share}`,
    price: 'Price', sizes: 'Size', spread: (v: string) => `Spread ${v}`, note: 'Only the order book of your broker, not the whole market',
    unit: 'The sizes are the numbers of your broker. In which unit it counts is not confirmed.',
  },
  walls: {
    one: 'One wall above and one below the price.', none: 'There is no wall right now.', above: (n: number) => `${n} ${n === 1 ? 'wall' : 'walls'} above the price.`, below: (n: number) => `${n} ${n === 1 ? 'wall' : 'walls'} below the price.`,
    both: (a: number, b: number) => `${a} ${a === 1 ? 'wall' : 'walls'} above, ${b} below the price.`,
    sides: { buy: 'Buy', sell: 'Sell' }, since: (time: string) => `there since ${time}`, atLeast: (time: string) => `at least since ${time}`, thumb: 'Rule of thumb',
    rule: ({ times, minutes }: WallRule) => `A wall here is a step at least ${shown(times)} times as large as usual at the same place in the book that has been there for at least ${shown(minutes)} min. This is a rule of thumb, not a measurement. After a gap the time starts again.`,
    note: 'Large orders can vanish at any time. Market depth shows intentions, not trades.',
    name: (price: string) => `Wall ${price}`, show: 'Show walls',
  },
  filter: {
    title: 'Filter the heatmap', hint: 'Hides small and fleeting liquidity, so that only what matters stays.',
    only: 'Only the largest', onlyHint: 'Prices with the most liquidity', minutes: 'Visible for at least', minutesHint: 'Liquidity shown only briefly disappears', unit: 'min',
    gone: 'Probably withdrawn', goneHint: 'Vanished before the price was there', near: 'Approximation', whyNear: 'The order book does not tell why a size vanishes. What is further from the price than your broker shows does not count as withdrawn, nor does what is back within 10 seconds.',
    contrast: 'Automatic contrast', contrastHint: 'Colours adapt to the depth', save: 'Save as template', apply: 'Apply',
    wallTimes: 'Wall from', wallTimesHint: 'So many times larger than usual', wallMinutes: 'Wall stands for at least', wallMinutesHint: 'After a gap the time starts again', both: 'Both values for walls apply to all charts and to the card.',
    chip: { only: (p: string) => `Largest ${p}`, minutes: (n: string) => `at least ${n} min`, gone: 'without withdrawn' }, open: 'Change the filter', off: 'Remove the filter',
  },
  tracker: { buy: 'Buy side', sell: 'Sell side', all: 'All prices', from: 'Per price from', to: 'Per price up to', hint: '0 means no limit. The filter counts per price, not per order.', range: (a: string, b: string) => `Per price ${a} to ${b}`, least: (a: string) => `Per price from ${a}`, most: (b: string) => `Per price up to ${b}` },
  imbalance: { share: 'Share of the buy side', steps: 'Steps per side', upTo: (n: number) => `Up to ${n} steps per side`, perSide: (n: number) => `${n} ${n === 1 ? 'step' : 'steps'} per side`, hint: 'If your broker sends fewer, all that come count.' },
  since: (time: string) => `Recorded since ${time}. The broker has no older market depth.`,
  lastHour: (time: string) => `LumenView keeps the market depth for one hour. Here it begins at ${time}.`,
})

/** What a filter leaves, in a few words. null: everything. */
export function filterText(f: HeatFilter): string | null {
  if (!isFiltered(f)) return null
  const { chip } = w.filter
  const text = [f.only < 100 && chip.only(withPercent(shown(f.only))), f.minutes > 0 && chip.minutes(shown(f.minutes)), !f.gone && chip.gone].filter(Boolean).join(', ')
  return text[0]!.toUpperCase() + text.slice(1)
}
export const rangeText = (from: number, to: number) => {
  if (!(to > 0)) return from > 0 ? w.tracker.least(sizeText(from)) : w.tracker.all
  return from > 0 ? w.tracker.range(sizeText(Math.min(from, to)), sizeText(Math.max(from, to))) : w.tracker.most(sizeText(to))
}
