import { price as format, withPercent } from '../format'
import { t } from '../strings'
import { type Anchor, type Drawing, type DrawingStore, hasText, type Kind, mostPoints, plainStyle, pointsOf, type Style } from './drawings'
import { type Dot, type Figure, figureOf, inside, levels, type Stroke } from './figures'
import { linesOf } from './marks'
import { arrowHead, extended } from './study'
import { type Area, type Context, crisp, fontOf, type Grip, type Layer, type Point, readable, setDash, theme, type TimeView, visible } from './view'

/** What all charts share: the tool in hand and how it draws. */
export class Tools {
  kind: Kind | null = null
  magnet = false
  /** Keeps the tool after drawing. */
  stay = false
  /** No drawing shows, none can be taken. */
  hidden = false
  /** Drawings can be selected but not moved. */
  frozen = false
  selected: { symbol: string; id: string } | null = null
  private styles = new Map<Kind, Style>()
  private listeners = new Set<() => void>()
  version = 0

  constructor(readonly store: DrawingStore) {}

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  snapshot = () => this.version

  set(part: Partial<Pick<Tools, 'kind' | 'magnet' | 'stay' | 'hidden' | 'frozen' | 'selected'>>) {
    Object.assign(this, part)
    // Whoever draws wants to see it.
    if (part.kind) this.hidden = false
    this.version++
    this.listeners.forEach((f) => f())
  }

  styleOf = (kind: Kind): Style => this.styles.get(kind) ?? plainStyle

  /** Changes a drawing. The next one of its kind looks the same. */
  restyle(symbol: string, d: Drawing, style: Partial<Style>) {
    const { color, width, dash } = { ...d, ...style }
    this.styles.set(d.kind, { color, width, dash })
    this.store.change(symbol, d.id, style)
  }
}

/** Draws and edits the drawings of one chart. */
export class DrawingLayer implements Layer {
  /** The points of a drawing not finished yet. The last one follows the pointer. */
  private draft: Anchor[] | null = null
  private hovered: string | null = null
  private symbol = ''
  private off: (() => void)[]

  constructor(readonly tools: Tools, private host: { repaint(): void; round(price: number): number }) {
    let kind = tools.kind
    this.off = [tools.subscribe(() => {
      // Another tool needs another number of points.
      if (tools.kind !== kind) this.draft = null
      kind = tools.kind
      host.repaint()
    }), tools.store.subscribe(() => host.repaint())]
  }

  destroy() {
    this.off.forEach((f) => f())
  }

  /** The drawings that show. */
  private seen = (): readonly Drawing[] => (this.tools.hidden ? [] : this.tools.store.of(this.symbol).filter((d) => !d.hidden))

  setSymbol(symbol: string) {
    this.symbol = symbol
    this.draft = null
    this.hovered = null
    if (this.tools.selected && this.tools.selected.symbol !== symbol) this.tools.set({ selected: null })
  }

  paint(ctx: Context, area: Area, view: TimeView) {
    if (area.study !== null) return
    const { selected, kind } = this.tools
    for (const d of this.seen()) {
      this.shape(ctx, d, area, view)
      if (d.id === selected?.id || d.id === this.hovered) this.handles(ctx, d, area, view)
    }
    if (this.draft && kind) this.shape(ctx, { ...this.fresh(kind), points: this.padded(kind) }, area, view)
  }

  /** For the labels on the price axis. */
  *values(): Iterable<{ price: number; color: string }> {
    for (const d of this.seen()) if (d.kind === 'horizontal' || d.kind === 'horizontalRay') yield { price: d.points[0]!.price, color: visible(d.color) }
  }

  /** The pointer moved without a button. Returns whether it is drawing. */
  hover(at: Point | null, view: TimeView): boolean {
    if (this.draft && at) {
      if (this.tools.kind === 'brush') return true
      this.draft[this.draft.length - 1] = this.anchor(at, view)
      this.host.repaint()
      return true
    }
    const next = at && !this.tools.kind ? (this.find(at, view)?.d.id ?? null) : null
    if (next !== this.hovered) {
      this.hovered = next
      this.host.repaint()
    }
    return false
  }

