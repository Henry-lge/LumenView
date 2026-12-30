import { locale, pick } from '../lang'

/** As crates/analysis counts: currencies, gold and silver in pips, the rest in whole points. */
export function pipOf(symbol: string, digits: number): { size: number; pips: boolean } {
  const name = symbol.toUpperCase()
  if (name.startsWith('XAU')) return { size: 0.1, pips: true }
  if (name.startsWith('XAG') || (name.includes('JPY') && digits <= 3)) return { size: 0.01, pips: true }
  return digits === 4 || digits === 5 ? { size: 0.0001, pips: true } : { size: 1, pips: false }
}

const format = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 })

/** Without the name of the unit, for example "0,4". */
export const inPips = (difference: number, symbol: string, digits: number) => format.format(Math.abs(difference) / pipOf(symbol, digits).size)

/** "18,2 Pips" */
export function distance(difference: number, symbol: string, digits: number): string {
  const text = inPips(difference, symbol, digits)
  return `${text} ${pipOf(symbol, digits).pips ? (text === '1' ? pick('Pip', 'pip') : pick('Pips', 'pips')) : text === '1' ? pick('Punkt', 'point') : pick('Punkte', 'points')}`
}
