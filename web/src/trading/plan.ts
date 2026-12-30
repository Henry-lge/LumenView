import {
  type CarePlan, type Contract, lotsDown, type OrderKind, type OrderRequest, type OrderResult, type PendingOrder, type Portfolio, type Position, type Side,
  type trade,
} from '../core/trade'
import { t } from '../strings'
import { parse, shown } from './numbers'
import {
  type Changes, type Check, checkChange, checkOrder, type Field, isOrder, isOurs, isUnclear, type OrderValues, type Prices, problemOf, toTick,
} from './rules'
import { attempt, describe, isGood, type Outcome } from './send'
import type { CareIdea } from './templates'

// What the user plans but has not sent. The chart, the order form and the bar
// below the chart all show this one place, so they cannot disagree.

/** What the user wants to do with a position or an order. Nothing is sent before a dialog was confirmed. */
export type Ask = { done?: (result: OrderResult | null) => void } & (
  | { what: 'close'; item: Position }
  | { what: 'cancel'; item: PendingOrder }
  | { what: 'modify'; item: Position | PendingOrder; start?: Changes }
)

export interface Source {
  portfolio(): Portfolio | null
  /** Whether anything can be sent right now. That needs certain positions. */
  open(): boolean
  quote(symbol: string): Prices | null
  /** null while it loads. `subscribe` tells when it is there. */
  contract(symbol: string): Contract | null
  /** Whether moved lines are sent without a confirmation. */
  instant(): boolean
  trade: Pick<typeof trade, 'place' | 'modify' | 'cancel'>
  /** What the program looks after by itself, for the lines of its targets. */
  plans?(): CarePlan[]
  /** Runs after any of the above may have changed. */
  subscribe(changed: () => void): void
  /** What became of orders and changes, also later on. */
  onResult(listener: (result: OrderResult) => void): void
  /** For a result that the program itself could not tell. */
  report(result: OrderResult): void
  ask(ask: Ask): void
  /** An order with a plan for afterwards went out, whatever became of it. */
  placed?(accountId: string, result: OrderResult, order: OrderDraft): void
  now(): number
  /** Names the account on a button that sends, if it is not the broker's. */
  tag?(text: string): string
}

export type Texts = Record<'volume' | Field, string>

/** open: waits for the user. sending: nothing may be sent again. sent: agreed, but not listed yet. */
type Phase = 'open' | 'sending' | 'sent'

interface Common {
  phase: Phase
  /** What the server said, or what happened on it meanwhile. */
  note: string | null
  /** When it last changed, so that a hasty Enter does not send something unseen. */
  at: number
  /** Counts up with every touch by the user. The highest is what Enter and Escape mean. */
  touched: number
}

/** How the size of a draft is chosen. */
export interface HowMuch {
  /** Whether the lots follow the stop loss. */
  on: boolean
  /** Of the equity. */
  percent: number | null
}

/** The new order in the form. It is in the charts as soon as it has a side. */
export interface OrderDraft extends Common {
  symbol: string
  digits: number
  side: Side | null
  kind: OrderKind
  text: Texts
  /** What a template wants to run once the position is there. */
  care: CareIdea | null
  /** The size of a template, or without a name (`from`) that of a setup, for this draft only. `lots` stood in the form before. null: as the user chose for all. */
  size: (HowMuch & { from: string | null; lots: string }) | null
}

/** Changes of one position or order. They are sent together. */
export interface ChangeDraft extends Common {
  ticket: string
  /** As the server listed it when it was last compared. */
  item: Position | PendingOrder
  to: Changes
  /** Touched last. The buttons are on its line. */
  field: Exclude<Field, 'limit'>
}

/** What the user holds right now. Not a plan before it is dropped. */
export interface Drag {
  /** A ticket, or 'order'. */
  key: string
  field: Field
  to: Partial<Record<Field, number>>
  kind?: OrderKind
  /** A new line comes out of another one. */
  pull: boolean
}

export interface Plan {
  order: OrderDraft
  changes: ChangeDraft[]
  notices: { id: number; text: string }[]
  drag: Drag | null
}