  grip(at: Point, view: TimeView): Grip | null {
    if (at.area.study !== null) return null
    if (this.tools.kind) return this.place(this.tools.kind, at, view)
    const found = this.find(at, view)
    if (!found) return this.tools.selected ? { cursor: 'crosshair', ...this.deselect(view) } : null
    const { d, point } = found
    const { store } = this.tools
    const symbol = this.symbol
    const before = store.of(symbol)
    const start = this.anchor(at, view, false)
    const select = () => this.tools.set({ selected: { symbol, id: d.id } })
    if (d.locked || this.tools.frozen) return { cursor: 'pointer', end: select }
    const show = (points: Anchor[]) => store.preview(symbol, before.map((x) => (x.id === d.id ? { ...x, points } : x)))
    return {
      cursor: point === null ? 'move' : 'pointer',
      move: (to) => {
        if (point !== null) {
          const next = this.anchor(to, view)
          return show(d.points.map((p, i) => (i === point ? next : p)))
        }
        const now = this.anchor(to, view, false)
        const by = view.indexOf(now.time) - view.indexOf(start.time)
        const fine = d.kind === 'brush'
        show(d.points.map((p) => ({
          // Untouched times keep what a coarser timeframe cannot show.
          time: by === 0 ? p.time : fine ? view.fineTime(view.fineIndex(p.time) + by) : view.time(view.indexOf(p.time) + by),
          price: this.host.round(p.price + now.price - start.price),
        })))
      },
      end: (moved) => {
        if (moved) store.commit(symbol, store.of(symbol), before)
        select()
      },
      cancel: () => store.preview(symbol, before),
    }
  }

  /** A click beside all drawings. Dragging there still moves the chart. */
  private deselect(view: TimeView): Omit<Grip, 'cursor'> {
    let last: number | null = null
    return {
      move: (to) => {
        if (last !== null) view.pan(to.x - last)
        last = to.x
        this.host.repaint()
      },
      end: (moved) => void (moved || this.tools.set({ selected: null })),
    }
  }

  private place(kind: Kind, at: Point, view: TimeView): Grip {
    if (kind === 'brush') return this.brush(at, view)
    let began = false
    const step = (to: Point) => {
      // A second click at the same place ends a path.
      const before = this.draft?.at(-2)
      if (kind === 'path' && before && Math.hypot(view.x(view.indexOf(before.time)) - to.x, to.area.y(before.price) - to.y) < Math.max(8, view.spacing / 2)) return this.close()
      this.draft ??= [this.anchor(to, view)]
      this.draft[this.draft.length - 1] = this.anchor(to, view)
      if (this.draft.length === pointsOf[kind]) this.finish(kind)
      else this.draft.push(this.anchor(to, view))
      this.host.repaint()
    }
    let last = at
    return {
      cursor: 'crosshair',
      // Drawing in one go: press at the first point, let go at the second.
      move: (to) => {
        if (!began && !this.draft && pointsOf[kind] > 1) step(at)
        began = true
        last = to
        this.hover(to, view)
      },
      end: () => step(last),
      cancel: () => {
        this.draft = null
        this.host.repaint()
      },
    }
  }

  /** Ends a path where it is. */
  private close() {
    this.draft?.pop()
    if (this.draft && this.draft.length >= 2) this.finish('path')
    this.host.repaint()
  }

  private brush(at: Point, view: TimeView): Grip {
    const point = (p: Point): Anchor => ({ time: view.fineTime(view.index(p.x)), price: this.fine(p) })
    let last = at
    return {
      cursor: 'crosshair',
      move: (to) => {
        this.draft ??= [point(at)]
        if (Math.hypot(to.x - last.x, to.y - last.y) < 3 || this.draft.length >= mostPoints) return
        last = to
        this.draft.push(point(to))
        this.host.repaint()
      },
      end: () => {
        if (this.draft && this.draft.length >= 2) this.finish('brush')
        this.draft = null
      },
      cancel: () => {
        this.draft = null
        this.host.repaint()
      },
    }
  }

  /** Finer than the symbol's prices, or a hand-drawn line would have steps. */
  private fine = (at: Point) => Number(at.area.price(at.y).toPrecision(10))

