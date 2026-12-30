import { useEffect, useRef, useSyncExternalStore } from 'react'
import type { State, SymbolInfo } from '../api'
import { NewsWarning } from '../calendar'
import type { Tools } from '../chart/tools'
import type { OrderKind, Side } from '../core/trade'
import { lots, percent, price, signed } from '../format'
import { Icon } from '../icons'
import { useCell } from '../live'
import { tag } from '../practice/tag'
import { t } from '../strings'
import { instant, lines, menu, planner } from './ask'
import { careText } from './Templates'
import { openDraft } from './draft'
import { sizer } from './follow'
import { useLocked } from './gate'
import { meaning, onlyFresh } from './keys'
import { RealMoney } from './Money'
import type { ChangeDraft, OrderDraft } from './plan'
import { estimate, isOrder, isOurs, kindAt, opens, problemOf, ratio } from './rules'

export const usePlan = () => useSyncExternalStore(planner.subscribe, planner.snapshot)

const chartElement = () => document.querySelector<HTMLElement>('.cell.active .canvas [tabindex], .cell .canvas [tabindex]')

/** The symbol of the chart that has the focus itself. */
function focused(): string | null {
  const at = document.activeElement
  const id = at?.matches('.canvas [tabindex]') ? at.closest<HTMLElement>('[data-chart]')?.dataset.chart : undefined
  return id === undefined ? null : lines.symbolOf(id)
}

interface Props {
  symbols: Map<string, SymbolInfo>
  state: State
  /** The symbol whose draft the open form shows already, null without one. */
  form: string | null
}

/** Everything that waits for a confirmation, in words, and the keys for it. */
export function PlanBar({ symbols, state, form }: Props) {
  const plan = usePlan()
  const locked = useLocked(state)
  useCell(instant)

  useEffect(() => {
    const press = (e: KeyboardEvent) => {
      const symbol = focused()
      const latest = symbol && planner.latest(symbol)
      const busy = planner.snapshot().drag !== null || menu.value !== null || document.querySelector('dialog[open]') !== null
      const what = meaning(e, latest || null, { symbol, busy, now: performance.now() })
      if (!what || !latest) return
      e.preventDefault()
      latest[what]()
    }
    // Last in line, so that charts, drawings and menus come first.
    addEventListener('keydown', press)
    return () => removeEventListener('keydown', press)
  }, [])

  const digits = (symbol: string) => symbols.get(symbol)?.digits ?? 5
  const rows = [
    ...plan.changes.map((c) => ({ touched: c.touched, node: <ChangeRow key={c.ticket} c={c} digits={digits(c.item.symbol)} /> })),
    ...(plan.order.side && plan.order.symbol !== form ? [{ touched: plan.order.touched, node: <OrderRow key="order" o={plan.order} side={plan.order.side} locked={locked} /> }] : []),
  ].sort((a, b) => b.touched - a.touched)
  if (rows.length === 0 && plan.notices.length === 0) return null
  return (
    <section className="plan-bar" aria-label={t.plan.title}>
      {rows.map((r) => r.node)}
      {plan.notices.map((n) => (
        <div key={n.id} className="plan" role="alert">
          <p className="warn">{n.text}</p>
          <button className="icon" aria-label={t.dismiss} title={t.dismiss} onClick={() => planner.dismiss(n.id)}><Icon name="x" size={14} /></button>
        </div>
      ))}
    </section>
  )
}

interface Values { from: number | null; sl: number | null; tp: number | null }

/** What the stops mean in money, and what they meant before if that is something else. */
function Stops({ side, now, before, unitValue }: { side: Side; now: Values; before?: Values; unitValue: number | null }) {
  const account = planner.source.portfolio()
  if (!account) return null
  const amount = (v: Values, field: 'sl' | 'tp') => (v[field] === null ? null : estimate(side, v.from, v[field], unitValue, account.balance))
  const line = (field: 'sl' | 'tp') => {
    const e = amount(now, field)
    const old = before && amount(before, field)
    // Of a change only what is different.
    if (!e || (old && old.money === e.money && old.money !== null)) return null
    const text = e.money === null ? t.trade.notComputable : `${signed(e.money, account.currency)}${e.percent === null ? '' : ` (${percent(Math.abs(e.percent))})`}`
    const was = !before ? null : old ? (old.money === null ? null : signed(old.money, account.currency)) : field === 'sl' ? t.plan.unlimited : null
    const name = field === 'tp' ? t.trade.possibleProfit : (e.money ?? -1) < 0 ? t.trade.possibleLoss : t.trade.resultAtStop
    return <span>{name} {was === null ? text : t.plan.instead(text, was)}</span>
  }
  const r = ratio(side, now.from, now.sl, now.tp)
  return <p className="numbers">{line('sl')}{line('tp')}{r !== null && <span>{t.plan.ratio(price(r, 2))}</span>}</p>
}

