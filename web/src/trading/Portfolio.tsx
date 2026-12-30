import { useState } from 'react'
import type { State, SymbolInfo } from '../api'
import { earns, trade, type Checking, type OrderResult, type PendingOrder, type Portfolio as Account, type Position } from '../core/trade'
import { lots, money, price, signed } from '../format'
import { Icon } from '../icons'
import { now, useCell } from '../live'
import { venue } from '../practice/venue'
import { t } from '../strings'
import { isPart, openProfit, profit, shareOf } from './account'
import { BreakEven, CareButton, CareDialogs, caring, LostPlans } from './Care'
import { asking, type Ask, planner } from './ask'
import { usePlan } from './PlanBar'
import { distance } from './pips'
import { isOurs } from './rules'
import { describe, NumberField, parse, Rows, shown, TradeDialog, useSend } from './common'

interface Props {
  page: 'positions' | 'orders'
  symbols: Map<string, SymbolInfo>
  state: State
  onSelect: (symbol: string) => void
}

/** The table of the positions or of the orders. */
export function Portfolio({ page: tab, symbols, state, onSelect }: Props) {
  const account = useCell(venue.portfolio)
  if (!account) return <p className="hint">{t.trade.loading}</p>
  const digits = (symbol: string) => symbols.get(symbol)?.digits ?? 5
  const editable = state.phase === 'online' && !account.blocked && !account.problem
  const list = tab === 'positions' ? [...account.positions, ...account.checking] : account.orders
  return (
    <div className="table">
      {tab === 'positions' && <LostPlans account={account} />}
      {list.length === 0 ? (
        <p className="hint">{account.problem ? t.trade.notReadable : tab === 'positions' ? t.trade.noPositions : t.trade.noOrders}</p>
      ) : (
        <table>
          <thead>
            <tr>
              <th>{t.symbol}</th>
              <th>{t.trade.direction}</th>
              <th>{t.trade.volume}</th>
              <th>{tab === 'positions' ? t.trade.openPrice : t.trade.price}</th>
              <th>{t.trade.current}</th>
              <th>{t.trade.sl}</th>
              <th>{t.trade.tp}</th>
              {tab === 'positions' && <th>{t.trade.profit}</th>}
              <th className="comment">{t.trade.comment}</th>
              <th className="actions">{tab === 'positions' && account.positions.length > 0 && <button disabled={!editable} onClick={() => caring.set('closeAll')}>{t.care.closeAllShort}</button>}</th>
            </tr>
          </thead>
          <tbody>
            {tab === 'positions' && account.checking.map((c) => <CheckingRow key={c.ticket} c={c} digits={digits(c.symbol)} onSelect={onSelect} />)}
            {tab === 'positions'
              ? account.positions.map((p) => (
                  <PositionRow key={p.ticket} p={p} account={account} digits={digits(p.symbol)} editable={editable} onSelect={onSelect} onOpen={(ask) => asking.set(ask)} />
                ))
              : account.orders.map((o) => (
                  <OrderRow key={o.ticket} o={o} accountId={account.accountId} digits={digits(o.symbol)} editable={editable} onSelect={onSelect} onOpen={(ask) => asking.set(ask)} />
                ))}
          </tbody>
        </table>
      )}
    </div>
  )
}

/** The dialog that a table or a line in a chart asked for. */
export function AskedDialog({ symbols }: { symbols: Map<string, SymbolInfo> }) {
  const account = useCell(venue.portfolio)
  const open = useCell(asking)
  if (!account) return null
  const digits = (symbol: string) => symbols.get(symbol)?.digits ?? 5
  return open ? <Dialog key={open.item.ticket} open={open} account={account} digits={digits(open.item.symbol)} /> : <CareDialogs account={account} digits={digits} />
}

/** The outcome of the latest order, also if it was cleared up later. */
export function Latest({ symbols }: { symbols: Map<string, SymbolInfo> }) {
  const result = useCell(venue.result)
  const account = useCell(venue.portfolio)
  if (!result) return <span className="latest" />
  const symbol = account && [...account.positions, ...account.orders].find((x) => x.ticket === result.ticket)?.symbol
  const text = `${result.ticket ? `#${result.ticket}: ` : ''}${describe(result, symbols.get(symbol ?? '')?.digits ?? 5)}`
  return (
    <span className={`latest ${result.status}`} role="status">
      <span title={text}>{text}</span>
      <button className="icon" aria-label={t.dismiss} title={t.dismiss} onClick={() => venue.result.set(null)}><Icon name="x" size={14} /></button>
    </span>
  )
}

