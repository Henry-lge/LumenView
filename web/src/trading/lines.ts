import type { Chart, DragKeys, Line, LineDrag, LineOptions, LinePart, PlaceEvent } from '../chart/api'
import { theme, themed } from '../chart/view'
import { earns, type Position, type Side } from '../core/trade'
import { lots, price as format, signed } from '../format'
import { t } from '../strings'
import { parse, shown } from './numbers'
import { distance } from './pips'
import { type ChangeDraft, itemsOf, type Planner } from './plan'
import { type Changes, estimate, type Field, isOrder, kindAt, opens, type Problem, ratio, toTick } from './rules'

/** A sale is lighter than a stop loss, or both would be the same red. */
const colors = {
  get buy() { return theme.buy },
  get sell() { return theme.sell },
  get sl() { return theme.down },
  get tp() { return theme.up },
}
/** Where the line itself is too dark for words. */
const words = {
  get buy() { return theme.accent },
  get sell() { return theme.sell },
}
const stops = ['tp', 'sl'] as const

/** What a label tells about a line in motion or not sent yet. */
interface Context {
  side: Side
  from: number | null
  sl: number | null
  tp: number | null
  unitValue: number | null
  balance: number
  currency: string
  symbol: string
  digits: number
}

/** "10,3 Pips · −50,00 €" */
function worth(at: number, c: Context): string[] {
  const { money } = estimate(c.side, c.from, at, c.unitValue, c.balance)
  return [...(c.from === null ? [] : [distance(at - c.from, c.symbol, c.digits)]), ...(money === null ? [] : [signed(money, c.currency)])]
}

/** "1,09500 · 50 Pips · −50,00 € · CRV 1 : 2,00" */
export function facts(field: Field, at: number, c: Context): string {
  const parts = [format(at, c.digits), ...(field === 'sl' || field === 'tp' ? worth(at, c) : [])]
  const r = ratio(c.side, c.from, c.sl, c.tp)
  if (r !== null) parts.push(t.plan.ratio(format(r, 2)))
  return parts.join(' · ')
}

