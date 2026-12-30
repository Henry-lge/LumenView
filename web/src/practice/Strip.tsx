import { Icon } from '../icons'
import { live, useCell } from '../live'
import type { useAiAccess } from '../remote/Access'
import { t } from '../strings'
import { planner } from '../trading/ask'
import { venue } from './venue'

/** Says so if it did not work, because something is still on its way. */
export function toBroker() {
  if (!venue.use('broker')) planner.notice(t.practice.notNow)
}

/** As long as the user does not trade with the broker: that it is so, and what goes on there meanwhile. */
export function Strip({ ai: { access } }: { ai: ReturnType<typeof useAiAccess> }) {
  const mode = useCell(venue.mode)
  const account = useCell(live.portfolio)
  const plans = useCell(live.plans)
  if (mode === 'broker') return null
  const known = account && !account.problem
  const running = plans && plans.accountId === account?.accountId ? plans.plans.filter((p) => p.paused?.why !== 'lost') : []
  return (
    <div className="strip" role="status">
      <Icon name={mode === 'paper' ? 'flask-conical' : 'history'} />
      <p>
        <strong>{t.practice.strip[mode]}</strong>{' '}
        {known ? t.practice.real(account.positions.length + account.checking.length, account.orders.length) : t.practice.realUnknown}
        {running.length > 0 && ` ${t.care.onBroker(running.length, running.filter((p) => p.paused).length)}`}
        {access?.status?.policy.enabled && !access.status.stopped && ` ${t.practice.ai}`}
      </p>
      <button className="second" onClick={toBroker}>{t.practice.toBroker}</button>
    </div>
  )
}
