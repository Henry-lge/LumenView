import type { AccountKind } from '../core/trade'
import { live } from '../live'
import { t } from '../strings'
import { venue } from './venue'

/** Whose money the next order moves. null: the user practises, or nothing is known yet. */
export function moneyOf(): AccountKind | null {
  return venue.mode.value === 'broker' ? (live.portfolio.value?.kind ?? null) : null
}

/** Names the account on whatever sends an order, unless it is a demo account of the broker. */
export function tag(text: string): string {
  const { value } = venue.mode
  if (value !== 'broker') return `${t.practice.short[value]}: ${text}`
  const kind = moneyOf()
  return kind === 'real' || kind === 'unknown' ? `${t.accountKind.short[kind]}: ${text}` : text
}
