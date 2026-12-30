import type { DragKeys, Line, LineDrag, LineOptions, LinePart } from './api'
import type { Rect } from './marks'
import { spread } from './scale'
import { type Area, type Context, crisp, fontOf, type Grip, type Layer, type Point, readable, setDash, theme, type TimeView } from './view'

/** What the lines need from their chart. */
export interface LineHost {
  repaint(): void
  round(price: number): number
  /** A text for whoever rests the pointer there. */
  tip?(rect: Rect, text: string): void
}

const height = 26
/** Between the labels of two lines. */
const gap = 29

interface Field {
  rect: Rect
  text: string
  color: string
  background: string
  bold?: boolean
  part?: LinePart
  close?: boolean
}

export class PriceLine implements Line {
  /** Where the user holds or dropped it, null when it shows its price. */
  held: { price: number; label: string | null; keys: DragKeys; waiting: boolean } | null = null
  /** As painted last. */
  fields: Field[] = []
  y: number | null = null

  constructor(public options: LineOptions, private owner: PriceLines) {}

  get price() {
    return this.held?.price ?? this.options.price
  }

  get waiting() {
    return this.held?.waiting || this.options.state === 'waiting'
  }

  set(options: Partial<LineOptions>) {
    this.options = { ...this.options, ...options }
    this.owner.host.repaint()
  }

  remove() {
    this.owner.drop(this)
  }

  hold(drag: LineDrag, price: number, shift: boolean) {
    if (this.held?.price === price && this.held.keys.shift === shift) return
    const keys = { shift }
    this.held = { price, label: this.held?.label ?? null, keys, waiting: false }
    this.held.label = drag.onMove?.(price, keys) ?? null
    this.owner.host.repaint()
  }

  letGo() {
    this.held = null
    this.owner.host.repaint()
  }

  /** `old` is where nothing would change. */
  async dropped(drag: LineDrag, old: number) {
    const { held } = this
    if (!held) return
    if (held.price === old) return this.cancel(drag)
    held.waiting = true
    this.owner.host.repaint()
    try {
      await drag.onDrop(held.price, held.keys)
    } catch (err) {
      console.warn('chart line:', err)
    }
    this.letGo()
  }

  cancel(drag: LineDrag | undefined) {
    if (!this.held) return
    this.letGo()
    drag?.onCancel?.()
  }
}

/** Lines at a price, over everything else on the candles. */
export class PriceLines implements Layer {
  private lines = new Set<PriceLine>()

  constructor(readonly host: LineHost) {}

  add(options: LineOptions): Line {
    return this.insert(options)
  }

  private insert(options: LineOptions): PriceLine {
    const line = new PriceLine(options, this)
    this.lines.add(line)
    this.host.repaint()
    return line
  }

  drop(line: PriceLine) {
    this.lines.delete(line)
    this.host.repaint()
  }

  /** For the labels on the price axis. */
  *values(): Iterable<{ price: number; color: string }> {
    for (const l of this.lines) yield { price: l.price, color: l.options.color }
  }

  paint(ctx: Context, area: Area, view: TimeView) {
    if (area.study !== null) return
    const shown: PriceLine[] = []
    for (const l of this.lines) {
      const y = area.y(l.price)
      l.fields = []
      l.y = y >= area.top && y <= area.top + area.height ? y : null
      if (l.y !== null) shown.push(l)
    }
    // The last one keeps its place and lies on top.
    shown.sort((a, b) => Number(a.held !== null) - Number(b.held !== null))
    for (const l of shown) {
      const { color, dash, state, zone, before } = l.options
      if (zone !== undefined) this.shade(ctx, area, view, l.y!, area.y(zone), color)
      ctx.strokeStyle = color
      if (before !== undefined && before !== l.price) {
        ctx.globalAlpha = 0.45
        ctx.lineWidth = 1
        setDash(ctx, 'dashed')
        ctx.beginPath()
        ctx.moveTo(0, crisp(area.y(before)))
        ctx.lineTo(view.width, crisp(area.y(before)))
        ctx.stroke()
      }
      ctx.globalAlpha = l.waiting ? 0.55 : 1
      ctx.lineWidth = 1
      setDash(ctx, state === 'draft' ? 'dashed' : dash)
      ctx.beginPath()
      ctx.moveTo(0, crisp(l.y!))
      ctx.lineTo(view.width, crisp(l.y!))
      ctx.stroke()
    }
    ctx.setLineDash([])
    const places = spread(shown.map((l) => l.y!), gap, area.top + gap / 2, area.top + area.height - gap / 2)
    shown.forEach((l, i) => {
      ctx.globalAlpha = l.waiting ? 0.55 : 1
      this.label(ctx, l, places[i]!, view.width)
    })
    ctx.globalAlpha = 1
  }