/** The lines of one symbol by key, as the planner sees it now. `pulled`: also the one that the chart shows itself. */
export function linesOf(planner: Planner, symbol: string, digits: number, pulled = false): Map<string, LineOptions> {
  const { source } = planner
  const portfolio = source.portfolio()
  const lines = new Map<string, LineOptions>()
  if (!portfolio) return lines
  const { order, drag } = planner.snapshot()
  const contract = source.contract(symbol)
  const base = { balance: portfolio.balance, currency: portfolio.currency, symbol, digits }
  const several = itemsOf(portfolio).filter((x) => x.symbol === symbol).length > 1
  const problem = (p: Problem | undefined) => (p ? ` · ${t.plan.problems[p]}` : '')
  const round = (price: number) => toTick(price, contract?.tickSize ?? null, digits)

  /** Dragging that only changes the plan. `to` tells what moves along. */
  const mover = (key: string, field: Field, pull: boolean, to: (price: number, keys: DragKeys) => Partial<Record<Field, number>>, drop: (to: Partial<Record<Field, number>>) => void | Promise<void>, kind?: (price: number) => ReturnType<typeof kindAt> | undefined): LineDrag => ({
    onMove: (raw, keys) => {
      const price = round(raw)
      planner.setDrag({ key, field, to: to(price, keys), kind: kind?.(price), pull })
      return linesOf(planner, symbol, digits, true).get(`${key}-${field}`)?.label
    },
    onDrop: (raw, keys) => drop(to(round(raw), keys)),
    onCancel: () => planner.setDrag(null),
  })
  /**
   * With Shift the others keep their distance. `values` reads where everything
   * was before the drag, at the moment it is needed: a line keeps its functions
   * when only other lines change.
   */
  const along = (values: () => Record<Field, number | null>) => (price: number, keys: DragKeys) => {
    const now = values()
    const moved: Partial<Record<Field, number>> = { price }
    const before = now.price
    if (keys.shift && before) for (const f of ['limit', 'sl', 'tp'] as const) if (now[f]) moved[f] = round(now[f] + price - before)
    return moved
  }
  // The chart shows a line that is being pulled out itself. It needs no second one.
  const hidden = (key: string, field: Field) => drag?.key === key && drag.pull && drag.field === field
  /** On a filled line only a filled field is readable. */
  const pulls = (filled: boolean, now: { sl: number | null; tp: number | null }, key: string, open: (field: 'sl' | 'tp') => boolean, drag: (field: 'sl' | 'tp') => LineDrag): LinePart[] =>
    // The one that is being pulled has to stay, or the chart lets go of it.
    stops.filter((f) => hidden(key, f) || (open(f) && now[f] === null)).map((f) => ({ id: f, text: f.toUpperCase(), ...(filled ? { background: colors[f] } : { color: colors[f] }), title: t.plan.pull[f], pull: { color: colors[f], ...drag(f) } }))

  for (const item of itemsOf(portfolio)) {
    if (item.symbol !== symbol) continue
    const key = item.ticket
    const change = planner.change(key)
    const free = planner.isFree(key)
    const movable = free && contract !== null
    const pending = isOrder(item) ? item : null
    const now = planner.valuesOf(item)
    const saved = () => {
      const now = planner.item(key) ?? item
      return { price: isOrder(now) ? now.price : null, limit: null, sl: now.sl, tp: now.tp, ...planner.change(key)?.to }
    }
    const check = change || drag?.key === key ? planner.checkItem(item) : {}
    const from = pending ? opens({ side: item.side, kind: pending.kind, price: now.price, limit: pending.stopLimitPrice }, null) : (item as Position).openPrice
    const unitValue = pending ? (contract?.unitValue == null ? null : contract.unitValue * item.volume) : (item as Position).unitValue
    const context: Context = { ...base, side: item.side, from, sl: now.sl, tp: now.tp, unitValue }
    const name = `${t.trade[item.side]} ${pending ? `${t.trade.kinds[pending.kind]} ` : ''}${lots(item.volume)}`
    const marks = [
      ...stops.toReversed().filter((k) => item.unknown[k]).map((k) => t.trade.unknownStops[k]),
      ...(planner.isUnsettled(key) ? [t.trade.unsettled] : []),
      ...(portfolio.problem ? [t.trade.unconfirmed] : []),
    ].map((x) => ` · ${x}`).join('')
    const state = (field: keyof Changes): LineOptions['state'] => {
      const moving = drag?.key === key && drag.to[field] !== undefined
      if (change && field in change.to && change.phase !== 'open') return 'waiting'
      return moving || (change && field in change.to) ? 'draft' : 'normal'
    }
    const buttons = (field: ChangeDraft['field']): LinePart[] =>
      change?.phase === 'open' && change.field === field && drag?.key !== key
        ? [
            { id: 'send', text: source.tag?.(t.plan.confirm) ?? t.plan.confirm, title: t.plan.confirmHint, onClick: () => void planner.confirm(key) },
            { id: 'discard', text: t.plan.discard, title: t.plan.discardHint, onClick: () => planner.discard(key, field) },
          ]
        : []
    const drop = (field: ChangeDraft['field']) => (to: Partial<Record<Field, number>>) => planner.drop(key, field, to)

    const entry = now.price ?? (item as Position).openPrice
    const quote = source.quote(symbol)
    const profit = pending || !quote?.fresh ? null : earns(item.side, entry, item.side === 'buy' ? quote.bid : quote.ask, unitValue)
    const entryState = pending ? state('price') : 'normal'
    lines.set(`${key}-price`, {
      price: entry, color: colors[item.side], dash: pending ? 'dotted' : 'solid', state: entryState, filled: entryState === 'normal', text: words[item.side],
      before: entryState === 'draft' ? pending?.price : undefined,
      label: entryState === 'normal' ? `${name}${profit === null ? '' : ` · ${signed(profit, portfolio.currency)}`}${marks}` : `${name} · ${facts('price', entry, context)}${problem(check.price)}${problem(check.all)}`,
      parts: [
        ...pulls(entryState === 'normal', now, key, (f) => movable && !item.unknown.sl && !item.unknown.tp && change?.to[f] === undefined, (f) => mover(key, f, true, (price) => ({ [f]: price }), drop(f))),
        ...buttons('price'),
      ],
      drag: pending && movable ? mover(key, 'price', false, along(saved), drop('price')) : undefined,
      onClose: free && !change ? () => void planner.end(key) : undefined,
    })
    if (pending?.stopLimitPrice != null) {
      lines.set(`${key}-limit`, { price: pending.stopLimitPrice, color: colors[item.side], text: words[item.side], dash: 'dotted', label: `${name}, ${t.trade.limitPrice}` })
    }
    for (const field of ['sl', 'tp'] as const) {
      const removed = change?.to[field] === null && now[field] === null
      const at = removed ? item[field] : now[field]
      if (at === null || (!pulled && hidden(key, field))) continue
      const own = state(field)
      lines.set(`${key}-${field}`, {
        price: at, color: colors[field], dash: pending ? 'dashed' : 'solid', state: own,
        // Of many positions the areas would only cover each other.
        zone: from !== null && !removed && (!several || own !== 'normal') ? from : undefined,
        before: own === 'draft' ? item[field] ?? undefined : undefined,
        label: removed ? t.plan.removes[field] : own === 'normal' ? [`${field.toUpperCase()}${several ? ` ${name}` : ''}`, ...worth(at, context), ...(portfolio.problem ? [t.trade.unconfirmed] : [])].join(' · ') : `${field.toUpperCase()} ${facts(field, at, context)}${problem(check[field])}${problem(check.all)}`,
        parts: buttons(field),
        drag: movable ? mover(key, field, false, (price) => ({ [field]: price }), drop(field)) : undefined,
        // The line with the buttons needs no cross.
        onClose: free && !(change && change.field === field)
          ? () => {
              if (field in (planner.change(key)?.to ?? {})) planner.discard(key, field)
              else void planner.drop(key, field, { [field]: null })
            }
          : undefined,
      })
    }
  }

  for (const p of source.plans?.() ?? []) {
    // It is kept for a moment after the position is gone.
    if (p.symbol !== symbol || !itemsOf(portfolio).some((x) => x.ticket === p.ticket)) continue
    p.rules.targets.forEach((g, i) => {
      if (p.progress[i]?.is !== 'waiting' && p.progress[i]?.is !== 'sending') return
      lines.set(`${p.ticket}-target${i}`, {
        price: g.price, color: colors.tp, dash: 'dotted', state: p.progress[i].is === 'sending' ? 'waiting' : 'normal', label: t.care.targetLine(i + 1, format(g.percent, 0), p.paused !== null),
      })
    })
  }

  if (order.side && order.symbol === symbol) {
    const { side } = order
    const key = 'order'
    const now = planner.orderValues()
    const quote = source.quote(symbol)
    const sane = (value: number | null) => (value !== null && value > 0 ? value : null)
    const from = opens({ side, ...now }, quote)
    const context: Context = {
      ...base, side, from, sl: sane(now.sl), tp: sane(now.tp),
      unitValue: contract?.unitValue == null || !now.volume ? null : contract.unitValue * now.volume,
    }
    const check = planner.checkOrder()
    const open = order.phase === 'open' && source.open()
    const movable = open && contract !== null
    const state = order.phase === 'open' ? 'draft' : 'waiting'
    const held = drag?.key === key
    const write = (to: Partial<Record<Field, number | null>>, kind?: ReturnType<typeof kindAt>) => {
      planner.setDrag(null)
      planner.editOrder(symbol, digits, { ...(kind && { kind }), text: Object.fromEntries(Object.entries(to).map(([k, v]) => [k, shown(v)])) })
    }
    const saved = () => {
      const { kind, text } = planner.snapshot().order
      const get = (field: Field) => sane(parse(text[field], digits))
      const market = opens({ side, kind: 'market', price: null, limit: null }, source.quote(symbol))
      return { price: kind === 'market' ? market : get('price'), limit: kind === 'stopLimit' ? get('limit') : null, sl: get('sl'), tp: get('tp') }
    }
    const kind = (price: number) => {
      const q = source.quote(symbol)
      return planner.snapshot().order.kind === 'stopLimit' || !q ? undefined : kindAt(side, price, q)
    }
    const name = `${t.trade[side]} ${t.trade.kinds[now.kind]} ${now.volume ? lots(now.volume) : '–'}`
    const at = now.kind === 'market' ? from : sane(now.price)
    if (at !== null) {
      lines.set('order-price', {
        price: at, color: colors[side], text: words[side], dash: 'dashed', state,
        label: `${name}${held && drag.field === 'price' ? ` · ${facts('price', at, context)}` : held ? '' : ` · ${order.phase === 'open' ? t.plan.draft : t.trade.sending}`}${problem(check.price)}${problem(check.all)}`,
        parts: [
          ...pulls(false, { sl: context.sl, tp: context.tp }, key, () => movable, (f) => mover(key, f, true, (price) => ({ [f]: price }), (to) => write(to))),
          ...(open && !held
            ? [
                ...(planner.canOrder() ? [{ id: 'send', text: source.tag?.(t.plan.send) ?? t.plan.send, title: t.plan.confirmHint, onClick: () => void planner.sendOrder() }] : []),
                { id: 'discard', text: t.plan.discard, title: t.plan.discardHint, onClick: () => planner.discardOrder() },
              ]
            : []),
        ],
        drag: movable ? mover(key, 'price', false, along(saved), (to) => write(to, kind(to.price!)), kind) : undefined,
      })
    }
    for (const field of ['limit', 'sl', 'tp'] as const) {
      const value = sane(now[field])
      if (value === null || (!pulled && hidden(key, field))) continue
      lines.set(`order-${field}`, {
        price: value, color: field === 'limit' ? colors[side] : colors[field], text: field === 'limit' ? words[side] : undefined, dash: 'dashed', state,
        zone: from !== null && field !== 'limit' ? from : undefined,
        label: `${field === 'limit' ? t.trade.limitPrice : field.toUpperCase()}${field === 'limit' || (held && drag.field === field) ? ` ${facts(field, value, context)}` : ['', ...worth(value, context)].join(' · ')}${problem(check[field])}`,
        drag: movable ? mover(key, field, false, (price) => ({ [field]: price }), (to) => write(to)) : undefined,
        onClose: open && field !== 'limit' ? () => write({ [field]: null }) : undefined,
      })
    }
  }
  for (const c of portfolio.checking) {
    if (c.symbol !== symbol || c.filledPrice === null) continue
    lines.set(`${c.ticket}-price`, {
      price: c.filledPrice, color: colors[c.side], dash: 'dotted', state: 'waiting', filled: true, label: `${t.trade[c.side]} ${lots(c.filled)} · ${t.trade.checking}`,
    })
  }
  return lines
}

