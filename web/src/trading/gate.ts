import type { State } from '../api'
import { live, useCell } from '../live'
import { venue } from '../practice/venue'
import { t } from '../strings'
import { isUnclear } from './rules'

/**
 * Why no new order can go out, null if one can. Everything that opens a
 * position hangs on this one answer: the form, the bar below the chart, the
 * buttons in it and its menu. The core checks again.
 */
export function useLocked(state: State): string | null {
  const account = useCell(venue.portfolio)
  const rules = useCell(live.rules)
  if (state.phase !== 'online') return t.trade.offline
  if (!account) return t.trade.loading
  if (account.blocked) return t.trade.blocked[account.blocked]
  if (account.problem) return t.trade.notCertain
  if (isUnclear(account)) return t.trade.lockedByUnclear
  return rules.accountId === account.accountId && rules.status?.locked ? t.trade.errors.ruleBroken : null
}