/** What all open positions earn right now. null: not known for certain. */
export function useSum(account: Account | null): number | null {
  // Prices change all the time, once per second is enough for sums.
  useCell(now)
  return openProfit(account)
}

/** What the server reported as executed. Nothing can be done with it yet. */
function CheckingRow({ c, digits, onSelect }: { c: Checking; digits: number; onSelect: (symbol: string) => void }) {
  const at = (value: number | null) => (value === null ? '–' : price(value, digits))
  return (
    <tr className="checking">
      <td><button className="name" onClick={() => onSelect(c.symbol)}>{c.symbol}</button></td>
      <td className={c.side}>{t.trade[c.side]}</td>
      <td>{lots(c.filled)}</td>
      <td>{at(c.filledPrice)}</td>
      <td>–</td>
      <td>{at(c.sl)}</td>
      <td>{at(c.tp)}</td>
      <td>–</td>
      <td className="comment" />
      <td className="actions"><em title={t.trade.checkingHint}>{t.trade.checking}</em></td>
    </tr>
  )
}

interface RowProps {
  digits: number
  editable: boolean
  onSelect: (symbol: string) => void
  onOpen: (ask: Ask) => void
}

function PositionRow({ p, account, digits, editable, onSelect, onOpen }: RowProps & { p: Position; account: Account }) {
  const quote = useCell(venue.quote(p.symbol))
  const at = useCell(now)
  const stale = quote === null || !venue.isFresh(quote, at)
  const value = profit(p, quote?.bid ?? 0, quote?.ask ?? 0)
  const current = p.side === 'buy' ? quote?.bid : quote?.ask
  const stop = (x: number | null, unknown: boolean) => (unknown ? <em title={t.trade.unknownHint}>{t.trade.unknownStop}</em> : x === null ? '–' : `${price(x, digits)} · ${distance(x - p.openPrice, p.symbol, digits)}`)
  return (
    <tr>
      <td><button className="name" onClick={() => onSelect(p.symbol)}>{p.symbol}</button></td>
      <td className={p.side}>{t.trade[p.side]}</td>
      <td>{lots(p.volume)}</td>
      <td>{price(p.openPrice, digits)}</td>
      <td className={stale ? 'old' : ''}>{current ? price(current, digits) : '–'}</td>
      <td>{stop(p.sl, p.unknown.sl)}</td>
      <td>{stop(p.tp, p.unknown.tp)}</td>
      <td className={`${stale ? 'old ' : ''}${value === null || value === 0 ? '' : value > 0 ? 'up' : 'down'}`}>{value === null ? '–' : signed(value, account.currency)}</td>
      <td className="comment" title={noteOf(p)}>{noteOf(p)}</td>
      <td className="actions">
        <BreakEven p={p} digits={digits} editable={editable} />
        <CareButton ticket={p.ticket} accountId={account.accountId} editable={editable} />
        <button className="second" disabled={!editable} onClick={() => onOpen({ what: 'modify', item: p })}>{t.trade.modify}</button>
        <button className="second" disabled={!editable} aria-label={t.trade.closePosition} onClick={() => onOpen({ what: 'close', item: p })}>{t.trade.close}</button>
      </td>
    </tr>
  )
}

/** A practice account has no comments of a broker, only its own numbers. */
const noteOf = (x: { ticket: string; comment: string | null }) => (venue.mode.value === 'broker' ? x.comment ?? '' : x.ticket)

function OrderRow({ o, accountId, digits, editable, onSelect, onOpen }: RowProps & { o: PendingOrder; accountId: string }) {
  const quote = useCell(venue.quote(o.symbol))
  const at = useCell(now)
  const stale = quote === null || !venue.isFresh(quote, at)
  const current = o.side === 'buy' ? quote?.ask : quote?.bid
  const stop = (x: number | null, unknown: boolean) => (unknown ? <em title={t.trade.unknownHint}>{t.trade.unknownStop}</em> : x === null ? '–' : price(x, digits))
  return (
    <tr>
      <td><button className="name" onClick={() => onSelect(o.symbol)}>{o.symbol}</button></td>
      <td className={o.side}>{t.trade[o.side]} {t.trade.kinds[o.kind]}</td>
      <td>{lots(o.volume)}</td>
      <td>{price(o.price, digits)}{o.stopLimitPrice !== null && ` / ${price(o.stopLimitPrice, digits)}`}</td>
      <td className={stale ? 'old' : ''}>{current ? price(current, digits) : '–'}</td>
      <td>{stop(o.sl, o.unknown.sl)}</td>
      <td>{stop(o.tp, o.unknown.tp)}</td>
      <td className="comment" title={noteOf(o)}>{noteOf(o)}</td>
      <td className="actions">
        <CareButton ticket={o.ticket} accountId={accountId} editable={editable} />
        <button className="second" disabled={!editable} onClick={() => onOpen({ what: 'modify', item: o })}>{t.trade.modify}</button>
        <button className="second" disabled={!editable} aria-label={t.trade.cancelOrder} onClick={() => onOpen({ what: 'cancel', item: o })}>{t.trade.delete}</button>
      </td>
    </tr>
  )
}

