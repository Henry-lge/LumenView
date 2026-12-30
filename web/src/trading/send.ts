import { ApiError } from '../api'
import type { OrderResult, TradeError } from '../core/trade'
import { lots, price } from '../format'
import { t } from '../strings'

/** Whether a result needs no more attention. */
export const isGood = (r: OrderResult) => r.status === 'filled' || r.status === 'placed'

export function describe(r: OrderResult, digits: number): string {
  if (r.status === 'rejected') return t.trade.rejected(t.trade.retcodes[r.retcode ?? 0] ?? t.trade.retcode(r.retcode))
  if (r.status === 'unknown') return t.trade.unknown
  if (r.status === 'placed') return t.trade.placed
  const at = r.price ? price(r.price, digits) : null
  const volume = r.volume === null ? null : lots(r.volume)
  return r.status === 'partial' ? t.trade.partial(volume, at) : t.trade.filled(volume, at)
}

/** `error`: certainly nothing was sent. `lost`: the program did not answer, so nobody knows. */
export type Outcome = { result: OrderResult; lost: boolean; error: null } | { result: null; error: string }

/** The only place that decides what an answer means. It never sends again. */
export async function attempt(send: () => Promise<OrderResult>): Promise<Outcome> {
  try {
    return { result: await send(), lost: false, error: null }
  } catch (err) {
    const code = err instanceof ApiError ? err.code : 'program'
    if (code !== 'program') return { result: null, error: t.trade.errors[code as TradeError] ?? t.trade.errors.internal }
    const result: OrderResult = { clientOrderId: null, status: 'unknown', ticket: null, price: null, volume: null, retcode: null }
    return { result, lost: true, error: null }
  }
}
