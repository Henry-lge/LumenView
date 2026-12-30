import { type ReactNode, useEffect, useRef, useState } from 'react'
import { ApiError } from '../api'
import { type CarePlan, type OrderResult, type PendingOrder, type Portfolio, type Position, trade, type TradeError } from '../core/trade'
import { lots, price, signed } from '../format'
import { Icon } from '../icons'
import { Cell, live, now, useCell } from '../live'
import { venue } from '../practice/venue'
import { t } from '../strings'
import { profit } from './account'
import { planner } from './ask'
import { breakEvenOf, type CareForm, type Closable, formOf, maxTargets, pick, planOf, rulesOf } from './care'
import { describe, NumberField, Rows, shown, TradeDialog } from './common'
import { onlyFresh } from './keys'
import { usePlan } from './PlanBar'
import { pipOf } from './pips'
import { exit, isOrder, isOurs, opens, toTick } from './rules'
import { attempt, isGood } from './send'

/** All positions or all orders of one symbol. */
interface OfSymbol { symbol: string; what: 'positions' | 'orders' }

/** The dialog that is open: a ticket, or everything, or everything of a symbol. */
export const caring = new Cell<{ ticket: string } | OfSymbol | 'closeAll' | null>(null)

export function CareDialogs({ account, digits }: { account: Portfolio; digits: (symbol: string) => number }) {
  const open = useCell(caring)
  const close = () => caring.set(null)
  if (open === 'closeAll') return <CloseAll account={account} digits={digits} onClose={close} />
  if (open && 'symbol' in open) return <CloseAll key={`${open.symbol} ${open.what}`} account={account} of={open} digits={digits} onClose={close} />
  // The program only looks after what is at the broker.
  const item = open && venue.mode.value === 'broker' && [...account.positions, ...account.orders].find((x) => x.ticket === open.ticket)
  return item ? <CareDialog key={item.ticket} item={item} account={account} digits={digits(item.symbol)} onClose={close} /> : null
}

/** Sent at once: it can only make the loss smaller. Only a position of another program waits for a yes. */
export function BreakEven({ p, digits, editable }: { p: Position; digits: number; editable: boolean }) {
  usePlan()
  useCell(venue.quote(p.symbol))
  const at = breakEvenOf(p, planner.source.contract(p.symbol), planner.source.quote(p.symbol), digits)
  const free = editable && planner.isFree(p.ticket)
  return (
    <button
      className="second" disabled={!free || 'why' in at} aria-label={t.care.breakEvenNow} title={'why' in at ? t.care.noBreakEven[at.why] : t.care.breakEvenHint}
      onKeyDown={onlyFresh} onClick={() => 'sl' in at && void planner.drop(p.ticket, 'sl', { sl: at.sl }, true)}
    >
      {t.care.breakEvenShort}
    </button>
  )
}

/** Opens the dialog, and tells whether something runs. */
export function CareButton({ ticket, accountId, editable }: { ticket: string; accountId: string; editable: boolean }) {
  const plan = planOf(useCell(live.plans), accountId, ticket)
  if (useCell(venue.mode) !== 'broker') return null
  return (
    <button
      className={`second${plan ? (plan.paused ? ' paused' : ' running') : ''}`} disabled={!editable && !plan} title={plan?.paused ? t.care.paused[plan.paused.why] : plan ? t.care.runs : t.care.hint}
      onClick={() => caring.set({ ticket })}
    >
      {plan?.paused ? t.care.isPaused : t.care.title}
    </button>
  )
}

/** Plans whose position is gone while something of them was open. */
export function LostPlans({ account }: { account: Portfolio }) {
  const plans = useCell(live.plans)
  const known = new Set([...account.positions, ...account.orders, ...account.checking].map((x) => x.ticket))
  if (!plans || plans.accountId !== account.accountId || account.problem) return null
  return plans.plans.filter((p) => p.paused?.why === 'lost' && !known.has(p.ticket)).map((p) => (
    <p key={p.ticket} className="note lost" role="alert">
      <Icon name="triangle-alert" size={16} />
      <span>{t.care.lost(p.symbol, p.ticket)}</span>
      <button className="second" onClick={() => void trade.removePlan(account.accountId, p.ticket).catch(() => {})}>{t.care.remove}</button>
    </p>
  ))
}