  private finish(kind: Kind) {
    const d: Drawing = { ...this.fresh(kind), points: this.draft! }
    this.draft = null
    const { store, stay } = this.tools
    store.commit(this.symbol, [...store.of(this.symbol), d])
    this.tools.set({ kind: stay ? kind : null, selected: { symbol: this.symbol, id: d.id } })
  }

  /** Returns whether it used the key. */
  key(e: KeyboardEvent): boolean {
    const { tools } = this
    if (e.key === 'Enter' && tools.kind === 'path' && this.draft) {
      this.close()
      return true
    }
    if (e.key === 'Escape' && (tools.kind || tools.selected)) {
      this.draft = null
      tools.set({ kind: null, selected: null })
      return true
    }
    if ((e.key === 'Delete' || e.key === 'Backspace') && tools.selected) {
      tools.store.remove(tools.selected.symbol, tools.selected.id)
      tools.set({ selected: null })
      return true
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && ['z', 'y'].includes(e.key.toLowerCase())) {
      if (e.key.toLowerCase() === 'y' || e.shiftKey) tools.store.redo()
      else tools.store.undo()
      return true
    }
    return false
  }

  private fresh(kind: Kind): Drawing {
    return { id: crypto.randomUUID(), kind, points: [], text: hasText(kind) ? t.chart.textDefault : '', locked: false, ...this.tools.styleOf(kind) }
  }

  /** The draft with its missing points, so that it can be drawn. */
  private padded(kind: Kind): Anchor[] {
    const draft = this.draft!
    const last = draft[draft.length - 1]!
    if (!pointsOf[kind]) return draft
    return Array.from({ length: pointsOf[kind] }, (_, i) => draft[i] ?? last)
  }

  private anchor(at: Point, view: TimeView, snap = this.tools.magnet): Anchor {
    const index = Math.round(view.index(at.x))
    let price = this.host.round(at.area.price(at.y))
    if (snap && index >= 0 && index < view.bars.length) {
      // Heikin Ashi shows averages, but the magnet means real prices.
      const bars = view.source ? view.bars : view.real
      const near = [bars.open(index), bars.high(index), bars.low(index), bars.close(index)]
        .map((p) => ({ p, far: Math.abs(at.area.y(p) - at.y) })).sort((a, b) => a.far - b.far)[0]!
      if (near.far < 24) price = near.p
    }
    return { time: view.time(index), price }
  }

  private dots = (d: Drawing, area: Area, view: TimeView): Dot[] => d.points.map((p) => [view.x(d.kind === 'brush' ? view.fineIndex(p.time) : view.indexOf(p.time)), area.y(p.price)])

  /** The topmost drawing at a place, and which of its points if one is close. */
  private find(at: Point, view: TimeView): { d: Drawing; point: number | null } | null {
    const list = this.seen()
    const chosen = list.find((d) => d.id === this.tools.selected?.id)
    for (const d of [...(chosen ? [chosen] : []), ...[...list].reverse()]) {
      const dots = this.dots(d, at.area, view)
      const point = this.grabs(d, dots, view).findIndex(([x, y]) => Math.hypot(x - at.x, y - at.y) <= 7)
      if (point >= 0) return { d, point }
      if (this.touches(d, dots, at, view)) return { d, point: null }
    }
    return null
  }

  /** Where the points can be taken. A line across the chart has its own middle. */
  private grabs(d: Drawing, dots: Dot[], view: TimeView): Dot[] {
    if (d.kind === 'brush') return []
    if (d.kind === 'horizontal') return [[Math.min(view.width - 20, Math.max(20, dots[0]![0])), dots[0]![1]]]
    return dots
  }

  private strokes(d: Drawing, dots: Dot[], area: Area, view: TimeView): [number, number, number, number][] {
    const [a, b, c] = dots as [Dot, Dot, Dot]
    switch (d.kind) {
      case 'horizontal': return [[0, crisp(a[1]), view.width, crisp(a[1])]]
      case 'vertical': return [[crisp(a[0]), area.top, crisp(a[0]), area.top + area.height]]
      case 'ray': return [extended(...a, ...b, false, true, view.width, area)]
      case 'extended': return [extended(...a, ...b, true, true, view.width, area)]
      case 'trend': case 'arrow': return [[...a, ...b]]
      case 'channel': {
        const shift = this.shift(a, b, c)
        return [[...a, ...b], [a[0], a[1] + shift, b[0], b[1] + shift]]
      }
      case 'callout': return [[...a, ...b]]
      default: return figureOf(d, dots, area, view)?.strokes ?? []
    }
  }

