import { setupNames } from '../analysis/words'
import { pick } from '../lang'
import { type Tag } from './tags'

export const tagNames: Record<Tag, string> = { ...setupNames, ...pick({
  asia: 'Asien', london: 'London', overlap: 'London und New York', newYork: 'New York',
  scalp: 'Scalp', overnight: 'Über Nacht', inParts: 'In Teilen geschlossen', addedTo: 'Nachgekauft', quickReentry: 'Schnell nach Verlust', ai: 'Von der KI',
  sweep: 'Sweep', choch: 'CHoCH', withTrend: 'Mit dem Trend', againstTrend: 'Gegen den Trend', trending: 'Trend', ranging: 'Range', premium: 'Im Premium', discount: 'Im Discount',
  wideSpread: 'Hoher Spread', news: 'Nahe Nachricht', highVolatility: 'Hohe Volatilität', lowVolatility: 'Niedrige Volatilität',
}, {
  asia: 'Asia', london: 'London', overlap: 'London and New York', newYork: 'New York',
  scalp: 'Scalp', overnight: 'Overnight', inParts: 'Closed in parts', addedTo: 'Added to', quickReentry: 'Soon after a loss', ai: 'By the AI',
  sweep: 'Sweep', choch: 'CHoCH', withTrend: 'With the trend', againstTrend: 'Against the trend', trending: 'Trend', ranging: 'Range', premium: 'In premium', discount: 'In discount',
  wideSpread: 'Wide spread', news: 'Near news', highVolatility: 'High volatility', lowVolatility: 'Low volatility',
}) }

/** Own tags have the name that the user gave them. */
export const tagName = (tag: string) => (tagNames as Record<string, string>)[tag] ?? tag
