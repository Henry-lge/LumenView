import { withPercent } from '../format'
import { locale } from '../lang'

const two = new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 })
const small = new Intl.NumberFormat(locale, { maximumSignificantDigits: 3 })
const plain = new Intl.NumberFormat(locale, { maximumFractionDigits: 6 })

const minus = (text: string) => text.replace('-', '−')

/** An amount of money. Tests with one unit of a currency pair earn fractions of a cent. */
export function money(x: number | null): string {
  if (x === null) return '–'
  return minus((x !== 0 && Math.abs(x) < 0.1 ? small : two).format(x))
}
export const percent = (x: number | null) => (x === null ? '–' : withPercent(minus(two.format(x))))
export const ratio = (x: number | null) => (x === null ? '–' : minus(two.format(x)))
export const number = (x: number) => minus(plain.format(x))

/** A time on the server's clock. */
export const when = (ms: number) =>
  new Date(ms).toLocaleString(locale, { timeZone: 'UTC', day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' })
