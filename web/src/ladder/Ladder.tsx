import { type KeyboardEvent, type MouseEvent, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { State, SymbolInfo } from '../api'
import type { AnalysisStore } from '../analysis/store'
import { Asking, useStudy } from '../analysis/study'
import type { Analysis } from '../analysis/types'
import { NewsWarning } from '../calendar'
import type { Timeframe } from '../core/feed'
import type { Side } from '../core/trade'
import { byRow } from '../depth/book'
import { useBook } from '../depth/use'
import { sizeText, w as depthWords } from '../depth/words'
import { type DeskStore, useDesk } from '../desk'
import { lots, money, price, signed } from '../format'
import { Icon } from '../icons'
import { pick } from '../lang'
import { now, useCell } from '../live'
import { venue } from '../practice/venue'
import { notCompared, OrderCheck } from '../rules'
import { t } from '../strings'
import { profit } from '../trading/account'
import { asking, planner } from '../trading/ask'
import { caring } from '../trading/Care'
import { NumberField, parse, shown } from '../trading/common'
import { chooseLots, lotsAfter, openDraft, waitsElsewhere } from '../trading/draft'
import { sizer } from '../trading/follow'
import { RealMoney } from '../trading/Money'
import { inPips, pipOf } from '../trading/pips'
import { estimate, isVolume, opens, toTick } from '../trading/rules'
import { SendOrder, useOrder } from '../trading/SendOrder'
import { follow, marginOf, type Mine, mineOf, ofSymbol, priceOf, rowOf, rowsAround, type Stops, stepOf, stopsAt, ticksAt } from './ladder'
import { w } from './words'

const lotSizes = [0.1, 0.5, 1, 2]
const rowHeight = 22
/** As many as in the design. While the depth is unknown, the note about it takes the place of some. */
const mostRows = 23

interface Props {
  desk: DeskStore
  /** null in a replay: what is known now must not show there. */
  analysis: AnalysisStore | null
  info: SymbolInfo
  timeframe: Timeframe
  state: State
  /** Whether the column is on screen. */
  open: boolean
  onSize: (byRisk: boolean, percent: number | null) => void
}

/** Where stop loss and take profit of the current setup are, as distances. */
function useSetup(store: AnalysisStore | null, symbol: string, timeframe: Timeframe): Stops | null {
  const [a, setAnalysis] = useState<Analysis | null>(null)
  useEffect(() => {
    setAnalysis(null)
    return store?.watch(symbol, timeframe, (answer) => answer && setAnalysis(answer)).end
  }, [store, symbol, timeframe])
  const plan = a?.symbol === symbol ? a.setup.plan : null
  return plan && { sl: Math.abs(plan.entry - plan.stop), tp: Math.abs(plan.target - plan.entry) }
}

export function Ladder(props: Props) {
  return <Asking value={props.analysis}>{props.open && <Rungs {...props} />}</Asking>
}

/** Prices to click on. A click only opens a draft, which its own window sends after a confirmation. */
function Rungs({ desk, analysis, info, timeframe, state, onSize }: Props) {
  const { name: symbol, digits } = info
  const { planning } = useDesk(desk)
  const quote = useCell(venue.quote(symbol))
  const account = useCell(venue.portfolio)
  useCell(now)
  const order = useOrder(symbol, state)
  const { contract, locked, busy } = order
  const setup = useSetup(analysis, symbol, timeframe)
  const own = planning.stops[symbol]
  const stops: Stops = own ?? setup ?? { sl: null, tp: null }
  const source = own ? 'own' : setup ? 'setup' : 'none'
  const [editing, setEditing] = useState(false)
  const ticks = useStudy<'tickProfile'>(analysis ? { tool: 'tickProfile', symbol } : null)

  // The book is that of now, so a replay has none.
  const depth = useBook(analysis ? symbol : null)

  const step = stepOf(contract?.tickSize ?? null, digits)
  const at = quote && quote.bid > 0 && quote.ask > 0 ? rowOf((quote.bid + quote.ask) / 2, step) : null
  const place = useRef<HTMLDivElement>(null)
  const [count, setCount] = useState(mostRows)
  // null: follows the price. Else where the user scrolled to.
  const [held, setHeld] = useState<number | null>(null)
  const middle = useRef<{ step: number; row: number } | null>(null)
  if (at !== null) middle.current = { step, row: held ?? follow(middle.current?.step === step ? middle.current.row : null, at, count) }
  const rows = middle.current ? rowsAround(middle.current.row, count) : []

  useLayoutEffect(() => {
    const box = place.current!
    const measure = () => setCount(Math.min(mostRows, Math.max(5, Math.floor(box.clientHeight / rowHeight) - ((Math.floor(box.clientHeight / rowHeight) + 1) % 2))))
    const observer = new ResizeObserver(measure)
    observer.observe(box)
    // React listens passively, and the column must not scroll along.
    const wheel = (e: WheelEvent) => {
      if (!middle.current || e.ctrlKey || e.deltaY === 0) return
      e.preventDefault()
      setHeld(middle.current.row - Math.sign(e.deltaY) * 3)
    }
    box.addEventListener('wheel', wheel, { passive: false })
    return () => {
      observer.disconnect()
      box.removeEventListener('wheel', wheel)
    }
  }, [])

  const sizes = { buy: byRow(depth.book?.bids ?? [], step), sell: byRow(depth.book?.asks ?? [], step) }
  const largest = Math.max(...rows.flatMap((row) => [sizes.buy.get(row) ?? 0, sizes.sell.get(row) ?? 0]), 0)

  const text = order.draft.text.volume
  const volume = parse(text)
  const setLots = (value: string) => chooseLots(planner, sizer, symbol, digits, value, onSize)

  const [from, setFrom] = useState(260)
  const prepare = (side: Side, kind: 'limit' | 'stop', row: number, y: number) => {
    if (locked) return planner.notice(locked)
    if (busy || waitsElsewhere(planner, symbol)) return
    const at = priceOf(row, step, digits)
    const fit = (value: number | null) => (value === null ? '' : shown(toTick(value, contract?.tickSize ?? null, digits)))
    const { sl, tp } = planning.attach ? stopsAt(side, at, stops) : { sl: null, tp: null }
    // Nothing of an earlier click stays, only the lots.
    const next = lotsAfter(planner, symbol)
    setLots(next)
    if (!openDraft(planner, { symbol, digits, side, kind, price: at })) return
    planner.editOrder(symbol, digits, { care: null, text: { volume: next, sl: fit(sl), tp: fit(tp) } })
    setFrom(y)
  }
  const cell = (side: Side, row: number) => {
    const chosen = order.side === side && order.values.price !== null && rowOf(order.values.price, step) === row
    const press = (kind: 'limit' | 'stop') => (e: MouseEvent<HTMLElement>) => {
      e.preventDefault()
      prepare(side, kind, row, e.currentTarget.getBoundingClientRect().top)
    }
    const size = sizes[side].get(row) ?? 0
    const here = price(priceOf(row, step, digits), digits)
    return <button type="button" className={chosen ? 'chosen' : ''} data-side={side} tabIndex={row === at ? 0 : -1} disabled={!quote} aria-label={size > 0 ? `${w.prepare[side](here)}, ${depthWords.size(sizeText(size))}` : w.prepare[side](here)} onClick={press('limit')} onContextMenu={press('stop')}>{size > 0 && <><i style={{ width: `${(100 * size) / largest}%` }} /><span>{sizeText(size)}</span></>}</button>
  }
  const move = (e: KeyboardEvent<HTMLElement>) => {
    const from = (e.target as Element).closest<HTMLElement>('[data-side]')
    const line = from?.closest('li')
    const to = !line ? null
      : e.key === 'ArrowUp' ? line.previousElementSibling?.querySelector<HTMLElement>(`[data-side=${from!.dataset.side}]`)
        : e.key === 'ArrowDown' ? line.nextElementSibling?.querySelector<HTMLElement>(`[data-side=${from!.dataset.side}]`)
          : e.key === 'ArrowLeft' || e.key === 'ArrowRight' ? line.querySelector<HTMLElement>(`[data-side=${e.key === 'ArrowLeft' ? 'buy' : 'sell'}]`) : null
    if (!to) return
    e.preventDefault()
    to.focus()
  }

  // An own line goes the same way as in the chart: a draft that asks, or at once if the user wants that.
  const dragged = useRef<(Mine & { row: number }) | null>(null)
  const [over, setOver] = useState<number | null>(null)
  const drop = (row: number) => {
    const mine = dragged.current
    dragged.current = null
    setOver(null)
    // A price between two rows stays as it is when it is let go where it was.
    if (!mine || mine.row === row) return
    const field = mine.what === 'sl' || mine.what === 'tp' ? mine.what : 'price'
    void planner.drop(mine.ticket, field, { [field]: toTick(priceOf(row, step, digits), contract?.tickSize ?? null, digits) })
  }

  const { positions, orders } = ofSymbol(account, symbol)
  const mine = mineOf([...positions, ...orders], step, (x) => planner.valuesOf(x))
  const editable = planner.source.open()
  const pip = pipOf(symbol, digits)
  const unit = pip.pips ? pick('Pips', 'pips') : pick('Punkte', 'points')
  const far = (x: number | null) => (x === null ? '–' : inPips(x, symbol, digits))
  const earned = positions.reduce<number | null>((sum, p) => {
    const value = profit(p, quote?.bid ?? 0, quote?.ask ?? 0)
    return sum === null || value === null ? null : sum + value
  }, 0)
  const first = positions[0]

  return (
    <div className="ladder">
      <section>
        <div className="lots">
          <label className="unit"><input inputMode="decimal" autoComplete="off" aria-label={t.trade.volume} value={text} disabled={busy} aria-invalid={contract !== null && !order.volumeOk} onChange={(e) => setLots(e.target.value)} /><span>{w.lots}</span></label>
          {lotSizes.map((x) => <button key={x} type="button" aria-pressed={volume === x} disabled={busy || (contract !== null && !isVolume(contract, x))} onClick={() => setLots(lots(x))}>{lots(x)}</button>)}
        </div>
        <div className="attach">
          <label><input type="checkbox" checked={planning.attach} onChange={(e) => desk.prefer({ attach: e.target.checked })} />{w.attach}</label>
          <button type="button" aria-expanded={editing} title={w.stopsHint[source]} onClick={() => setEditing(!editing)}>{source === 'none' ? w.setStops : `${far(stops.sl)} / ${far(stops.tp)} ${unit}`}</button>
        </div>
        {editing && <Distances key={symbol} stops={stops} pip={pip.size} unit={unit} onChange={(next) => {
          const { [symbol]: _, ...rest } = planning.stops
          desk.prefer({ stops: next.sl === null && next.tp === null ? rest : { ...rest, [symbol]: next } })
        }} />}
      </section>
      {analysis && depth.state !== 'live' && <p className="depth" title={depthWords.states[depth.state].more}><Icon name="ban" size={16} />{depthWords.states[depth.state].says} {depthWords.columnsEmpty}</p>}
      <div className="names" aria-hidden><span>{w.mine}</span><span>{t.trade.buy}</span><span>{w.price}</span><span>{t.trade.sell}</span><span>{w.ticks}</span></div>
      <div ref={place} className="place" onKeyDown={move}>
        {rows.length === 0 ? <p className="hint">{w.noPrice}</p> : (
          <ul>
            {rows.map((row) => {
              const [here, ...more] = mine.get(row) ?? []
              const share = ticks.kind === 'ready' ? ticksAt(ticks.value.profile, row, step) : 0
              return (
                <li key={row} className={`${row === at ? 'now' : ''} ${over === row ? 'over' : ''}`} onDragOver={(e) => { if (dragged.current) { e.preventDefault(); setOver(row) } }} onDrop={(e) => { e.preventDefault(); drop(row) }}>
                  <span>{here && <i className={`mine ${here.what}`} draggable={planner.isFree(here.ticket)} onDragStart={(e) => { e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', here.ticket); dragged.current = { ...here, row } }} onDragEnd={() => { dragged.current = null; setOver(null) }} title={[here, ...more].map((x) => `${w.short[x.what]} ${lots(x.volume)}`).join(', ')}>{w.short[here.what]} {lots(here.volume)}{more.length > 0 && ' +'}</i>}</span>
                  {cell('buy', row)}
                  <b>{price(priceOf(row, step, digits), digits)}</b>
                  {cell('sell', row)}
                  <span>{share > 0 && <i className="ticks" style={{ width: Math.max(2, share * 50) }} />}</span>
                </li>
              )
            })}
          </ul>
        )}
      </div>
      <section className="sum">
        <p>
          <span>{!first ? w.noPosition : positions.length > 1 ? w.positions(positions.length) : w.opened[first.side](lots(first.volume), price(first.openPrice, digits))}</span>
          <b className={!first || !earned ? '' : earned > 0 ? 'up' : 'down'}>{account && earned !== null ? (first ? signed(earned, account.currency) : money(0, account.currency)) : '–'}</b>
        </p>
        <div>
          <button type="button" className="second" disabled={!editable || orders.length === 0} onClick={() => (orders.length === 1 ? asking.set({ what: 'cancel', item: orders[0]! }) : caring.set({ symbol, what: 'orders' }))}>{w.deleteOrders(orders.length)}</button>
          {first && <button type="button" className="second" disabled={!editable} onClick={() => (positions.length === 1 ? asking.set({ what: 'close', item: first }) : caring.set({ symbol, what: 'positions' }))}>{w.close(positions.length)}</button>}
          <button type="button" className="second center" aria-label={w.center} title={w.center} onClick={() => { middle.current = null; setHeld(null) }}><Icon name="align-center-vertical" size={14} /></button>
        </div>
      </section>
      <p className="card-note plain"><Icon name="info" size={14} />{w.note}{depth.book && ` ${depthWords.onlyBroker}`}</p>
      {order.side && <Ticket key={`${order.side} ${order.draft.kind} ${order.draft.text.price}`} order={order} info={info} from={from} onLots={(value) => setLots(shown(value))} />}
    </div>
  )
}

/** Typed as pips or points. Both empty means those of the setup again. */
function Distances({ stops, pip, unit, onChange }: { stops: Stops; pip: number; unit: string; onChange: (stops: Stops) => void }) {
  const show = (x: number | null) => shown(x === null ? null : Number((x / pip).toFixed(1)))
  const [text, setText] = useState({ sl: show(stops.sl), tp: show(stops.tp) })
  const read = (s: string) => {
    const n = parse(s)
    return n !== null && n > 0 ? n * pip : null
  }
  const field = (name: 'sl' | 'tp', label: string) => (
    <NumberField label={w.distance(label, unit)} value={text[name]} invalid={text[name].trim() !== '' && read(text[name]) === null} placeholder={t.trade.none} onChange={(value) => {
      const next = { ...text, [name]: value }
      setText(next)
      onChange({ sl: read(next.sl), tp: read(next.tp) })
    }} />
  )
  return <div className="fields">{field('sl', t.trade.sl)}{field('tp', t.trade.tp)}</div>
}

/** The draft beside the row that it began in, with the button that sends it. */
function Ticket({ order, info, from, onLots }: { order: ReturnType<typeof useOrder>; info: SymbolInfo; from: number; onLots: (volume: number) => void }) {
  const { draft, values, contract, check, busy, volumeOk, problem, locked, refused } = order
  const box = useRef<HTMLElement>(null)
  const [top, setTop] = useState(from)
  useLayoutEffect(() => {
    // Beside its row, and always as a whole on the screen.
    setTop(Math.max(52, Math.min(from - 95, innerHeight - box.current!.offsetHeight - 40)))
  }, [from, check, problem, locked, refused])
  useEffect(() => box.current?.focus(), [])
  const side = draft.side!
  const { digits } = info
  const account = venue.portfolio.value
  const name = `${t.trade[side]} ${t.trade.kinds[draft.kind]}`
  const begin = opens({ side, ...values }, planner.source.quote(info.name))
  const show = (x: number | null) => (x === null ? t.trade.none : price(x, digits))
  const loss = values.sl === null || !account ? null : estimate(side, begin, values.sl, contract?.unitValue == null || !values.volume ? null : contract.unitValue * values.volume, account.balance).money
  const margin = marginOf(begin, values.volume, contract)
  const line = (label: string, value: ReactNode, title?: string) => <div title={title}><dt>{label}</dt><dd>{value}</dd></div>
  const drop = () => planner.discardOrder()
  // "Within your limits" would promise too much without a stop loss.
  const told = check !== null && (check.verdict.problems.length > 0 || notCompared(check.known.profile, check.order))
  return (
    <section ref={box} className="ticket" role="dialog" aria-label={name} tabIndex={-1} style={{ top }} onKeyDown={(e) => {
      if (e.key !== 'Escape') return
      e.stopPropagation()
      drop()
    }}>
      <header><h2>{values.price === null ? name : w.at(name, price(values.price, digits))}</h2><button type="button" className="icon" disabled={busy} aria-label={t.closeDialog} title={t.closeDialog} onClick={drop}><Icon name="x" size={16} /></button></header>
      <RealMoney />
      <dl>
        {line(w.size, volumeOk ? `${lots(values.volume!)} ${w.lots}` : '–')}
        {line(t.trade.sl, show(values.sl))}
        {line(t.trade.tp, show(values.tp))}
        {values.sl !== null && account && line(t.trade.possibleLoss, loss === null ? t.trade.notComputable : signed(loss, account.currency))}
        {margin !== null && account && line(w.margin, w.marginOf(money(margin, account.currency)), w.marginHint)}
      </dl>
      {values.sl === null && <p className="warn">{t.trade.noStop}</p>}
      <NewsWarning symbol={info.name} />
      {check && !told && <p className="within"><Icon name="shield-check" size={15} />{w.within}</p>}
      {check && told && <OrderCheck {...check} />}
      <div className="send">
        <button type="button" className="quiet" disabled={busy} onClick={drop}>{t.cancel}</button>
        <div><SendOrder order={order} label={w.send(name)} onLots={onLots} /></div>
      </div>
    </section>
  )
}
