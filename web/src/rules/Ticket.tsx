import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { calendar } from '../calendar'
import { canTell } from '../calendar/news'
import { type OrderRequest, type Side, trade } from '../core/trade'
import { lots, money, price, signed } from '../format'
import { Icon } from '../icons'
import { live, now, useCell } from '../live'
import { replay } from '../practice/replay'
import { venue } from '../practice/venue'
import type { SymbolInfo } from '../api'
import { t } from '../strings'
import { profit, openProfit } from '../trading/account'
import { asking, planner } from '../trading/ask'
import { isGood } from '../trading/send'
import { rulesApi, type Verdict } from './model'
import { Sure } from './Form'
import { type Known, Rows, useRules } from './Status'
import { checkRows, fitting, left, notCompared, whole } from './text'
import { w } from './words'

/** What the program says about the planned order, again whenever it or the account changes. null: nothing to say. */
export function useCheck(side: Side | null, symbol: string): { known: Known; verdict: Verdict; order: OrderRequest } | null {
  const known = useRules()
  const [answer, setAnswer] = useState<{ of: string; verdict: Verdict; order: OrderRequest } | null>(null)
  const draft = planner.orderFor(symbol)
  const contract = planner.source.contract(symbol)
  // The program reads the account anew at most every second, and so does this.
  const at = useCell(now)
  const order = side && known && contract && planner.orderValues(draft).volume ? planner.request(side, draft) : null
  const { clientOrderId: _, ...said } = order ?? { clientOrderId: '' }
  const key = order ? JSON.stringify([known!.accountId, said]) : ''
  const latest = useRef(order)
  latest.current = order
  useEffect(() => {
    if (!key || !known) return
    let current = true
    const ask = latest.current!
    const timer = setTimeout(() => {
      rulesApi.check(known.accountId, ask).then((verdict) => current && setAnswer(verdict && { of: key, verdict, order: ask }), () => current && setAnswer(null))
    }, 120)
    return () => {
      current = false
      clearTimeout(timer)
    }
  }, [key, Math.floor(at / 2000)])
  return known?.status && order && answer?.of === key ? { known, verdict: answer.verdict, order: answer.order } : null
}

/** The order next to the rules, what it breaks first. */
export function OrderCheck({ known, verdict, order }: { known: Known; verdict: Verdict; order: OrderRequest }) {
  const agenda = useSyncExternalStore(calendar.subscribe, calendar.snapshot)
  const rows = checkRows(known.profile, known.status!, verdict, order, known.currency, canTell(agenda, useCell(now)))
  if (rows.length === 0) return null
  return (
    <section className="rules-check" role="group" aria-label={w.title}>
      <strong>{w.title}</strong>
      <Rows rows={rows} />
      {notCompared(known.profile, order) && <p className="hint">{w.notCompared}</p>}
    </section>
  )
}

/** Instead of the button that would send it. */
export function Refused({ known, verdict, order, onLots }: { known: Known; verdict: Verdict; order: OrderRequest; onLots: (value: number) => void }) {
  const fit = fitting(known.profile, known.status!, verdict, order, planner.source.contract(order.symbol))
  return (
    <>
      {fit && <button type="button" className="second lower" onClick={() => onLots(fit.lots)}>{w.lower(lots(fit.lots))}</button>}
      <button type="button" className="second barred" disabled><Icon name="lock" size={15} />{w.lockedSide[order.side]}</button>
      {fit && <p className="hint">{w.lowered(lots(fit.lots), money(fit.loss, known.currency))}</p>}
    </>
  )
}

interface LockedProps { info: SymbolInfo | undefined; onJournal: () => void; onRules: () => void }

/** Instead of the form while the rules lock the account. */
export function LockedTicket({ info, onJournal, onRules }: LockedProps) {
  const known = useRules()
  const account = useCell(live.portfolio)
  const quote = useCell(venue.quote(info?.name ?? ''))
  // Prices change all the time, once per second is enough here.
  useCell(now)
  const [failed, setFailed] = useState(false)
  const [busy, setBusy] = useState(false)
  const s = known?.status
  if (!known || !s?.locked || !account) return null
  const { currency, accountId } = known
  const day = s.locked === 'daily'
  const at = (value: number | undefined) => (value && info ? price(value, info.digits) : '–')
  const open = openProfit(account)
  const today = open === null ? null : s.today + open
  const cancel = async () => {
    setBusy(true)
    const results = await Promise.all(account.orders.map((o) => trade.cancel(accountId, o.ticket).then((r) => isGood(r), () => false)))
    setFailed(results.includes(false))
    setBusy(false)
  }
  return (
    <div className="order locked-ticket">
      <section>
        <div className="sides">
          <button type="button" className="sell" disabled>{t.trade.sell}<b>{at(quote?.bid)}</b></button>
          <button type="button" className="buy" disabled>{t.trade.buy}<b>{at(quote?.ask)}</b></button>
        </div>
      </section>
      <section className="why">
        <h1><Icon name="lock" size={20} />{day ? w.lockedToday : w.lockedAll}</h1>
        <p>{day ? w.lockedTodayText : w.lockedAllText}</p>
        <dl>
          <div><dt>{w.today}</dt><dd>{today === null ? w.unknown : signed(today, currency)}</dd></div>
          {s.max && s.locked === 'daily' ? <div><dt>{w.leftAll}</dt><dd>{left(s.max.left, currency)}</dd></div> : s.max && <div><dt>{w.limits.max}</dt><dd>{whole(s.max.limit, currency)}</dd></div>}
        </dl>
        {s.mayLift && <Sure className="second" label={w.lift} sure={w.liftSure} onSure={() => rulesApi.lift(accountId).catch(() => planner.notice(w.failed))} />}
        {!day && <button type="button" className="second" onClick={onRules}>{w.restart}</button>}
      </section>
      <section className="goes-on">
        <strong>{w.goesOn}</strong>
        {account.positions.map((p) => {
          const q = live.quote(p.symbol).value
          const value = profit(p, q?.bid ?? 0, q?.ask ?? 0)
          return (
            <div key={p.ticket}>
              <p>{p.symbol}, {t.trade[p.side]} {lots(p.volume)}<small className={value !== null && value < 0 ? 'lost' : 'won'}>{value === null ? w.unknown : signed(value, currency)}</small></p>
              <button type="button" className="second" onClick={() => asking.set({ what: 'close', item: p })}>{t.trade.close}</button>
            </div>
          )
        })}
        <ul className="rule-rows">
          <li className="ok"><Icon name="check" size={14} width={2.5} /><span>{w.tighter}</span></li>
          <li className="ok">
            <Icon name="check" size={14} width={2.5} /><span>{w.cancelOrders}</span>
            {account.orders.length > 0 && <Sure label={w.cancelAll(account.orders.length)} sure={w.cancelSure(account.orders.length)} disabled={busy} onSure={cancel} />}
          </li>
        </ul>
        {failed && <p className="error" role="alert">{w.notCancelled}</p>}
      </section>
      <section>
        <button type="button" className="second" onClick={() => replay.choose()}>{w.practise}</button>
        <button type="button" className="quiet" onClick={onJournal}>{w.journal}</button>
      </section>
    </div>
  )
}
