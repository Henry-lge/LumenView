import type { State, SymbolInfo } from '../api'
import type { Side } from '../core/trade'
import { price } from '../format'
import { now, useCell } from '../live'
import { venue } from '../practice/venue'
import { t } from '../strings'
import { planner } from './ask'
import { openDraft } from './draft'
import { useLocked } from './gate'
import { inPips } from './pips'

/** Sell and buy above the chart. They only open a draft. */
export function Quick({ info, state }: { info: SymbolInfo; state: State }) {
  const quote = useCell(venue.quote(info.name))
  const at = useCell(now)
  const locked = useLocked(state)
  // Without prices only its place stays. Otherwise the button beside it would move there, and the next price would put these under the mouse.
  // While the rules lock the account they stay, and say so.
  const ruled = locked !== null && locked === t.trade.errors.ruleBroken
  const off = (locked !== null && !ruled) || !quote || !venue.isFresh(quote, at)
  const button = (side: Side, value: number) => (
    <button className={side} disabled={off || !(value > 0)} title={locked ?? t.plan.quick[side]} onClick={() => ruled ? planner.notice(locked) : openDraft(planner, { symbol: info.name, digits: info.digits, side })}>
      {t.trade[side]} <b>{price(value, info.digits)}</b>
    </button>
  )
  return (
    <div className="quick" role="group" aria-label={t.plan.quickTitle} style={off ? { visibility: 'hidden' } : undefined}>
      {button('sell', quote?.bid ?? 0)}
      <span title={t.spread}>{quote && inPips(quote.ask - quote.bid, info.name, info.digits)}</span>
      {button('buy', quote?.ask ?? 0)}
    </div>
  )
}