const noText: Texts = { volume: shown(0.01), price: '', limit: '', sl: '', tp: '' }
const noOrder: OrderDraft = { symbol: '', digits: 5, side: null, kind: 'market', text: noText, care: null, size: null, phase: 'open', note: null, at: 0, touched: 0 }

export const itemsOf = (p: Portfolio | null): (Position | PendingOrder)[] => (p ? [...p.positions, ...p.orders] : [])
const priceOf = (item: Position | PendingOrder) => (isOrder(item) ? item.price : null)

function sameOnServer(a: Position | PendingOrder, b: Position | PendingOrder): boolean {
  return isOrder(a) === isOrder(b) && a.volume === b.volume && priceOf(a) === priceOf(b) && a.sl === b.sl && a.tp === b.tp
    && a.unknown.sl === b.unknown.sl && a.unknown.tp === b.unknown.tp
}

/** Only what differs from the server. */
function real(item: Position | PendingOrder, to: Changes): Changes {
  const left: Changes = {}
  if (isOrder(item) && to.price !== undefined && to.price !== item.price) left.price = to.price
  if (to.sl !== undefined && to.sl !== item.sl) left.sl = to.sl
  if (to.tp !== undefined && to.tp !== item.tp) left.tp = to.tp
  return left
}

const isEmpty = (to: Changes) => Object.keys(to).length === 0

export class Planner {
  private plan: Plan = { order: noOrder, changes: [], notices: [], drag: null }
  private listeners = new Set<() => void>()
  private count = 0
  private account: string | null = null
  /** Tickets with a change whose outcome is not known. */
  private unsettled = new Set<string>()
  private cancelling = new Set<string>()

  constructor(readonly source: Source) {
    source.subscribe(() => this.compare())
    source.onResult((r) => {
      if (r.ticket === null) return
      if (r.status === 'unknown') this.unsettled.add(r.ticket)
      else this.unsettled.delete(r.ticket)
      this.publish({})
    })
  }

  snapshot = () => this.plan
  subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  private publish(part: Partial<Plan>) {
    this.plan = { ...this.plan, ...part }
    this.listeners.forEach((l) => l())
  }

  private touch = () => ({ at: this.source.now(), touched: ++this.count })

  /** Whether a new order may go out. That needs more than a change. */
  canOrder = () => {
    const portfolio = this.source.portfolio()
    return this.source.open() && portfolio !== null && !isUnclear(portfolio)
  }

  item = (ticket: string) => itemsOf(this.source.portfolio()).find((x) => x.ticket === ticket)
  change = (ticket: string) => this.plan.changes.find((c) => c.ticket === ticket)
  /** Whether the user holds a line or has something that is not sent yet. */
  isBusy = () => this.plan.drag !== null || this.plan.order.side !== null || this.plan.changes.length > 0
  /** Whether something is on its way to the account or in the user's hand. */
  isSending = () => this.plan.drag !== null || this.plan.order.phase !== 'open' || this.plan.changes.some((c) => c.phase !== 'open') || this.cancelling.size > 0
  isUnsettled = (ticket: string) => this.unsettled.has(ticket)
  /** Whether the user can start or change something of it right now. */
  isFree = (ticket: string) =>
    this.source.open() && !this.unsettled.has(ticket) && !this.cancelling.has(ticket) && (this.change(ticket)?.phase ?? 'open') === 'open'

  /** Compares the plans with what the server lists now. */
  private compare() {
    const portfolio = this.source.portfolio()
    if ((portfolio?.accountId ?? null) !== this.account) {
      this.account = portfolio?.accountId ?? null
      this.unsettled.clear()
      this.cancelling.clear()
      return this.publish({ order: noOrder, changes: [], notices: [], drag: null })
    }
    let { drag } = this.plan
    if (drag && (!this.source.open() || (drag.key === 'order' ? !this.plan.order.side : !this.item(drag.key)))) drag = null
    const gone: string[] = []
    const changes = this.plan.changes.flatMap((c): ChangeDraft[] => {
      const item = this.item(c.ticket)
      if (!item) {
        if (c.phase === 'open') gone.push(t.plan.gone(c.item.symbol, c.ticket))
        return c.phase === 'sending' ? [c] : []
      }
      if (c.phase === 'sending') return [c]
      const to = real(item, c.to)
      if (isEmpty(to)) return []
      if (c.phase === 'sent' || sameOnServer(c.item, item)) return [c]
      const why = isOrder(c.item) && !isOrder(item) ? t.plan.executed : t.plan.moved
      return [{ ...c, item, to, field: c.field in to ? c.field : (Object.keys(to)[0] as ChangeDraft['field']), note: why, at: this.source.now() }]
    })
    this.publish({ drag, changes, notices: [...this.plan.notices, ...gone.map((text) => ({ id: ++this.count, text }))].slice(-3) })
  }