interface ButtonsProps { busy: boolean; ready: boolean; side?: Side; confirm: string; onConfirm: () => void; onDiscard: () => void }

function Buttons({ busy, ready, side, confirm, onConfirm, onDiscard }: ButtonsProps) {
  // The keys only work in the chart, so the focus goes back there.
  const run = (what: () => void) => () => {
    what()
    chartElement()?.focus()
  }
  return (
    <div className="actions">
      <button className="quiet" disabled={busy} title={t.plan.discardHint} onClick={run(onDiscard)}>{t.plan.discard} <kbd>Esc</kbd></button>
      <button className={`primary ${side ?? ''}`} disabled={busy || !ready} title={t.plan.confirmHint} onKeyDown={onlyFresh} onClick={run(onConfirm)}>{busy ? t.trade.sending : <>{tag(confirm)} <kbd>Enter</kbd></>}</button>
    </div>
  )
}

function ChangeRow({ c, digits }: { c: ChangeDraft; digits: number }) {
  const { item, to } = c
  const problem = problemOf(planner.checkItem(item))
  const show = (value: number | null) => (value === null ? t.trade.none : price(value, digits))
  const unit = planner.source.contract(item.symbol)?.unitValue ?? null
  const values = (v: { price: number | null; sl: number | null; tp: number | null }): Values =>
    ({ sl: v.sl, tp: v.tp, from: isOrder(item) ? opens({ side: item.side, kind: item.kind, price: v.price, limit: item.stopLimitPrice }, null) : item.openPrice })
  const parts = [
    ...(isOrder(item) && to.price !== undefined ? [`${t.trade.price} ${t.plan.from(show(item.price), show(to.price))}`] : []),
    ...(['sl', 'tp'] as const).flatMap((f) => (to[f] === undefined ? [] : [to[f] === null ? t.plan.removes[f] : `${t.trade[f]} ${t.plan.from(show(item[f]), show(to[f]))}`])),
  ]
  return (
    <div className="plan">
      <div>
        <RealMoney />
        <strong>{item.symbol} · {parts.join(' · ')}</strong>
        <p>{t.trade[item.side]} {isOrder(item) && `${t.trade.kinds[item.kind]} `}{lots(item.volume)}</p>
        <Stops
          side={item.side} now={values(planner.valuesOf(item))} before={values({ price: isOrder(item) ? item.price : null, sl: item.sl, tp: item.tp })}
          unitValue={isOrder(item) ? unit && unit * item.volume : item.unitValue}
        />
        {to.sl === null && <p className="warn">{t.trade.removesStop}</p>}
        {!isOurs(item.comment) && <p className="warn">{t.trade.foreign(item.comment)}</p>}
        {problem && <p className="error">{t.plan.problems[problem]}</p>}
        {c.note && <p className="warn" role="alert">{c.note}</p>}
      </div>
      <Buttons busy={c.phase !== 'open'} ready={!problem && planner.isFree(c.ticket)} confirm={t.plan.confirm} onConfirm={() => void planner.confirm(c.ticket)} onDiscard={() => planner.discard(c.ticket)} />
    </div>
  )
}

