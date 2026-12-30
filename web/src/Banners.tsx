import { locale } from './lang'
import type { ReactNode } from 'react'
import { leave } from './accounts'
import type { State } from './api'
import { trade } from './core/trade'
import { lots } from './format'
import { Icon, type IconName } from './icons'
import { Cell, live, useCell } from './live'
import { LockLine, w as words } from './rules'
import { t } from './strings'
import { unwatched } from './watch'

/** The user has read that plans are missing. */
const read = new Cell(false)

/** What the user must know before anything else, below the top bar on every page. */
export function Banners({ state, onRules, onLock }: { state: State; onRules?: () => void; onLock?: () => void }) {
  const account = useCell(live.portfolio)
  const plans = useCell(live.plans)
  const seen = useCell(read)
  const left = useCell(unwatched)
  const rules = useCell(live.rules)
  const looked = (id: string) => account && void trade.dismiss(account.accountId, id).catch(() => {})
  return (
    <>
      {state.phase === 'reconnecting' && <Banner icon="wifi-off">{t.reconnecting}</Banner>}
      {state.phase === 'failed' && (
        <Banner icon="wifi-off" bad action={t.loginAgain} onAction={() => leave()}>
          {t.failed}. {state.error === 'certificate' ? t.failedCertificate : state.error && t.errors[state.error]}
        </Banner>
      )}
      <LockLine onWhat={onLock} />
      {rules.unreadable && <Banner icon="triangle-alert" bad action={onRules && words.enterAgain} onAction={onRules}>{words.unreadable}</Banner>}
      {rules.unsaved && <Banner icon="triangle-alert">{words.unsaved}</Banner>}
      {left.length > 0 && <Banner icon="triangle-alert">{t.practice.unwatched(left.join(', '))}</Banner>}
      {account?.problem && state.phase === 'online' && <Banner icon="triangle-alert" bad>{t.trade.problem}</Banner>}
      {plans?.problem && !seen && <Banner icon="triangle-alert" bad action={t.care.understood} onAction={() => read.set(true)}>{t.care.missing[plans.problem]}</Banner>}
      {account?.checking.filter((c) => c.missing).map((c) => (
        <Banner key={c.ticket} icon="triangle-alert" bad action={t.trade.looked} onAction={() => looked(c.clientOrderId)}>
          {t.trade.missing(`${t.trade[c.side]} ${lots(c.filled)} ${c.symbol}`, c.ticket)}
        </Banner>
      ))}
      {account?.unclear.map((o) => (
        <Banner key={o.clientOrderId} icon="triangle-alert" bad action={t.trade.looked} onAction={() => looked(o.clientOrderId)}>
          {t.trade.unclear(`${t.trade[o.side]} ${lots(o.volume)} ${o.symbol}`, new Date(o.at).toLocaleTimeString(locale))}
        </Banner>
      ))}
    </>
  )
}

function Banner({ icon, bad, action, onAction, children }: { icon: IconName; bad?: boolean; action?: string; onAction?: () => void; children: ReactNode }) {
  return (
    <div className={`state-banner ${bad ? 'bad' : ''}`} role={bad ? 'alert' : 'status'}>
      <Icon name={icon} />
      <p>{children}</p>
      {action && <button className="second" onClick={onAction}>{action}</button>}
    </div>
  )
}