  notice(text: string) {
    this.publish({ notices: [...this.plan.notices, { id: ++this.count, text }].slice(-3) })
  }
  dismiss = (id: number) => this.publish({ notices: this.plan.notices.filter((n) => n.id !== id) })

  setDrag(drag: Drag | null) {
    if (drag !== this.plan.drag) this.publish({ drag })
  }

  // The new order

  /** What the form shows for a symbol. The draft of another one stays until this one is edited. */
  orderFor = (symbol: string): OrderDraft => (this.plan.order.symbol === symbol ? this.plan.order : noOrder)

  editOrder(symbol: string, digits: number, part: { side?: Side; kind?: OrderKind; text?: Partial<Texts>; care?: CareIdea | null; size?: HowMuch & { from: string | null } }) {
    if (this.plan.order.phase !== 'open') return
    const old = this.orderFor(symbol)
    const text = { ...old.text, ...part.text }
    const size = part.size ? { ...part.size, lots: old.size?.lots ?? old.text.volume } : old.size
    this.publish({ order: { ...old, ...part, symbol, digits, text, size, note: null, ...this.touch() } })
  }

  /** Only the lots of the draft, by the program. What the server said stays, and so does what Enter means. */
  sizeOrder(volume: number | null) {
    const { order } = this.plan
    const text = { ...order.text, volume: shown(volume) }
    if (order.phase === 'open' && text.volume !== order.text.volume) this.publish({ order: { ...order, text } })
  }

  /** Puts a new order into the charts. Without a price it begins near the market. */
  startOrder(symbol: string, digits: number, side: Side, kind: OrderKind, price?: number) {
    const { text } = this.orderFor(symbol)
    const next: Partial<Texts> = {}
    const q = this.source.quote(symbol)
    const tick = this.source.contract(symbol)?.tickSize ?? null
    const near = (from: number, share: number) => shown(toTick(from * (1 + share), tick, digits))
    if (kind === 'market') Object.assign(next, { price: '', limit: '' })
    else {
      const above = (side === 'buy') !== (kind === 'limit')
      if (price !== undefined) next.price = near(price, 0)
      else if (!text.price && q) next.price = near(side === 'buy' ? q.ask : q.bid, above ? 0.001 : -0.001)
      const at = parse(next.price ?? text.price, digits)
      if (kind !== 'stopLimit') next.limit = ''
      else if (at && (price !== undefined || !text.limit)) next.limit = near(at, above ? -0.0005 : 0.0005)
    }
    this.editOrder(symbol, digits, { side, kind, text: next })
  }

  /** The numbers of the draft, with what the user is dragging. */
  orderValues(o: OrderDraft = this.plan.order): Omit<OrderValues, 'side'> {
    const drag = this.plan.drag?.key === 'order' && o === this.plan.order ? this.plan.drag : null
    const get = (field: Field) => drag?.to[field] ?? parse(o.text[field], o.digits)
    const kind = drag?.kind ?? o.kind
    return {
      kind,
      volume: parse(o.text.volume),
      price: kind === 'market' ? null : get('price'),
      limit: kind === 'stopLimit' ? get('limit') : null,
      sl: get('sl'),
      tp: get('tp'),
    }
  }

  checkOrder(side: Side | null = this.plan.order.side, o: OrderDraft = this.plan.order): Check {
    if (!side) return { all: 'missing' }
    return checkOrder({ side, ...this.orderValues(o) }, this.source.contract(o.symbol), this.source.quote(o.symbol))
  }