function OrderRow({ o, side, locked }: { o: OrderDraft; side: Side; locked: string | null }) {
  const problem = problemOf(planner.checkOrder())
  const size = useCell(sizer)
  const v = planner.orderValues()
  const from = opens({ side, ...v }, planner.source.quote(o.symbol))
  const unit = planner.source.contract(o.symbol)?.unitValue ?? null
  const sane = (value: number | null) => (value !== null && value > 0 ? value : null)
  const noSize = size.on && size.sized && 'problem' in size.sized ? t.plan.noSize[size.sized.problem] : null
  return (
    <div className="plan">
      <div>
        <RealMoney />
        <strong>{o.symbol} · {t.trade[side]} {t.trade.kinds[v.kind]} {v.volume ? lots(v.volume) : '–'}{sane(v.price) !== null && ` · ${price(v.price!, o.digits)}`}</strong>
        <Stops side={side} now={{ from, sl: sane(v.sl), tp: sane(v.tp) }} unitValue={unit && v.volume ? unit * v.volume : null} />
        {o.care && <p className="hint">{t.templates.after(careText(o.care))}</p>}
        <NewsWarning symbol={o.symbol} />
        {v.sl === null && <p className="warn">{t.trade.noStop}</p>}
        {locked && <p className="warn">{locked}</p>}
        {noSize ? <p className="warn">{noSize}</p> : problem && <p className="error">{t.plan.problems[problem]}</p>}
        {o.note && <p className="warn" role="alert">{o.note}</p>}
      </div>
      <Buttons busy={o.phase !== 'open'} ready={!problem && locked === null} side={side} confirm={(v.kind === 'market' ? t.trade.confirm : t.trade.placeOrder)[side]} onConfirm={() => void planner.sendOrder()} onDiscard={() => planner.discardOrder()} />
    </div>
  )
}

/** Opens with a right click in a chart, or with the "+" at its price axis. */
export function ChartMenu({ state, tools, onAlarm }: { state: State; tools: Tools; onAlarm: ((symbol: string, price: number, digits: number) => void) | null }) {
  const place = useCell(menu)
  const locked = useLocked(state)
  const box = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!place) return
    box.current?.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus()
    const away = (e: PointerEvent) => !box.current?.contains(e.target as Node) && menu.set(null)
    addEventListener('pointerdown', away, true)
    return () => removeEventListener('pointerdown', away, true)
  }, [place])
  if (!place) return null
  const { symbol, digits } = place
  const quote = planner.source.quote(symbol)
  const at = price(place.price, digits)
  const run = (what: () => void) => () => {
    menu.set(null)
    what()
    chartElement()?.focus()
  }
  const line = () => tools.store.commit(symbol, [...tools.store.of(symbol), {
    id: crypto.randomUUID(), kind: 'horizontal', points: [{ time: place.time, price: place.price }], text: '', locked: false, ...tools.styleOf('horizontal'),
  }])
  const orders = quote ? (['buy', 'sell'] as const).map((side): [Side, OrderKind] => [side, kindAt(side, place.price, quote)]) : []
  return (
    <div
      ref={box} className="chart-menu" role="menu" aria-label={t.plan.menu}
      style={{ left: Math.max(4, Math.min(place.x, innerWidth - 278)), top: Math.max(4, Math.min(place.y, innerHeight - 242)) }}
      onContextMenu={(e) => e.preventDefault()}
      onKeyDown={(e) => {
        const all = [...box.current!.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')]
        const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0
        if (e.key === 'Escape') run(() => {})()
        else if (step) all[(all.indexOf(document.activeElement as HTMLButtonElement) + step + all.length) % all.length]?.focus()
        else return
        e.preventDefault()
      }}
    >
      <p>{t.plan.here(at)}</p>
      {orders.map(([side, kind]) => (
        <button key={side} role="menuitem" className={side} disabled={locked !== null} title={locked ?? undefined} onClick={run(() => void openDraft(planner, { symbol, digits, side, kind, price: place.price }))}>
          {t.trade[side]} {t.trade.kinds[kind]}<span>{at}</span>
        </button>
      ))}
      {orders.length > 0 && <hr />}
      {onAlarm && <button role="menuitem" onClick={run(() => onAlarm(symbol, place.price, digits))}>{t.alarms.here}<span>{at}</span></button>}
      <button role="menuitem" onClick={run(line)}>{t.plan.line}</button>
      <hr />
      <button role="menuitem" onClick={run(place.reset)}>{t.plan.reset}</button>
    </div>
  )
}
