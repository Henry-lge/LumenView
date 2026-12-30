import { lang, locale } from './lang'

const cache = new Map<number, Intl.NumberFormat>()

export function price(value: number, digits: number): string {
  let f = cache.get(digits)
  if (!f) {
    f = new Intl.NumberFormat(locale, { minimumFractionDigits: digits, maximumFractionDigits: digits })
    cache.set(digits, f)
  }
  return f.format(value)
}

/** Seconds of the server's clock as HH:MM:SS. */
export function serverClock(seconds: number): string {
  return new Date(seconds * 1000).toISOString().slice(11, 19)
}

export function utcOffset(seconds: number): string {
  const sign = seconds < 0 ? '−' : '+'
  const minutes = Math.abs(seconds) / 60
  const rest = minutes % 60
  return `UTC${sign}${Math.floor(minutes / 60)}${rest ? `:${String(rest).padStart(2, '0')}` : ''}`
}

const whole = new Intl.NumberFormat(locale, { maximumFractionDigits: 0 })
const compact = new Intl.NumberFormat(locale, { notation: 'compact', maximumFractionDigits: 2 })

export function volume(value: number): string {
  return (Math.abs(value) < 1e6 ? whole : compact).format(value)
}

const lotFormat = new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 8 })

export function lots(value: number): string {
  return lotFormat.format(value)
}

/** `digits`: fewer after the point than the currency has. */
export function money(value: number, currency: string, digits?: number): string {
  try {
    return new Intl.NumberFormat(locale, { style: 'currency', currency, ...(digits !== undefined && { minimumFractionDigits: digits, maximumFractionDigits: digits }) }).format(value).replace('-', '−')
  } catch {
    // Some accounts use invented currencies.
    return `${price(value, digits ?? 2)} ${currency}`.replace('-', '−')
  }
}

/** With a plus or a real minus in front, for profits and losses. */
export const signed = (value: number, currency: string) => `${value > 0 ? '+' : ''}${money(value, currency)}`

/** English writes the sign without a space. */
export const withPercent = (text: string) => `${text}${lang === 'en' ? '%' : ' %'}`

const percentFormat = new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 })

export function percent(value: number): string {
  return withPercent(percentFormat.format(value))
}