  /** With rounded prices, not checked. Every call makes another order. */
  request(side: Side, o: OrderDraft = this.plan.order): OrderRequest | null {
    const contract = this.source.contract(o.symbol)
    if (!contract?.volumeStep) return null
    const v = this.orderValues(o)
    const tick = (value: number | null) => value && toTick(value, contract.tickSize, o.digits)
    return {
      // The core sends an id only once. After a refusal the next try is a new order.
      clientOrderId: crypto.randomUUID(), symbol: o.symbol, side, kind: v.kind, volume: lotsDown(v.volume!, contract.volumeStep),
      price: tick(v.price), stopLimitPrice: tick(v.limit), sl: tick(v.sl), tp: tick(v.tp),
    }
  }

  /** Out of the charts. Prices of an old idea must not end up in the next order, and neither must the lots of a template. */
  discardOrder() {
    const { order } = this.plan
    if (order.phase !== 'open') return
    this.publish({ order: { ...noOrder, symbol: order.symbol, digits: order.digits, text: { ...noText, volume: order.size?.lots ?? order.text.volume } }, drag: null })
  }

  async sendOrder(): Promise<void> {
    const { order } = this.plan
    const accountId = this.source.portfolio()?.accountId
    if (!order.side || order.phase !== 'open' || this.plan.drag || !accountId || !this.canOrder()) return
    if (problemOf(this.checkOrder())) return
    const request = this.request(order.side)
    if (!request) return
    this.publish({ order: { ...order, phase: 'sending', note: null } })
    const outcome = await attempt(() => this.source.trade.place(accountId, request))
    if (this.account !== accountId) return
    const open = { ...this.plan.order, phase: 'open' as const }
    this.publish({ order: open })
    const why = this.refusal(outcome)
    if (why) this.publish({ order: { ...open, note: why, at: this.source.now() } })
    else {
      if (order.care && outcome.result) this.source.placed?.(accountId, outcome.result, order)
      this.discardOrder()
    }
  }

  /** null: done, or unclear. Then it must not be sent again, and the table tells about it. */
  private refusal(outcome: Outcome): string | null {
    if (!outcome.result) return outcome.error
    if (outcome.lost) this.source.report(outcome.result)
    return outcome.result.status === 'rejected' ? describe(outcome.result, 0) : null
  }

  // Changes

  /** Where a line of an item is: as the server says, as planned, or as dragged. */
  valuesOf(item: Position | PendingOrder): { price: number | null; sl: number | null; tp: number | null } {
    const drag = this.plan.drag?.key === item.ticket ? this.plan.drag.to : {}
    return { price: priceOf(item), sl: item.sl, tp: item.tp, ...this.change(item.ticket)?.to, ...drag }
  }

  checkItem(item: Position | PendingOrder): Check {
    const { price, sl, tp } = this.valuesOf(item)
    const to = real(item, { ...(price !== null && { price }), sl, tp })
    return checkChange(item, to, this.source.contract(item.symbol), this.source.quote(item.symbol))
  }

  /** Whether a change waits for a confirmation in any case. */
  private mustAsk(item: Position | PendingOrder, to: Changes): boolean {
    return !this.source.instant() || !isOurs(item.comment) || to.sl === null || problemOf(this.checkItem(item)) !== null
      || !this.source.quote(item.symbol)?.fresh
  }

  /**
   * The user let go of a line, or removed one. Settles when nothing is under
   * way any more. `tighten`: a click for a better stop loss, which goes out
   * without another question unless there is a draft already.
   */
  async drop(ticket: string, field: ChangeDraft['field'], to: Changes, tighten = false): Promise<void> {
    this.setDrag(null)
    const item = this.item(ticket)
    if (!item || !this.isFree(ticket)) return
    const old = this.change(ticket)
    const next = real(item, { ...old?.to, ...to })
    if (item.unknown.sl || item.unknown.tp) {
      // Both go out with every change, so the user has to tell what the server hides.
      if (!isEmpty(next)) await new Promise((done) => this.source.ask({ what: 'modify', item, start: next, done }))
      return
    }
    const others = this.plan.changes.filter((c) => c !== old)
    if (isEmpty(next)) return this.publish({ changes: others })
    this.publish({ changes: [...others, { ticket, item, to: next, field, phase: 'open', note: null, ...this.touch() }] })
    if (tighten ? !old && isOurs(item.comment) : !this.mustAsk(item, next)) await this.confirm(ticket, tighten)
  }