  private shade(ctx: Context, area: Area, view: TimeView, from: number, to: number, color: string) {
    const left = Math.max(0, view.x(view.bars.length - 1))
    if (left >= view.width) return
    // Beyond the area nothing shows, and a price far away must not become a huge box.
    const inside = (y: number) => Math.min(area.top + area.height, Math.max(area.top, y))
    ctx.globalAlpha = 0.13
    ctx.fillStyle = color
    ctx.fillRect(left, inside(Math.min(from, to)), view.width - left, Math.abs(inside(from) - inside(to)))
  }

  private label(ctx: Context, l: PriceLine, y: number, width: number) {
    const { color, label, parts = [], onClose } = l.options
    const filled = l.options.filled || (l.held !== null && !l.held.waiting)
    const plain = filled ? color : theme.surface
    const text = filled ? readable(color) : theme.bright
    const field = (text: string, own: Partial<Field>): Field => {
      ctx.font = fontOf(12, own.bold)
      return { rect: { x: 0, y: y - height / 2, width: Math.ceil(ctx.measureText(text).width) + 18, height }, text, color: '', background: plain, ...own }
    }
    const words = l.held?.label ?? label
    const fields = words ? words.split(' · ').map((word, i) => field(word, i > 0 ? { color: text } : { color: filled ? text : (l.options.text ?? color), bold: true })) : []
    for (const part of parts) {
      const background = part.background ?? plain
      fields.push(field(part.text, { color: part.color ?? (part.background ? readable(part.background) : text), background, part }))
    }
    if (onClose) fields.push({ ...field('', { color: filled ? text : theme.text, close: true }), rect: { x: 0, y: y - height / 2, width: 30, height } })
    if (fields.length === 0) return
    const sum = () => fields.reduce((sum, f) => sum + f.rect.width, 0)
    // In a narrow chart the details give way to the name and the buttons.
    const details = fields.filter((f, i) => i > 0 && !f.part && !f.close)
    while (details.length > 0 && sum() > width - 8) fields.splice(fields.indexOf(details.shift()!), 1)
    const total = sum()
    // Beside the newest candles where there is room. The buttons at the end stay in any case.
    const left = Math.min(width - total - 4, Math.max(4, width - total - (width > 700 ? 150 : 40)))
    let x = left
    for (const f of fields) {
      f.rect.x = x
      x += f.rect.width
    }
    l.fields = fields

    const outline = () => {
      ctx.beginPath()
      ctx.roundRect(crisp(left), crisp(y - height / 2), total, height, 5)
    }
    ctx.strokeStyle = color
    // A label that had to move aside stays tied to its line.
    if (Math.abs(y - l.y!) > height / 2) {
      ctx.beginPath()
      ctx.moveTo(x, y)
      ctx.lineTo(x + 12, l.y!)
      ctx.stroke()
    }
    ctx.save()
    outline()
    ctx.clip()
    ctx.textAlign = 'left'
    ctx.textBaseline = 'middle'
    fields.forEach((f, i) => {
      const { rect: r } = f
      ctx.fillStyle = f.background
      ctx.fillRect(r.x, r.y, r.width + 1, r.height + 1)
      ctx.fillStyle = ctx.strokeStyle = f.color
      if (f.close) {
        const cx = r.x + r.width / 2
        ctx.beginPath()
        ctx.moveTo(cx - 3.5, y - 3.5)
        ctx.lineTo(cx + 3.5, y + 3.5)
        ctx.moveTo(cx + 3.5, y - 3.5)
        ctx.lineTo(cx - 3.5, y + 3.5)
        ctx.stroke()
      } else {
        ctx.font = fontOf(12, f.bold)
        ctx.fillText(f.text, r.x + 9, y + 0.5)
      }
      if (i > 0) {
        ctx.strokeStyle = filled ? `${text}4d` : theme.line
        ctx.beginPath()
        ctx.moveTo(crisp(r.x), r.y)
        ctx.lineTo(crisp(r.x), r.y + r.height)
        ctx.stroke()
      }
      if (f.part?.title) this.host.tip?.(r, f.part.title)
    })
    ctx.restore()
    ctx.strokeStyle = color
    outline()
    ctx.stroke()
  }

