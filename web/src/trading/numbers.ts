import { locale, lang } from '../lang'

/**
 * A number as people type it, with comma or point. null: empty, NaN: not a
 * number. More than `digits` decimals are refused: 2.718 for gold means
 * 2718, not 2,718. In English a comma before three digits is refused for the
 * same reason: 1,234 is a thousand there.
 */
export function parse(text: string, digits = 8): number | null {
  const s = text.trim()
  if (!s) return null
  if (lang === 'en' && /,\d{3}$/.test(s)) return NaN
  const [, decimals = ''] = s.split(/[.,]/)
  return /^\d+([.,]\d+)?$/.test(s) && decimals.length <= digits ? Number(s.replace(',', '.')) : NaN
}

export const shown = (value: number | null) =>
  value === null ? '' : value.toLocaleString(locale, { useGrouping: false, maximumFractionDigits: 10 })