  /** Back to what the server says, for one line or all of the item. */
  discard(ticket: string, field?: ChangeDraft['field']) {
    const c = this.change(ticket)
    if (c?.phase !== 'open') return
    const to = { ...c.to }
    if (field) delete to[field]
    const left = field && !isEmpty(to) ? [{ ...c, to, field: Object.keys(to)[0] as ChangeDraft['field'], ...this.touch() }] : []
    this.publish({ drag: null, changes: [...this.plan.changes.filter((x) => x !== c), ...left] })
  }

  async confirm(ticket: string, onlyTighter = false): Promise<void> {
    const c = this.change(ticket)
    const item = this.item(ticket)
    const accountId = this.source.portfolio()?.accountId
    if (!c || !item || !accountId || this.plan.drag || !this.isFree(ticket)) return
    if (item.unknown.sl || item.unknown.tp) {
      this.discard(ticket)
      return this.source.ask({ what: 'modify', item, start: c.to })
    }
    if (problemOf(this.checkItem(item))) return
    const replace = (part: Partial<ChangeDraft> | null) => {
      if (this.account !== accountId) return
      this.publish({ changes: this.plan.changes.flatMap((x) => (x.ticket !== ticket ? [x] : part ? [{ ...x, ...part }] : [])) })
    }
    replace({ phase: 'sending', note: null })
    const outcome = await attempt(() =>
      this.source.trade.modify(accountId, item, { price: c.to.price ?? null, sl: c.to.sl === undefined ? item.sl : c.to.sl, tp: c.to.tp === undefined ? item.tp : c.to.tp }, onlyTighter),
    )
    const why = this.refusal(outcome)
    if (why) {
      replace({ phase: 'open', note: why, at: this.source.now() })
      return this.compare()
    }
    if (!outcome.result || !isGood(outcome.result)) return replace(null)
    // The list with the new values may come a moment later. Until then the line stays where it is.
    replace({ phase: 'sent' })
    this.compare()
    setTimeout(() => this.change(ticket)?.phase === 'sent' && replace(null), 3000)
  }

  /** The cross on the line of a position or an order. */
  async end(ticket: string): Promise<void> {
    const item = this.item(ticket)
    const accountId = this.source.portfolio()?.accountId
    if (!item || !accountId || !this.isFree(ticket)) return
    if (!isOrder(item)) return this.source.ask({ what: 'close', item })
    if (!this.source.instant() || !isOurs(item.comment)) return this.source.ask({ what: 'cancel', item })
    this.cancelling.add(ticket)
    this.publish({})
    const why = this.refusal(await attempt(() => this.source.trade.cancel(accountId, ticket)))
    this.cancelling.delete(ticket)
    if (why && this.account === accountId) this.notice(`${t.trade.cancelTitle(item.symbol)}: ${why}`)
    else this.publish({})
  }

  // Keys

  /** What Enter and Escape mean in a chart of this symbol. */
  latest(symbol: string): { touched: number; at: number; ready: boolean; confirm: () => void; discard: () => void } | null {
    const { order, changes } = this.plan
    const open = this.source.open()
    const all = changes.filter((c) => c.phase === 'open' && c.item.symbol === symbol).map((c) => ({
      touched: c.touched, at: c.at, ready: open && problemOf(this.checkItem(c.item)) === null,
      confirm: () => void this.confirm(c.ticket), discard: () => this.discard(c.ticket),
    }))
    if (order.side && order.symbol === symbol && order.phase === 'open') {
      all.push({
        touched: order.touched, at: order.at, ready: this.canOrder() && problemOf(this.checkOrder()) === null,
        confirm: () => void this.sendOrder(), discard: () => this.discardOrder(),
      })
    }
    return all.sort((a, b) => b.touched - a.touched)[0] ?? null
  }
}