  /** How far the second line of a channel lies from the first. */
  private shift(a: Dot, b: Dot, c: Dot): number {
    const slope = b[0] === a[0] ? 0 : (b[1] - a[1]) / (b[0] - a[0])
    return c[1] - (a[1] + slope * (c[0] - a[0]))
  }

  private touches(d: Drawing, dots: Dot[], at: Point, view: TimeView): boolean {
    if (this.strokes(d, dots, at.area, view).some((s) => distance(at.x, at.y, ...s) <= 6)) return true
    if (figureOf(d, dots, at.area, view)?.fills?.some((f) => f.inside && inside(at.x, at.y, f.dots))) return true
    const box = this.boxOf(d, dots)
    return box !== null && at.x >= box[0] - 4 && at.x <= box[2] + 4 && at.y >= box[1] - 4 && at.y <= box[3] + 4
  }

  private boxOf(d: Drawing, dots: Dot[]): [number, number, number, number] | null {
    if (d.kind === 'text') {
      const lines = linesOf(d.text)
      const size = textHeight(d)
      const width = Math.max(...lines.map((l) => l.length)) * size * 0.6
      return [dots[0]![0], dots[0]![1] - size * 0.65, dots[0]![0] + width, dots[0]![1] + size * 1.3 * (lines.length - 0.5)]
    }
    if (d.kind === 'callout') {
      const lines = linesOf(d.text)
      const size = textHeight(d)
      const [half, tall] = [(Math.max(...lines.map((l) => l.length)) * size * 0.6) / 2 + 8, (lines.length * size * 1.3) / 2 + 5]
      const [x, y] = dots[1]!
      return [x - half, y - tall, x + half, y + tall]
    }
    if (!['rectangle', 'fibonacci', 'position', 'ruler'].includes(d.kind)) return null
    const xs = dots.map((p) => p[0])
    const ys = dots.map((p) => p[1])
    return [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)]
  }

  private handles(ctx: Context, d: Drawing, area: Area, view: TimeView) {
    ctx.setLineDash([])
    ctx.lineWidth = 1.5
    ctx.strokeStyle = visible(d.color)
    ctx.fillStyle = theme.background
    for (const [x, y] of this.grabs(d, this.dots(d, area, view), view)) {
      ctx.beginPath()
      ctx.arc(x, y, 4.5, 0, Math.PI * 2)
      ctx.fill()
      if (!d.locked) ctx.stroke()
    }
  }

  private shape(ctx: Context, stored: Drawing, area: Area, view: TimeView) {
    const d = { ...stored, color: visible(stored.color) }
    const dots = this.dots(d, area, view)
    const [a, b] = dots as [Dot, Dot]
    const digits = view.market.digits
    ctx.strokeStyle = ctx.fillStyle = d.color
    ctx.lineWidth = d.width
    ctx.lineCap = ctx.lineJoin = 'round'
    if (d.kind === 'channel') {
      const [top, low] = this.strokes(d, dots, area, view) as [[number, number, number, number], [number, number, number, number]]
      ctx.fillStyle = `${d.color}1f`
      ctx.beginPath()
      ctx.moveTo(top[0], top[1])
      ctx.lineTo(top[2], top[3])
      ctx.lineTo(low[2], low[3])
      ctx.lineTo(low[0], low[1])
      ctx.fill()
    }
    const figure = figureOf(d, dots, area, view)
    if (figure) return this.figure(ctx, d, figure)
    setDash(ctx, d.dash, d.width)
    for (const [x1, y1, x2, y2] of this.strokes(d, dots, area, view)) {
      ctx.beginPath()
      ctx.moveTo(x1, y1)
      ctx.lineTo(x2, y2)
      ctx.stroke()
    }
    ctx.fillStyle = d.color
    ctx.textBaseline = 'middle'
    ctx.textAlign = 'left'
    switch (d.kind) {
      case 'arrow':
        arrowHead(ctx, ...a, ...b, d.width)
        break
      case 'text': {
        const size = textHeight(d)
        ctx.font = fontOf(size)
        linesOf(d.text).forEach((line, i) => ctx.fillText(line, a[0], a[1] + i * size * 1.3))
        break
      }
      case 'callout': this.callout(ctx, d, b); break
      case 'rectangle': {
        const [x1, y1, x2, y2] = this.boxOf(d, dots)!
        ctx.fillStyle = `${d.color}26`
        ctx.fillRect(x1, y1, x2 - x1, y2 - y1)
        ctx.strokeRect(x1, y1, x2 - x1, y2 - y1)
        break
      }
      case 'fibonacci': this.fibonacci(ctx, d, a, b, area, digits); break
      case 'position': this.position(ctx, d, dots, digits); break
      case 'ruler': this.ruler(ctx, d, a, b, view, digits); break
    }
    ctx.setLineDash([])
    ctx.lineCap = 'butt'
  }

  private figure(ctx: Context, d: Drawing, f: Figure) {
    for (const { dots, color } of f.fills ?? []) {
      ctx.fillStyle = `${color ? visible(color) : d.color}1f`
      ctx.beginPath()
      for (const [x, y] of dots) ctx.lineTo(x, y)
      ctx.fill()
    }
    const line = (all: Stroke[]) => {
      ctx.beginPath()
      let [x, y] = [NaN, NaN]
      for (const [x1, y1, x2, y2] of all) {
        // One line without seams where the parts meet.
        if (x1 !== x || y1 !== y) ctx.moveTo(x1, y1)
        ctx.lineTo(x2, y2)
        ;[x, y] = [x2, y2]
      }
      ctx.stroke()
    }
    if (f.faint) {
      ctx.lineWidth = 1
      ctx.strokeStyle = `${d.color}99`
      ctx.setLineDash([4, 4])
      line(f.faint)
    }
    ctx.lineWidth = d.width
    setDash(ctx, d.dash, d.width)
    ctx.strokeStyle = d.color
    if (f.colors) {
      f.strokes.forEach((s, i) => {
        ctx.strokeStyle = visible(f.colors![i]!)
        line([s])
      })
    } else line(f.strokes)
    ctx.setLineDash([])
    ctx.font = fontOf(11)
    ctx.textBaseline = 'middle'
    for (const { x, y, text, color, align } of f.texts ?? []) {
      ctx.fillStyle = color ? visible(color) : d.color
      ctx.textAlign = align ?? 'left'
      ctx.fillText(text, x, y)
    }
    ctx.lineCap = 'butt'
  }

  private callout(ctx: Context, d: Drawing, [x, y]: Dot) {
    const [x1, y1, x2, y2] = this.boxOf(d, [[x, y], [x, y]])!
    const size = textHeight(d)
    ctx.setLineDash([])
    ctx.fillStyle = d.color
    ctx.beginPath()
    ctx.roundRect(x1, y1, x2 - x1, y2 - y1, 5)
    ctx.fill()
    ctx.fillStyle = readable(d.color)
    ctx.font = fontOf(size)
    ctx.textAlign = 'center'
    linesOf(d.text).forEach((line, i, all) => ctx.fillText(line, x, y + (i - (all.length - 1) / 2) * size * 1.3))
  }

  private fibonacci(ctx: Context, d: Drawing, a: Dot, b: Dot, area: Area, digits: number) {
    const [from, to] = [d.points[0]!.price, d.points[1]!.price]
    const [left, right] = [Math.min(a[0], b[0]), Math.max(a[0], b[0])]
    ctx.font = fontOf(11)
    ctx.lineWidth = Math.max(1, d.width - 1)
    let before: number | null = null
    // 0 lies at the end of the move, so 0.618 is how much of it went back.
    for (const [level, stored] of levels) {
      const color = visible(stored)
      const price = to + (from - to) * level
      const y = area.y(price)
      ctx.fillStyle = `${color}1a`
      if (before !== null) ctx.fillRect(left, Math.min(before, y), right - left, Math.abs(y - before))
      before = y
      ctx.strokeStyle = ctx.fillStyle = color
      ctx.beginPath()
      ctx.moveTo(left, crisp(y))
      ctx.lineTo(right, crisp(y))
      ctx.stroke()
      ctx.textAlign = 'left'
      ctx.fillText(`${format(level, 3)}  ${format(price, digits)}`, left + 4, y - 8)
    }
    ctx.strokeStyle = `${d.color}88`
    ctx.setLineDash([4, 4])
    ctx.beginPath()
    ctx.moveTo(...a)
    ctx.lineTo(...b)
    ctx.stroke()
  }

  /** Entry, target and stop, with what one wins for what one risks. */
  private position(ctx: Context, d: Drawing, dots: Dot[], digits: number) {
    const [entry, target, stop] = dots as [Dot, Dot, Dot]
    const left = Math.min(...dots.map((p) => p[0]))
    const right = Math.max(...dots.map((p) => p[0]))
    const width = Math.max(1, right - left)
    const [e, g, s] = d.points.map((p) => p.price) as [number, number, number]
    for (const [dot, color] of [[target, theme.up], [stop, theme.down]] as const) {
      ctx.fillStyle = `${color}2b`
      ctx.fillRect(left, Math.min(entry[1], dot[1]), width, Math.abs(entry[1] - dot[1]))
    }
    ctx.lineWidth = 1
    ctx.beginPath()
    ctx.moveTo(left, crisp(entry[1]))
    ctx.lineTo(right, crisp(entry[1]))
    ctx.stroke()
    ctx.font = fontOf(11)
    ctx.textAlign = 'center'
    const middle = (left + right) / 2
    const out = (y: number) => (y <= entry[1] ? y - 9 : y + 10)
    ctx.fillStyle = theme.up
    ctx.fillText(`${t.chart.target} ${format(g, digits)}`, middle, out(target[1]))
    ctx.fillStyle = theme.down
    ctx.fillText(`${t.chart.stop} ${format(s, digits)}`, middle, out(stop[1]))
    ctx.fillStyle = theme.bright
    if (s !== e) ctx.fillText(`${t.chart.ratio} ${format(Math.abs((g - e) / (e - s)), 2)}`, middle, entry[1] - 9)
  }

  private ruler(ctx: Context, d: Drawing, a: Dot, b: Dot, view: TimeView, digits: number) {
    const [from, to] = [d.points[0]!, d.points[1]!]
    const up = to.price >= from.price
    const color = up ? theme.up : theme.down
    const [left, top] = [Math.min(a[0], b[0]), Math.min(a[1], b[1])]
    ctx.fillStyle = `${color}26`
    ctx.fillRect(left, top, Math.abs(b[0] - a[0]), Math.abs(b[1] - a[1]))
    ctx.strokeStyle = color
    ctx.lineWidth = 1
    ctx.setLineDash([])
    const middle = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2] as const
    ctx.beginPath()
    ctx.moveTo(middle[0], a[1])
    ctx.lineTo(middle[0], b[1])
    ctx.moveTo(a[0], middle[1])
    ctx.lineTo(b[0], middle[1])
    ctx.stroke()
    const by = to.price - from.price
    const sign = by > 0 ? '+' : ''
    const bars = view.indexOf(to.time) - view.indexOf(from.time)
    const text = `${sign}${format(by, digits)} (${withPercent(`${sign}${format((by / from.price) * 100, 2)}`)}), ${t.chart.candles(bars)}`
    ctx.font = fontOf(12)
    const width = ctx.measureText(text).width + 16
    const y = up ? Math.min(a[1], b[1]) - 16 : Math.max(a[1], b[1]) + 16
    ctx.fillStyle = color
    ctx.beginPath()
    ctx.roundRect(middle[0] - width / 2, y - 11, width, 22, 3)
    ctx.fill()
    ctx.fillStyle = readable(color)
    ctx.textAlign = 'center'
    ctx.fillText(text, middle[0], y)
  }
}

const textHeight = (d: Drawing) => 10 + d.width * 2

export function distance(x: number, y: number, x1: number, y1: number, x2: number, y2: number): number {
  const [dx, dy] = [x2 - x1, y2 - y1]
  const size = dx * dx + dy * dy
  const at = size === 0 ? 0 : Math.min(1, Math.max(0, ((x - x1) * dx + (y - y1) * dy) / size))
  return Math.hypot(x - x1 - at * dx, y - y1 - at * dy)
}
