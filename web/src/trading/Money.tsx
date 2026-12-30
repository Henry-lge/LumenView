import { live, useCell } from '../live'
import { moneyOf } from '../practice/tag'
import { venue } from '../practice/venue'
import { t } from '../strings'

/** The kind of the broker's account, wherever charts are, also while the user practises. */
export function AccountChip() {
  const kind = useCell(live.portfolio)?.kind
  return kind ? <em className={`chip ${kind === 'demo' ? 'demo' : 'real'}`} title={t.accountKind.kinds[kind]}>{t.accountKind.kinds[kind]}</em> : null
}

/** Stands wherever something is about to be sent, unless it is only a demo account. */
export function RealMoney() {
  useCell(live.portfolio)
  useCell(venue.mode)
  const kind = moneyOf()
  return kind === 'real' || kind === 'unknown' ? <p className="real-money">{t.accountKind.kinds[kind]}</p> : null
}