/** For calls that change a plan but send no order. */
function useCall(done: () => void) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  async function run(call: () => Promise<void>) {
    if (busy) return
    setBusy(true)
    setError(null)
    try {
      await call()
      done()
    } catch (err) {
      const code = err instanceof ApiError ? err.code : 'program'
      setError(code === 'invalidArgument' ? t.care.refused : code === 'program' ? t.care.noAnswer : t.trade.errors[code as TradeError] ?? t.trade.errors.internal)
      setBusy(false)
    }
  }
  return { busy, error, run }
}

function CareDialog({ item, account, digits, onClose }: { item: Position | PendingOrder; account: Portfolio; digits: number; onClose: () => void }) {
  const [accountId] = useState(account.accountId)
  usePlan()
  useCell(venue.quote(item.symbol))
  const plans = useCell(live.plans)
  const plan = planOf(plans, accountId, item.ticket)
  const [form, setForm] = useState<CareForm>(() => formOf(plan, item.volume, item.symbol, digits))
  const { busy, error, run } = useCall(onClose)
  const contract = planner.source.contract(item.symbol)
  const quote = planner.source.quote(item.symbol)
  const order = isOrder(item) ? item : null
  const open = order ? opens({ side: item.side, kind: order.kind, price: order.price, limit: order.stopLimitPrice }, null) ?? order.price : (item as Position).openPrice
  const checked = rulesOf(form, { side: item.side, volume: item.volume, open, contract, now: order || !quote ? null : exit(item.side, quote) }, item.symbol, digits)
  const unit = pipOf(item.symbol, digits).pips ? t.care.pips : t.care.points
  const [way, unknown] = [item.side === 'buy' ? 1 : -1, item.unknown.sl || item.unknown.tp]
  const set = <K extends 'breakEven' | 'trail'>(key: K, part: Partial<CareForm[K]>) => setForm((f) => ({ ...f, [key]: { ...f[key], ...part } }))
  const target = (i: number, part: Partial<CareForm['targets'][number]>) => setForm((f) => ({ ...f, targets: f.targets.map((g, k) => (k === i ? { ...g, ...part } : g)) }))
  const remove = (i: number) => setForm((f) => ({ ...f, targets: f.targets.filter((_, k) => k !== i), breakEven: { ...f.breakEven, afterTarget: f.breakEven.afterTarget && f.targets.length > 1 } }))
  function add() {
    // The first one where it earns what it risks, or at the take profit.
    const risk = item.sl !== null && (open - item.sl) * way > 0 ? Math.abs(open - item.sl) : null
    const next = risk !== null ? open + risk * way * (form.targets.length + 1) : form.targets.length === 0 ? item.tp : null
    setForm((f) => ({ ...f, targets: [...f.targets, { price: next === null ? '' : shown(toTick(next, contract?.tickSize ?? null, digits)), percent: '50' }] }))
  }
  return (
    <TradeDialog
      title={t.care.dialog(item.symbol)} confirm={plan ? t.care.change : t.care.start} disabled={'problem' in checked || !contract || !planner.source.open() || (unknown && !order)} digits={digits}
      sending={{ busy, result: null, error, run: () => run(() => trade.setPlan(accountId, item.ticket, (checked as Extract<typeof checked, { rules: unknown }>).rules)) }} onClose={onClose}
    >
      <p className="hint">{t.care.hint}</p>
      {plan && <Status plan={plan} digits={digits} busy={busy} onResume={() => void run(() => trade.resumePlan(accountId, plan.ticket))} onRemove={() => void run(() => trade.removePlan(accountId, plan.ticket))} />}
      <Section title={t.care.breakEven} on={form.breakEven.on} onToggle={(on) => set('breakEven', { on })}>
        <div className="fields">
          <NumberField label={t.care.at(unit)} value={form.breakEven.at} onChange={(at) => set('breakEven', { at })} />
          <NumberField label={t.care.plus(unit)} value={form.breakEven.plus} onChange={(plus) => set('breakEven', { plus })} />
        </div>
        <label className="check"><input type="checkbox" checked={form.breakEven.afterTarget} disabled={form.targets.length === 0} onChange={(e) => set('breakEven', { afterTarget: e.target.checked, ...(e.target.checked && { at: '' }) })} />{t.care.afterTarget}</label>
      </Section>
      <Section title={t.care.trail} on={form.trail.on} onToggle={(on) => set('trail', { on })}>
        <div className="fields three">
          <NumberField label={t.care.distance(unit)} value={form.trail.distance} onChange={(distance) => set('trail', { distance })} />
          <NumberField label={t.care.from(unit)} value={form.trail.from} onChange={(from) => set('trail', { from })} />
          <NumberField label={t.care.step(unit)} value={form.trail.step} onChange={(step) => set('trail', { step })} />
        </div>
      </Section>
      <section className="care">
        <header>
          <h2>{t.care.targets}</h2>
          <button type="button" className="second" disabled={form.targets.length >= maxTargets} onClick={add}>{t.care.addTarget}</button>
        </header>
        {form.targets.map((g, i) => (
          <div key={i} className="target">
            <NumberField label={t.care.targetPrice(i + 1)} value={g.price} onChange={(price) => target(i, { price })} />
            <NumberField label={t.care.share} value={g.percent} onChange={(percent) => target(i, { percent })} />
            <button type="button" className="icon" aria-label={t.care.removeTarget(i + 1)} title={t.care.removeTarget(i + 1)} onClick={() => remove(i)}><Icon name="x" size={14} /></button>
          </div>
        ))}
      </section>
      {'problem' in checked && checked.problem !== 'nothing' && <p className="warn">{t.care.problems[checked.problem]}</p>}
      {unknown && <p className="warn">{t.care.paused.unknownStops}</p>}
      {!isOurs(item.comment) && <p className="warn">{t.trade.foreign(item.comment)}</p>}
    </TradeDialog>
  )
}

