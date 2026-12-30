import { useEffect, useState } from 'react'
import { leave } from '../accounts'
import type { KnownAccount } from '../api'
import { Icon } from '../icons'
import { live, useCell } from '../live'
import { venue } from '../practice/venue'
import { t } from '../strings'
import { planner } from '../trading/ask'
import { type Overview, rulesApi, type Status } from './model'
import { chosen } from './Form'
import { date, goal, left, mood, share } from './text'
import { w } from './words'

/** How an account stood when it was logged in last, for the active one now. */
function says(s: Status, currency: string, active: boolean): string {
  const at = goal(s)
  const one = s.locked ? w.isLocked : s.daily ? w.todayLeft(left(s.daily.left, currency)) : s.max ? w.allLeft(left(s.max.left, currency)) : null
  return [at === null ? null : w.ofGoal(share(at)), one, active ? null : w.asOf(date(s.at))].filter(Boolean).join(', ')
}

/** The accounts in the menu, each with its rules. */
export function AccountRows({ accounts, onRules, onDone }: { accounts: KnownAccount[]; onRules: () => void; onDone: () => void }) {
  const portfolio = useCell(live.portfolio)
  const view = useCell(live.rules)
  const server = useCell(live.state)?.server ?? ''
  const mode = useCell(venue.mode)
  const [all, setAll] = useState<Overview[]>([])
  useEffect(() => void rulesApi.all().then(setAll, () => {}), [])
  const active = portfolio?.accountId ?? null
  const rows = active && !accounts.some((a) => a.id === active) ? [{ id: active, server, ending: '' }, ...accounts] : [...accounts].sort((a, b) => Number(b.id === active) - Number(a.id === active))
  const enter = (id: string | null) => { chosen.set(id); onDone(); onRules() }
  const use = (to: 'broker' | 'paper') => { onDone(); if (to !== mode && !venue.use(to)) planner.notice(t.practice.notNow) }
  return (
    <div className="account-rows">
      {rows.map((a) => {
        const own = all.find((x) => x.accountId === a.id)
        const profile = a.id === active ? view.profile : own?.profile
        const status = a.id === active ? view.status : own?.status
        // The currency of another account is only known once it is logged in.
        const currency = a.id === active ? (portfolio?.currency ?? '') : ''
        const here = a.id === active && mode === 'broker'
        return (
          <div key={a.id} className={here ? 'active' : ''}>
            <button onClick={() => (a.id === active ? use('broker') : (onDone(), leave(a)))}>
              <i className={profile ? mood(status ?? null) : 'none'} />
              <span><b>{a.server}{a.ending && rows.filter((x) => x.server === a.server).length > 1 ? ` · ${a.ending}` : ''}</b><small>{profile ? profile.name || w.title : w.none}</small>
                {profile && <small className="says">{status ? says(status, currency, a.id === active) : w.noStatus}</small>}
              </span>
              {here && <Icon name="check" />}
            </button>
            {!profile && <button className="link" onClick={() => enter(a.id)}>{w.create}</button>}
          </div>
        )
      })}
      {portfolio && (
        <div className={mode === 'paper' ? 'active' : ''}>
          <button onClick={() => use('paper')}>
            <i className="none" /><span><b>{t.practice.names.paper}</b><small>{w.none}</small></span>{mode === 'paper' && <Icon name="check" />}
          </button>
        </div>
      )}
      <hr />
      <button className="entry" onClick={() => { onDone(); leave(null) }}><Icon name="plus" size={15} />{w.other}</button>
      <button className="entry" onClick={() => enter(null)}><Icon name="shield" size={15} />{w.title}</button>
    </div>
  )
}