interface ItemDialog {
  account: Account
  digits: number
  /** Nothing can be sent right now. */
  locked: boolean
  onClose: (result: OrderResult | null) => void
}

function Dialog({ open, account, digits }: { open: Ask; account: Account; digits: number }) {
  const own = {
    account, digits,
    onClose: (result: OrderResult | null) => {
      asking.set(null)
      open.done?.(result)
    },
  }
  // The core refuses too, but nobody should have to try.
  usePlan()
  const props = { ...own, locked: !planner.source.open() }
  if (open.what === 'close') return <CloseDialog p={open.item} {...props} />
  if (open.what === 'cancel') return <CancelDialog o={open.item} {...props} />
  return <ModifyDialog item={open.item} start={open.start} {...props} />
}

/** Why the button is off although the rest is fine. */
const Locked = ({ account, locked }: { account: Account; locked: boolean }) => (locked ? <p className="warn">{account.problem ? t.trade.problem : t.trade.offline}</p> : null)

function Foreign({ item }: { item: Position | PendingOrder }) {
  return isOurs(item.comment) ? null : <p className="warn">{t.trade.foreign(item.comment)}</p>
}

const shares = [25, 50, 75, 100]

function CloseDialog({ p, account, digits, locked, onClose }: ItemDialog & { p: Position }) {
  const [accountId] = useState(account.accountId)
  const [text, setText] = useState(shown(p.volume))
  const quote = useCell(venue.quote(p.symbol))
  const contract = planner.source.contract(p.symbol)
  const volume = parse(text)
  const ok = volume !== null && isPart(volume, p.volume, contract)
  const all = volume === p.volume
  const sending = useSend(() => trade.close(accountId, p.ticket, all ? null : volume), onClose)
  const current = (p.side === 'buy' ? quote?.bid : quote?.ask) || null
  const value = profit(p, quote?.bid ?? 0, quote?.ask ?? 0)
  const part = value === null || !ok ? null : (value * volume) / p.volume
  const stop = p.unknown.sl ? t.trade.stopUnknown : p.sl === null ? t.trade.noStopThere : t.trade.stopStays
  return (
    <TradeDialog title={t.trade.closeTitle(p.symbol)} confirm={ok && !all ? t.trade.closePart(lots(volume)) : t.trade.closePosition} disabled={!ok || locked} digits={digits} sending={sending} onClose={onClose}>
      <Rows
        rows={[
          [t.trade.ticket, p.ticket],
          [t.trade[p.side], t.trade.opened(lots(p.volume), price(p.openPrice, digits))],
          [t.trade.currentPrice, current ? price(current, digits) : '–'],
        ]}
      />
      <div className="share">
        <h2>{t.trade.howMuch}</h2>
        <div className="segments" role="group" aria-label={t.trade.howMuch}>
          {shares.map((s) => {
            const lots = shareOf(p.volume, s, contract)
            return (
              <button key={s} type="button" aria-pressed={lots !== null && lots === volume} disabled={lots === null} title={lots === null ? t.trade.shareImpossible : undefined} onClick={() => setText(shown(lots))}>
                {s === 100 ? t.trade.all : t.trade.share(s)}
              </button>
            )
          })}
        </div>
        <label className="unit"><input inputMode="decimal" autoComplete="off" aria-label={t.trade.closeVolume} value={text} aria-invalid={!ok} onChange={(e) => setText(e.target.value)} /><span>{t.trade.volume}</span></label>
      </div>
      {!ok && <p className="warn">{t.trade.partImpossible}</p>}
      <Rows
        rows={[
          [t.trade.profitNow, part === null ? '–' : <b className={part > 0 ? 'up' : part < 0 ? 'down' : ''}>{signed(part, account.currency)}</b>],
          [t.trade.stays, !ok ? '–' : all ? t.trade.nothing : t.trade.rest(lots(Number((p.volume - volume).toFixed(8))), stop)],
        ]}
      />
      <Foreign item={p} />
      <Locked account={account} locked={locked} />
    </TradeDialog>
  )
}