function Section({ title, on, onToggle, children }: { title: string; on: boolean; onToggle: (on: boolean) => void; children: ReactNode }) {
  return (
    <section className="care">
      <label className="check"><input type="checkbox" role="switch" checked={on} onChange={(e) => onToggle(e.target.checked)} />{title}</label>
      {on && children}
    </section>
  )
}

function Status({ plan, digits, busy, onResume, onRemove }: { plan: CarePlan; digits: number; busy: boolean; onResume: () => void; onRemove: () => void }) {
  const { paused } = plan
  const done = plan.rules.targets.map((g, i) => [t.care.targetAt(i + 1, price(g.price, digits)), t.care.progress(plan.progress[i])] as [string, ReactNode])
  return (
    <>
      {paused && <p className="note" role="alert"><Icon name="triangle-alert" size={16} /><span>{t.care.paused[paused.why]}{paused.why === 'refused' && paused.retcode !== null && ` ${t.trade.retcodes[paused.retcode] ?? t.trade.retcode(paused.retcode)}`}</span></p>}
      {done.length > 0 && <Rows rows={done} />}
      <div className="planned">
        {paused && paused.why !== 'unknownStops' && paused.why !== 'lost' && <button type="button" className="second" disabled={busy} onClick={onResume}>{t.care.resume}</button>}
        <button type="button" className="second" disabled={busy} onClick={onRemove}>{t.care.remove}</button>
      </div>
    </>
  )
}

type Told = { text: string; good: boolean } | 'sending'