  /** The line at a place and which of its fields. */
  find(at: Point): { line: PriceLine; field: Field | null } | null {
    if (at.area.study !== null) return null
    let found: { line: PriceLine; field: Field | null } | null = null
    // A finger covers more than the tip of the pointer.
    let best = at.touch ? 12 : 1
    for (const line of this.lines) {
      for (const field of line.fields) {
        const { x, y, width, height } = field.rect
        const far = Math.hypot(Math.max(x - at.x, 0, at.x - x - width), Math.max(y - at.y, 0, at.y - y - height))
        if (far < best || (far === best && far === 0)) [found, best] = [{ line, field }, far]
      }
    }
    if (found) return found
    best = at.touch ? 16 : 7
    for (const line of this.lines) {
      const far = line.y === null ? Infinity : Math.abs(line.y - at.y)
      if (far <= best) [found, best] = [{ line, field: null }, far]
    }
    return found
  }

  /** Whether the user drags a line or points at a label. */
  used(at: Point): boolean {
    for (const l of this.lines) if (l.held && !l.held.waiting) return true
    return Boolean(this.find(at)?.field)
  }

  grip(at: Point): Grip | null {
    const found = this.find(at)
    if (!found) return null
    const { line, field } = found
    if (line.waiting) return field && { cursor: 'default' }
    if (field?.close) return { cursor: 'pointer', end: (moved) => void (moved || line.options.onClose?.()) }
    const id = field?.part?.id
    // Whoever owns the line may replace its parts meanwhile.
    const part = () => (id === undefined ? undefined : line.options.parts?.find((p) => p.id === id))
    const click = () => part()?.onClick?.()
    if (part()?.pull) return this.pull(line, () => (this.lines.has(line) ? part()?.pull : undefined), click)
    const clicks = part()?.onClick !== undefined
    if (!line.options.drag) return field && { cursor: clicks ? 'pointer' : 'default', end: (moved) => void (moved || click()) }
    const off = at.area.y(line.price) - at.y
    // The owner may move the line along while it is dragged.
    const start = line.price
    return {
      cursor: clicks ? 'pointer' : 'ns-resize',
      moving: 'ns-resize',
      move: (to) => {
        const { drag } = line.options
        if (!drag || !this.lines.has(line)) return line.letGo()
        const price = to.y === at.y ? start : this.priceAt(at.area, to.y + off)
        line.hold(drag, price, to.shift ?? false)
      },
      end: (moved) => {
        const { drag } = line.options
        if (!moved) click()
        else if (drag && this.lines.has(line)) void line.dropped(drag, start)
        else line.letGo()
      },
      cancel: () => line.cancel(line.options.drag),
    }
  }

  /** A new line that comes out of a part. */
  private pull(from: PriceLine, current: () => LinePart['pull'], click: () => void): Grip {
    let line: PriceLine | null = null
    const gone = () => {
      if (line) this.drop(line)
      line = null
    }
    return {
      cursor: 'grab',
      moving: 'grabbing',
      move: (to) => {
        const pull = current()
        if (!pull) return gone()
        // Back on its line it is given up.
        const back = Math.abs(to.area.y(from.price) - to.y) < 4
        const price = back ? from.price : this.priceAt(to.area, to.y)
        line ??= this.insert({ price, color: pull.color, dash: 'dashed', label: '' })
        line.hold(pull, price, to.shift ?? false)
      },
      end: (moved) => {
        const pull = current()
        if (!moved) click()
        else if (line && pull) void line.dropped(pull, from.price).finally(gone)
        else gone()
      },
      cancel: () => {
        line?.cancel(current())
        gone()
      },
    }
  }

  /** Never beyond what is in view. */
  private priceAt(area: Area, y: number): number {
    return this.host.round(area.price(Math.min(area.top + area.height - 1, Math.max(area.top + 1, y))))
  }
}