/** Changes of a line that somebody could see or use. */
const signature = (o: LineOptions) => JSON.stringify(o, (_, v) => (typeof v === 'function' ? 'f' : v))

export interface MenuPlace extends PlaceEvent {
  symbol: string
  digits: number
}

/** Draws the plans, positions and orders into every open chart. */
export class TradeLines {
  private charts = new Map<string, { chart: Chart; lines: Map<string, { line: Line; shown: string }>; still: boolean; off: () => void }>()

  constructor(private planner: Planner, private openMenu: (place: MenuPlace) => void) {
    planner.subscribe(() => this.draw())
    themed.add(() => this.draw())
  }

  /** For `ChartGrid.onChart`. `still`: nothing can be done with the lines. */
  attach = (chart: Chart | null, id: string, still = false) => {
    this.charts.get(id)?.off()
    this.charts.delete(id)
    if (!chart) return
    const menu = (place: PlaceEvent) => this.openMenu({ ...place, symbol: chart.market.symbol, digits: chart.market.digits })
    const offs = [chart.on('market', () => this.draw()), ...(still ? [] : [chart.on('menu', menu), chart.on('plus', menu)])]
    this.charts.set(id, { chart, lines: new Map(), still, off: () => offs.forEach((off) => off()) })
    this.draw()
  }

  symbolOf = (id: string) => this.charts.get(id)?.chart.market.symbol ?? null

  /** Also when only a price moved, for the profit on the lines. */
  draw() {
    for (const { chart, lines, still } of this.charts.values()) {
      const wanted = linesOf(this.planner, chart.market.symbol, chart.market.digits)
      for (const [key, { line }] of lines) {
        if (wanted.has(key)) continue
        line.remove()
        lines.delete(key)
      }
      for (const [key, options] of wanted) {
        const own = lines.get(key)
        const shown = signature(options)
        if (own?.shown === shown) continue
        // All of them, so that nothing of an earlier state stays.
        const full = { parts: [], state: 'normal' as const, drag: undefined, onClose: undefined, ...options, ...(still && { parts: [], drag: undefined, onClose: undefined }) }
        if (own) own.line.set(full)
        lines.set(key, { line: own?.line ?? chart.addLine(full), shown })
      }
    }
  }
}