/** One after the other, each at most once. Nothing is sent again by itself. */
function CloseAll({ account, of, digits, onClose }: { account: Portfolio; of?: OfSymbol; digits: (symbol: string) => number; onClose: () => void }) {
  // What is there when it opens. A position that opens meanwhile was never seen here.
  const [{ accountId, positions, orders, currency }] = useState(() => (!of ? account : {
    ...account,
    positions: of.what === 'positions' ? account.positions.filter((p) => p.symbol === of.symbol) : [],
    orders: of.what === 'orders' ? account.orders.filter((o) => o.symbol === of.symbol) : [],
  }))
  const onlyOrders = of?.what === 'orders'
  useCell(now)
  usePlan()
  const listed = positions.map((p) => {
    const q = venue.quote(p.symbol).value
    return { p, ticket: p.ticket, ours: isOurs(p.comment), profit: profit(p, q?.bid ?? 0, q?.ask ?? 0) }
  })
  const [chosen, setChosen] = useState(() => (onlyOrders ? new Set(orders.map((o) => o.ticket)) : pick('all', listed)))
  const [told, setTold] = useState<Map<string, Told>>(new Map())
  const [busy, setBusy] = useState(false)
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => void (alive.current = false)
  }, [])
  const started = told.size > 0
  const count = chosen.size
  const sum = listed.reduce<number | null>((all, x) => (!chosen.has(x.ticket) ? all : all === null || x.profit === null ? null : all + x.profit), 0)
  const toggle = (ticket: string, on: boolean) => setChosen((before) => {
    const next = new Set(before)
    if (on) next.add(ticket)
    else next.delete(ticket)
    return next
  })
  async function run() {
    if (busy || started) return
    setBusy(true)
    const tell = (ticket: string, what: Told) => setTold((before) => new Map(before).set(ticket, what))
    let stopped = false
    for (const item of [...positions, ...orders]) {
      if (!chosen.has(item.ticket)) continue
      // On another account nothing that was meant here goes out any more.
      stopped ||= !alive.current || venue.portfolio.value?.accountId !== accountId
      if (stopped) {
        tell(item.ticket, { text: t.care.notSent, good: false })
        continue
      }
      if (!planner.item(item.ticket)) {
        tell(item.ticket, { text: t.care.goneAlready, good: true })
        continue
      }
      tell(item.ticket, 'sending')
      const { result, error } = await attempt((): Promise<OrderResult> => (isOrder(item) ? trade.cancel(accountId, item.ticket) : trade.close(accountId, item.ticket, null)))
      tell(item.ticket, { text: result ? describe(result, digits(item.symbol)) : error ?? '', good: result !== null && isGood(result) })
    }
    setBusy(false)
  }
  const status = (ticket: string) => {
    const x = told.get(ticket)
    return x && <em className={x === 'sending' ? '' : x.good ? 'up' : 'error'}>{x === 'sending' ? t.trade.sending : x.text}</em>
  }
  const row = (item: Position | PendingOrder, value: ReactNode) => (
    <li key={item.ticket}>
      <label className="check">
        <input type="checkbox" checked={chosen.has(item.ticket)} disabled={started} onChange={(e) => toggle(item.ticket, e.target.checked)} />
        <span>{item.symbol} <b className={item.side}>{t.trade[item.side]}</b> {lots(item.volume)}{!isOurs(item.comment) && <small className="warn"> {t.care.otherProgram}</small>}</span>
        {value}
      </label>
      {status(item.ticket)}
    </li>
  )
  return (
    <TradeDialog
      title={of ? `${of.symbol}: ${onlyOrders ? t.care.deleteOrders : t.care.closeAll}` : t.care.closeAll} confirm={onlyOrders ? t.care.deleteCount(count) : t.care.closeCount(count)} disabled={count === 0 || !planner.source.open()} digits={5}
      sending={{ busy, result: null, error: null, run }} finished={started && !busy} onClose={onClose}
    >
      {!started && !onlyOrders && (
        <div className="segments" role="group" aria-label={t.care.which}>
          {(['all', 'winners', 'losers'] as Closable[]).map((w) => <button key={w} type="button" onClick={() => setChosen(pick(w, listed))}>{t.care.closable[w]}</button>)}
        </div>
      )}
      <ul className="closing">{listed.map(({ p, profit }) => row(p, <b className={`end ${profit === null ? '' : profit > 0 ? 'up' : profit < 0 ? 'down' : ''}`}>{profit === null ? '–' : signed(profit, currency)}</b>))}</ul>
      {orders.length > 0 && <>{!onlyOrders && <h2>{t.care.alsoOrders}</h2>}<ul className="closing">{orders.map((o) => row(o, <span className="end">{t.trade.kinds[o.kind]} {price(o.price, digits(o.symbol))}</span>))}</ul></>}
      {!onlyOrders && <Rows rows={[[t.trade.profitNow, sum === null ? '–' : <b className={sum > 0 ? 'up' : sum < 0 ? 'down' : ''}>{signed(sum, currency)}</b>]]} />}
      <p className="hint">{onlyOrders ? t.care.ordersOneByOne : t.care.oneByOne}</p>
    </TradeDialog>
  )
}