function CancelDialog({ o, account, digits, locked, onClose }: ItemDialog & { o: PendingOrder }) {
  const [accountId] = useState(account.accountId)
  const sending = useSend(() => trade.cancel(accountId, o.ticket), onClose)
  return (
    <TradeDialog title={t.trade.cancelTitle(o.symbol)} confirm={t.trade.cancelOrder} disabled={locked} digits={digits} sending={sending} onClose={onClose}>
      <Rows
        rows={[
          [t.trade.ticket, o.ticket],
          [t.trade.direction, `${t.trade[o.side]} ${t.trade.kinds[o.kind]} ${lots(o.volume)}`],
          [t.trade.price, price(o.price, digits)],
        ]}
      />
      <Foreign item={o} />
      <Locked account={account} locked={locked} />
    </TradeDialog>
  )
}

function ModifyDialog({ item, start, account, digits, locked, onClose }: ItemDialog & { item: Position | PendingOrder; start?: Extract<Ask, { what: 'modify' }>['start'] }) {
  const [accountId] = useState(account.accountId)
  const order = 'kind' in item ? item : null
  const position = 'kind' in item ? null : item
  const [text, setText] = useState(() => {
    const at = { price: order?.price ?? null, sl: item.sl, tp: item.tp, ...start }
    return { price: shown(at.price), sl: shown(at.sl), tp: shown(at.tp) }
  })
  // What the server does not tell is only removed when the user says so.
  const [none, setNone] = useState({ sl: false, tp: false })
  const values = { price: parse(text.price, digits), sl: parse(text.sl, digits), tp: parse(text.tp, digits) }
  const bad = (value: number | null) => value !== null && !(value > 0)
  const { unknown } = item
  const open = (['sl', 'tp'] as const).some((k) => unknown[k] && (values[k] === null) !== none[k])
  const same = !unknown.sl && !unknown.tp && values.sl === item.sl && values.tp === item.tp && (!order || values.price === order.price)
  const invalid = Object.values(values).some(bad) || (order !== null && values.price === null)
  const sending = useSend(
    () => trade.modify(accountId, item, { price: order && values.price !== order.price ? values.price : null, sl: values.sl, tp: values.tp }),
    onClose,
  )
  const loss = position && values.sl !== null && !bad(values.sl) ? earns(position.side, position.openPrice, values.sl, position.unitValue) : null
  const set = (name: keyof typeof text) => (value: string) => setText((before) => ({ ...before, [name]: value }))
  return (
    <TradeDialog title={t.trade.modifyTitle(item.symbol)} confirm={t.trade.save} disabled={same || invalid || open || locked} digits={digits} sending={sending} onClose={onClose}>
      <Rows
        rows={[
          [t.trade.ticket, item.ticket],
          [t.trade.direction, `${t.trade[item.side]} ${order ? `${t.trade.kinds[order.kind]} ` : ''}${lots(item.volume)}`],
          ...(position ? [[t.trade.openPrice, price(position.openPrice, digits)] as [string, string]] : []),
          ...(loss !== null ? [[t.trade.resultAtStop, `≈ ${money(loss, account.currency)}`] as [string, string]] : []),
        ]}
      />
      <div className="fields">
        {order && <NumberField label={order.kind === 'stopLimit' ? t.trade.trigger : t.trade.price} value={text.price} onChange={set('price')} invalid={values.price === null || bad(values.price)} />}
        <NumberField label={t.trade.sl} value={text.sl} onChange={set('sl')} invalid={bad(values.sl)} placeholder={unknown.sl ? t.trade.unknownStop : t.trade.none} />
        <NumberField label={t.trade.tp} value={text.tp} onChange={set('tp')} invalid={bad(values.tp)} placeholder={unknown.tp ? t.trade.unknownStop : t.trade.none} />
      </div>
      {(unknown.sl || unknown.tp) && <p className="warn">{t.trade.unknownHint}</p>}
      {(['sl', 'tp'] as const).map((k) => unknown[k] && (
        <label key={k} className="check"><input type="checkbox" checked={none[k]} onChange={(e) => setNone((before) => ({ ...before, [k]: e.target.checked }))} />{t.trade.noneOf[k]}</label>
      ))}
      {(item.sl !== null || none.sl) && values.sl === null && <p className="warn">{t.trade.removesStop}</p>}
      <Foreign item={item} />
      <Locked account={account} locked={locked} />
    </TradeDialog>
  )
}
