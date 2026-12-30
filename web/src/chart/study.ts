import { screen } from './screen'
import type { CandlePlot, Colors, Fill, Histogram, LinePlot, Plot, Ring, Segment, StudyContent, StudyOptions, StudyStatus, Table, Values } from './api'
import { linesOf, paintMark, paintText, type Rect, textBox, textSize } from './marks'
import { spread } from './scale'
import { type Area, type Context, crisp, fontOf, setDash, theme, type TimeView } from './view'

export interface StudyState {
  options: StudyOptions
  content: StudyContent | null
  visible: boolean
  /** Where its ring is while the user drags it. */
  dragged?: number
  status: StudyStatus
}

const colorAt = (c: Colors | null, i: number): string | null => {
  const at = c?.at[i] ?? -1
  return at < 0 ? null : (c!.palette[at] ?? null)
}
const valueAt = (values: Values, i: number): number => values[i] ?? NaN
const grows = (kind: Plot['kind']) => kind === 'histogram' || kind === 'columns'

/** Whether a part of a study belongs to this area. */
const belongs = (s: StudyState, area: Area, overlay: boolean) =>
  area.study === null ? s.options.area === 'price' || overlay : area.study === s.options.id && !overlay

/** Where the bars of a histogram lie, `full` pixels wide at most. Ends at `full`. */
export function histogramRects(h: Histogram, area: Area, full: number) {
  const max = h.max ?? h.bars.reduce((most, b) => Math.max(most, b.size), 0)
  const ratio = screen.ratio
  const snap = (value: number) => Math.round(value * ratio) / ratio
  return h.bars.flatMap((b) => {
    const width = Math.min(full, (b.size / max) * full)
    const ends = [area.y(b.top), area.y(b.bottom)] as const
    const top = snap(Math.max(area.top, Math.min(...ends)))
    const bottom = snap(Math.min(area.top + area.height, Math.max(...ends)))
    if (!(width > 0) || Math.max(...ends) < area.top || top > area.top + area.height) return []
    // A thin bar stays visible, a thick one leaves a gap to the next.
    const height = Math.max(1 / ratio, bottom - top - (bottom - top >= 4 ? 1 : 0))
    return [{ x: full - width, y: top, width, height, color: b.color }]
  })
}

/** The lowest and highest value between two positions. */
export function studyRange(s: StudyState, area: Area, view: TimeView): [number, number] {
  let low = Infinity
  let high = -Infinity
  const take = (v: number) => {
    if (v < low) low = v
    if (v > high) high = v
  }
  if (!s.content || !s.visible) return [low, high]
  const start = view.indexOf(s.content.start)
  const [from, to] = view.range()
  for (const p of s.content.plots ?? []) {
    if (!p.pane || !belongs(s, area, p.overlay)) continue
    if (p.kind === 'shape') {
      if (p.location !== 'price') continue
      for (const m of p.marks) if (m.bar + start + p.offset >= from && m.bar + start + p.offset <= to) take(m.price)
      continue
    }
    const shift = start + p.offset
    const parts = 'open' in p ? [p.high, p.low] : [p.values]
    let some = false
    for (const values of parts) {
      for (let i = Math.max(0, from - shift); i <= Math.min(values.length - 1, to - shift); i++) {
        const v = valueAt(values, i)
        if (!Number.isFinite(v)) continue
        take(v)
        some = true
      }
    }
    if (some && grows(p.kind)) take((p as LinePlot).base)
  }
  if (area.study === s.options.id) for (const l of s.content.levels ?? []) if (l.visible) take(l.price)
  return [low, high]
}

/** The newest value of each plot, or that at a position. */
export function legendValues(s: StudyState, view: TimeView, index: number | null): { value: number; color: string; title: string }[] {
  if (!s.content) return []
  const start = view.indexOf(s.content.start)
  return (s.content.plots ?? []).flatMap((p) => {
    if (p.kind === 'shape' || !p.legend) return []
    const values = 'open' in p ? p.close : p.values
    const i = (index ?? view.bars.length - 1) - start - p.offset
    return [{ value: valueAt(values, i), color: colorAt(p.colors, i) ?? p.color, title: p.title }]
  })
}

/** What gets a label on the price axis. */
export function axisValues(s: StudyState, area: Area): { value: number; color: string }[] {
  if (!s.content || !s.visible) return []
  return (s.content.plots ?? []).flatMap((p) => {
    if (p.kind === 'shape' || !p.pane || !p.priceScale || !belongs(s, area, p.overlay)) return []
    const values = 'open' in p ? p.close : p.values
    for (let i = values.length - 1; i >= 0; i--) {
      const value = valueAt(values, i)
      if (Number.isFinite(value)) return [{ value, color: colorAt(p.colors, i) ?? p.color }]
    }
    return []
  })
}

/** Colours a study gives the candles, by position. */
export function candleColors(studies: Iterable<StudyState>, view: TimeView): (index: number) => string | null {
  const tints = [...studies].filter((s) => s.visible).flatMap((s) => {
    const start = s.content ? view.indexOf(s.content.start) : 0
    return (s.content?.barColors ?? []).map((t) => ({ colors: t.colors, shift: start + t.offset }))
  })
  if (tints.length === 0) return () => null
  return (index) => {
    for (let k = tints.length - 1; k >= 0; k--) {
      const color = colorAt(tints[k]!.colors, index - tints[k]!.shift)
      if (color) return color
    }
    return null
  }
}

/** Draws one study into one area. */
/** The middle of a ring. null in areas without candles. */
export function ringAt(ring: Ring, view: TimeView, area: Area): { x: number; y: number } | null {
  const { bars } = view
  const at = bars.find(ring.time)
  if (area.study !== null || at < 0) return null
  return { x: view.x(view.indexOf(bars.time(at))), y: area.y(ring.below ? bars.low(at) : bars.high(at)) + (ring.below ? 11 : -11) }
}

export class StudyPainter {
  private start: number
  private from: number
  private to: number

  constructor(
    private ctx: Context, private s: StudyState, private content: StudyContent, private area: Area, private view: TimeView,
    /** Collects the places of labels with a tooltip. */
    private tips: { rect: Rect; text: string }[],
    /** The time of day in the zone of the axis. */
    private clock: (time: number) => string,
  ) {
    this.start = view.indexOf(content.start)
    ;[this.from, this.to] = view.range()
  }

  private here = (overlay: boolean) => belongs(this.s, this.area, overlay)
  private x = (bar: number) => this.view.x(bar + this.start)
  private placed = (p: { bars: boolean }, x: number) => (p.bars ? this.x(x) : this.view.x(this.view.indexOf(x)))

  /** Behind the candles. */
  behind() {
    const { ctx, view, area } = this
    this.heat()
    for (const { colors, offset, overlay } of this.content.backgrounds ?? []) {
      if (!this.here(overlay)) continue
      const shift = this.start + offset
      const edge = (i: number) => Math.round((view.x(i) - view.spacing / 2) * screen.ratio) / screen.ratio
      let i = this.from
      while (i <= this.to) {
        const color = colorAt(colors, i - shift)
        const begin = i
        // One rectangle for equal neighbours, so no seams show.
        do i++
        while (i <= this.to && colorAt(colors, i - shift) === color)
        if (!color) continue
        ctx.fillStyle = color
        ctx.fillRect(edge(begin), area.top, edge(i) - edge(begin), area.height)
      }
    }
    for (const f of this.content.fills ?? []) this.fill(f)
    for (const h of this.content.histograms ?? []) if (this.here(h.overlay)) this.histogram(h)
  }

  /** Between two candles as well, as a candle can last longer than a cell. */
  private exactly = (time: number) => this.view.x(this.view.fineIndex(time)) - this.view.spacing / 2

  private heat() {
    const { ctx, view, area, content: { heat } } = this
    if (!heat || !this.here(false)) return
    const snap = (value: number) => Math.round(value * screen.ratio) / screen.ratio
    const begin = heat.since === null ? null : this.exactly(heat.since)
    ctx.save()
    if (begin !== null && begin > 0) {
      const end = Math.min(view.width, begin)
      if (heat.hatched) {
        ctx.fillStyle = theme.background
        ctx.fillRect(0, area.top, end, area.height)
        ctx.save()
        ctx.beginPath()
        ctx.rect(0, area.top, end, area.height)
        ctx.clip()
        ctx.strokeStyle = theme.line
        ctx.globalAlpha = 0.75
        ctx.lineWidth = 1
        ctx.beginPath()
        for (let x = -area.height; x < end; x += 14) {
          ctx.moveTo(x, area.top)
          ctx.lineTo(x + area.height, area.top + area.height)
        }
        ctx.stroke()
        ctx.restore()
      }
      // Below the candles only the line tells where it begins.
      if (begin <= view.width && (heat.hatched || area.study !== null)) {
        ctx.strokeStyle = theme.crosshair
        ctx.lineWidth = 1
        ctx.setLineDash([4, 4])
        ctx.beginPath()
        ctx.moveTo(crisp(begin), area.top)
        ctx.lineTo(crisp(begin), area.top + area.height)
        ctx.stroke()
        ctx.setLineDash([])
      }
    }
    // Many cells share a time, and finding it takes longer than drawing.
    const places = new Map<number, number>()
    const x = (time: number) => {
      let at = places.get(time)
      if (at === undefined) places.set(time, (at = snap(this.exactly(time))))
      return at
    }
    for (const c of heat.cells) {
      const [left, right] = [x(c.from), x(c.to)]
      if (right < 0 || left > view.width) continue
      const ends = [area.y(c.top), area.y(c.bottom)] as const
      const [top, bottom] = [snap(Math.min(...ends)), snap(Math.max(...ends))]
      if (bottom < area.top || top > area.top + area.height) continue
      ctx.fillStyle = c.color
      ctx.fillRect(left, top, Math.max(1 / screen.ratio, right - left), Math.max(1 / screen.ratio, bottom - top))
    }
    ctx.restore()
  }

  /** What is said about the heatmap, over the candles so that it can be read. */
  private heatNames() {
    const { ctx, view, area, content: { heat } } = this
    if (!heat?.names || area.study !== null || !this.here(false)) return
    ctx.save()
    ctx.textAlign = 'left'
    ctx.textBaseline = 'middle'
    ctx.font = fontOf(11, true)
    const names = heat.names.filter((n) => n.price >= area.min && n.price <= area.max && this.exactly(n.at) > 0)
    const heights = spread(names.map((n) => area.y(n.price)), 19, area.top + 10, area.top + area.height - 10)
    names.forEach((n, i) => {
      const width = ctx.measureText(n.text).width + 14
      const left = Math.min(view.width - width - 4, this.exactly(n.at) + 2)
      ctx.fillStyle = theme.surface
      ctx.beginPath()
      ctx.roundRect(left, heights[i]! - 9, width, 18, 4)
      ctx.fill()
      ctx.fillStyle = n.color
      ctx.fillText(n.text, left + 7, heights[i]!)
    })
    const begin = heat.since === null ? Infinity : this.exactly(heat.since)
    // Only where there is room beside the cells.
    if (begin >= 200) {
      ctx.font = fontOf(12)
      const room = Math.min(view.width, begin) - 60 < 200 ? Math.min(view.width, begin) - 50 : 180
      const lines: string[] = []
      for (const word of heat.note(heat.since === null ? '' : this.clock(heat.since)).split(' ')) {
        const next = lines.length ? `${lines.at(-1)} ${word}` : word
        if (lines.length && ctx.measureText(next).width <= room) lines[lines.length - 1] = next
        else lines.push(word)
      }
      const width = Math.max(...lines.map((l) => ctx.measureText(l).width)) + 20
      const height = lines.length * 16 + 16
      const top = area.top + area.height / 2 - height / 2
      ctx.fillStyle = theme.background
      ctx.beginPath()
      ctx.roundRect(20, top, width, height, 6)
      ctx.fill()
      ctx.fillStyle = theme.text
      lines.forEach((l, i) => ctx.fillText(l, 30, top + 16 + i * 16))
    }
    ctx.restore()
  }

  private histogram(h: Histogram) {
    const { ctx, view, area } = this
    ctx.save()
    const full = view.width * Math.min(1, Math.max(0, h.width))
    for (const { x, y, width, height, color } of histogramRects(h, area, full)) {
      ctx.fillStyle = color
      ctx.fillRect(view.width - full + x, y, width, height)
    }
    const marks = (h.marks ?? []).filter((m) => m.price >= area.min && m.price <= area.max)
    for (const m of marks) {
      ctx.strokeStyle = m.color
      ctx.lineWidth = m.width
      setDash(ctx, m.dash, m.width)
      ctx.beginPath()
      ctx.moveTo(m.across ? 0 : view.width - full, crisp(area.y(m.price)))
      ctx.lineTo(view.width, crisp(area.y(m.price)))
      ctx.stroke()
    }
    ctx.setLineDash([])
    const named = marks.filter((m) => m.label)
    ctx.font = fontOf(11, true)
    ctx.textAlign = 'right'
    ctx.textBaseline = 'middle'
    ctx.lineJoin = 'round'
    ctx.lineWidth = 3
    ctx.strokeStyle = theme.background
    // Above their lines, and apart from each other.
    const places = spread(named.map((m) => area.y(m.price) - 9), 14, area.top + 8, area.top + area.height - 8)
    named.forEach((m, i) => {
      ctx.strokeText(m.label, view.width - 6, places[i]!)
      ctx.fillStyle = m.color
      ctx.fillText(m.label, view.width - 6, places[i]!)
    })
    ctx.restore()
  }

  /** Over the candles. */
  over() {
    const { ctx, view, area, content } = this
    for (const p of content.plots ?? []) {
      if (!p.pane || !this.here(p.overlay)) continue
      if (p.kind === 'shape') {
        for (const m of p.marks) {
          const index = m.bar + p.offset + this.start
          if (index < this.from || index > this.to) continue
          const [y, side] = this.height(p.location, index, m.price)
          if (y !== null) paintMark(ctx, { ...p, ...m, textColor: m.textColor ?? m.color }, view.x(index), y, side)
        }
      } else if ('open' in p) this.candles(p)
      else this.line(p)
    }
    if (this.here(false)) {
      for (const l of content.levels ?? []) {
        if (!l.visible) continue
        ctx.strokeStyle = l.color
        ctx.lineWidth = l.width
        setDash(ctx, l.dash, l.width)
        ctx.beginPath()
        ctx.moveTo(0, crisp(area.y(l.price)))
        ctx.lineTo(view.width, crisp(area.y(l.price)))
        ctx.stroke()
      }
    }
    for (const f of content.linefills ?? []) {
      if (!f.color || !this.here(f.a.overlay)) continue
      const [a, b] = [this.ends(f.a), this.ends(f.b)]
      ctx.fillStyle = f.color
      ctx.beginPath()
      ctx.moveTo(a[0], a[1])
      ctx.lineTo(a[2], a[3])
      ctx.lineTo(b[2], b[3])
      ctx.lineTo(b[0], b[1])
      ctx.fill()
    }
    this.boxes()
    this.dots()
    this.ring()
    this.segments()
    this.polylines()
    for (const l of content.labels ?? []) {
      if (!this.here(l.overlay)) continue
      const index = l.bars ? l.x + this.start : view.indexOf(l.x)
      if (index < this.from - 100 || index > this.to + 100) continue
      const [y, side] = this.height(l.yloc, index, l.y)
      if (y === null) continue
      const rect = paintMark(ctx, { ...l, shape: l.style }, view.x(index), y, side)
      if (l.tooltip) this.tips.push({ rect, text: l.tooltip })
    }
    this.heatNames()
    if (area.study === null) this.trades()
    if (this.here(false)) this.strips()
    for (const t of content.tables ?? []) if (this.here(t.overlay)) this.table(t)
  }

  private strips() {
    const { ctx, area, view } = this
    const bottom = area.top + area.height - view.foot
    ctx.font = fontOf(11)
    ctx.textAlign = 'left'
    ctx.textBaseline = 'middle'
    let taken = -Infinity
    for (const s of this.content.strips ?? []) {
      const [left, right] = [this.x(s.from) - view.spacing / 2, this.x(s.to) + view.spacing / 2]
      if (right < 0 || left > view.width) continue
      ctx.fillStyle = s.color
      ctx.fillRect(left, bottom - 7, right - left, 4)
      // One that began before still has its name in view. Names never lie on each other.
      const at = Math.max(left, Math.min(0, right)) + 1
      if (at < taken) continue
      ctx.lineJoin = 'round'
      ctx.lineWidth = 3
      ctx.strokeStyle = theme.background
      ctx.strokeText(s.text, at, bottom - 16)
      ctx.fillText(s.text, at, bottom - 16)
      taken = at + ctx.measureText(s.text).width + 6
    }
  }

  /** The height of a mark, and on which side of it to draw. */
  private height(where: string, index: number, price: number): [number | null, -1 | 0 | 1] {
    const { area, view } = this
    if (where === 'price') return [Number.isFinite(price) ? area.y(price) : null, 0]
    if (where === 'top') return [area.top + 4, 1]
    if (where === 'bottom') return [area.top + area.height - 4, -1]
    if (index < 0 || index >= view.bars.length) return [null, 0]
    const y = area.y(where === 'abovebar' ? view.bars.high(index) : view.bars.low(index))
    return (where === 'abovebar') !== area.inverted ? [y - 4, -1] : [y + 4, 1]
  }

  private line(p: LinePlot) {
    const { ctx, view, area } = this
    const shift = this.start + p.offset
    const values = p.values
    let i = Math.max(0, this.from - shift)
    const last = Math.min(values.length - 1, this.to - shift)
    // A line across a gap can begin and end outside the view.
    let end = last
    if (p.bridged) {
      while (i > 0 && !Number.isFinite(valueAt(values, i))) i--
      while (end < values.length - 1 && !Number.isFinite(valueAt(values, end))) end++
    }
    const color = (k: number) => colorAt(p.colors, k) ?? (p.colors ? null : p.color)
    const base = Math.min(area.top + area.height, Math.max(area.top, area.y(p.base)))

    if (grows(p.kind) || p.kind === 'circles' || p.kind === 'cross') {
      const width = p.kind === 'columns' ? Math.max(1, view.spacing * 0.7) : Math.max(1, Math.min(p.width, view.spacing))
      for (; i <= last; i++) {
        const v = valueAt(values, i)
        const c = color(i)
        if (!Number.isFinite(v) || !c) continue
        const x = view.x(i + shift)
        const y = area.y(v)
        ctx.fillStyle = c
        if (grows(p.kind)) {
          const left = Math.round((x - width / 2) * screen.ratio) / screen.ratio
          ctx.fillRect(left, Math.min(y, base), Math.max(1 / screen.ratio, Math.round(width * screen.ratio) / screen.ratio), Math.max(1, Math.abs(base - y)))
        } else if (p.kind === 'cross') {
          const r = p.width + 2
          ctx.fillRect(x - r, y - 0.5, 2 * r, 1)
          ctx.fillRect(x - 0.5, y - r, 1, 2 * r)
        } else {
          ctx.beginPath()
          ctx.arc(x, y, p.width / 2 + 1, 0, Math.PI * 2)
          ctx.fill()
        }
      }
      return
    }

    // Stretches of one colour. Each point colours the way from the one before.
    ctx.lineWidth = p.width
    ctx.lineJoin = 'round'
    let before: { x: number; y: number; at: number } | null = null
    let path: Path2D | null = null
    let under: Path2D | null = null
    let ink: string | null = null
    let endX = 0
    const flush = () => {
      if (path && ink) {
        if (under) {
          under.lineTo(endX, base)
          under.closePath()
          ctx.save()
          ctx.globalAlpha *= 0.25
          ctx.fillStyle = ink
          ctx.fill(under)
          ctx.restore()
        }
        ctx.strokeStyle = ink
        setDash(ctx, p.dash, p.width)
        ctx.stroke(path)
      }
      path = under = null
    }
    for (; i <= end; i++) {
      const v = valueAt(values, i)
      if (!Number.isFinite(v)) continue
      const at = { x: view.x(i + shift), y: area.y(v), at: i }
      if (before && (p.bridged || before.at === i - 1)) {
        const c = color(i)
        if (!path || c !== ink) {
          flush()
          ink = c
          path = new Path2D()
          path.moveTo(before.x, before.y)
          if (p.kind === 'area') {
            under = new Path2D()
            under.moveTo(before.x, base)
            under.lineTo(before.x, before.y)
          }
        }
        if (p.kind === 'step') path.lineTo(at.x, before.y)
        path.lineTo(at.x, at.y)
        ;(under as Path2D | null)?.lineTo(at.x, at.y)
        endX = at.x
      } else flush()
      before = at
    }
    flush()
  }

  private candles(p: CandlePlot) {
    const { ctx, view, area } = this
    const shift = this.start + p.offset
    const half = Math.max(0.5, view.spacing * 0.35)
    ctx.setLineDash([])
    ctx.lineWidth = 1
    for (let i = Math.max(0, this.from - shift); i <= Math.min(p.open.length - 1, this.to - shift); i++) {
      const [o, h, l, c] = [p.open, p.high, p.low, p.close].map((v) => area.y(valueAt(v, i))) as [number, number, number, number]
      if (![o, h, l, c].every(Number.isFinite)) continue
      const color = colorAt(p.colors, i) ?? p.color
      const x = crisp(view.x(i + shift))
      ctx.strokeStyle = colorAt(p.wicks, i) ?? color
      ctx.beginPath()
      ctx.moveTo(x, h)
      ctx.lineTo(x, l)
      if (p.kind === 'bar') {
        ctx.moveTo(x - half, crisp(o))
        ctx.lineTo(x, crisp(o))
        ctx.moveTo(x, crisp(c))
        ctx.lineTo(x + half, crisp(c))
      }
      ctx.stroke()
      if (p.kind === 'bar') continue
      const top = Math.min(o, c)
      const height = Math.max(1, Math.abs(o - c))
      ctx.fillStyle = color
      ctx.fillRect(x - half, top, 2 * half, height)
      const border = colorAt(p.borders, i)
      if (border && half > 1.5) {
        ctx.strokeStyle = border
        ctx.strokeRect(x - half, top, 2 * half, height)
      }
    }
  }

  private fill(f: Fill) {
    const { ctx, view, area, content } = this
    const [from, to] = [Math.max(0, this.from), this.to]
    if (f.levels) {
      const [a, b] = [content.levels?.[f.from], content.levels?.[f.to]]
      if (!a || !b || !this.here(false)) return
      const color = f.color ?? colorAt(f.colors, view.bars.length - 1 - this.start)
      if (!color) return
      ctx.fillStyle = color
      const x = Math.max(0, this.x(0))
      ctx.fillRect(x, Math.min(area.y(a.price), area.y(b.price)), view.width - x, Math.abs(area.y(a.price) - area.y(b.price)))
      return
    }
    const [a, b] = [content.plots?.[f.from], content.plots?.[f.to]]
    if (!a || !b || !('values' in a) || !('values' in b) || !this.here(a.overlay)) return
    const at = (p: LinePlot, i: number) => area.y(valueAt(p.values, i - this.start - p.offset))
    const paint = (i: number, end: number, ink: string | CanvasGradient) => {
      ctx.fillStyle = ink
      ctx.beginPath()
      ctx.moveTo(view.x(i), at(a, i))
      for (let k = i + 1; k <= end; k++) ctx.lineTo(view.x(k), at(a, k))
      for (let k = end; k >= i; k--) ctx.lineTo(view.x(k), at(b, k))
      ctx.fill()
    }
    const whole = (i: number) => Number.isFinite(at(a, i)) && Number.isFinite(at(b, i))
    const inkOf = (i: number) => (f.colors ? colorAt(f.colors, i - this.start) : f.color)
    let i = from
    while (i < to) {
      if (!whole(i) || !whole(i + 1)) {
        i++
        continue
      }
      if (f.gradient) {
        const g = f.gradient
        const k = i + 1 - this.start
        const [top, bottom] = [area.y(valueAt(g.top, k)), area.y(valueAt(g.bottom, k))]
        const [ca, cb] = [colorAt(g.topColors, k), colorAt(g.bottomColors, k)]
        if (Number.isFinite(top) && Number.isFinite(bottom) && (ca || cb)) {
          const ink = ctx.createLinearGradient(0, top, 0, bottom)
          ink.addColorStop(0, ca ?? '#0000')
          ink.addColorStop(1, cb ?? '#0000')
          paint(i, i + 1, ink)
        }
        i++
        continue
      }
      const ink = inkOf(i + 1)
      let end = i + 1
      while (end < to && whole(end + 1) && inkOf(end + 1) === ink) end++
      if (ink) paint(i, end, ink)
      i = end
    }
  }

  /** The ends of a line on the screen, as far as it goes on. */
  private ends(l: Segment): [number, number, number, number] {
    const { view, area } = this
    let [x1, y1, x2, y2] = [this.placed(l, l.x1), area.y(l.y1), this.placed(l, l.x2), area.y(l.y2)]
    return extended(x1, y1, x2, y2, l.extend === 'left' || l.extend === 'both', l.extend === 'right' || l.extend === 'both', view.width, area)
  }

  private segments() {
    const { ctx } = this
    for (const l of this.content.lines ?? []) {
      if (!l.color || !this.here(l.overlay)) continue
      const [x1, y1, x2, y2] = this.ends(l)
      if (Math.max(x1, x2) < 0 || Math.min(x1, x2) > this.view.width) continue
      ctx.strokeStyle = ctx.fillStyle = l.color
      ctx.lineWidth = l.width
      setDash(ctx, l.style, l.width)
      ctx.beginPath()
      ctx.moveTo(x1, y1)
      ctx.lineTo(x2, y2)
      ctx.stroke()
      if (l.style === 'arrow_left' || l.style === 'arrow_both') arrowHead(ctx, x2, y2, x1, y1, l.width)
      if (l.style === 'arrow_right' || l.style === 'arrow_both') arrowHead(ctx, x1, y1, x2, y2, l.width)
    }
  }

  private boxes() {
    const { ctx, view, area } = this
    for (const b of this.content.boxes ?? []) {
      if (!this.here(b.overlay)) continue
      let [left, right] = [this.placed(b, b.left), this.placed(b, b.right)]
      if (left > right) [left, right] = [right, left]
      if (b.extend === 'left' || b.extend === 'both') left = -10
      if (b.extend === 'right' || b.extend === 'both') right = view.width + 10
      if (right < 0 || left > view.width) continue
      const top = Math.min(area.y(b.top), area.y(b.bottom))
      const [width, height] = [right - left, Math.abs(area.y(b.top) - area.y(b.bottom))]
      if (b.background) {
        ctx.fillStyle = b.background
        ctx.fillRect(left, top, width, height)
      }
      if (b.border && b.borderWidth > 0) {
        ctx.strokeStyle = b.border
        ctx.lineWidth = b.borderWidth
        setDash(ctx, b.borderStyle, b.borderWidth)
        ctx.strokeRect(left, top, width, height)
      }
      if (b.text && b.textColor) {
        ctx.save()
        ctx.beginPath()
        ctx.rect(left, top, width, height)
        ctx.clip()
        const size = textSize(b.textSize)
        ctx.font = fontOf(size, b.bold)
        const lines = b.wrap ? wrapped(ctx, b.text, width - 8) : linesOf(b.text)
        const box = textBox(ctx, lines, size)
        ctx.fillStyle = b.textColor
        paintText(ctx, lines, aligned(b.hAlign, left, width, box.width), aligned(b.vAlign, top, height, box.height), size, side(b.hAlign), box.width)
        ctx.restore()
      }
    }
  }

  private polylines() {
    const { ctx, area } = this
    for (const p of this.content.polylines ?? []) {
      if (!this.here(p.overlay) || p.points.length < 2) continue
      const points = p.points.map(([x, y]) => [this.placed(p, x), area.y(y)] as const)
      ctx.beginPath()
      ctx.moveTo(...points[0]!)
      const at = (i: number) => (p.closed ? points[(i + points.length) % points.length]! : points[Math.min(points.length - 1, Math.max(0, i))]!)
      for (let i = 1; i < points.length + (p.closed ? 1 : 0); i++) {
        const [a, b, c, d] = [at(i - 2), at(i - 1), at(i), at(i + 1)]
        if (p.curved) {
          ctx.bezierCurveTo(b[0] + (c[0] - a[0]) / 6, b[1] + (c[1] - a[1]) / 6, c[0] - (d[0] - b[0]) / 6, c[1] - (d[1] - b[1]) / 6, c[0], c[1])
        } else ctx.lineTo(c[0], c[1])
      }
      if (p.fill) {
        ctx.fillStyle = p.fill
        ctx.fill()
      }
      if (p.color) {
        ctx.strokeStyle = p.color
        ctx.lineWidth = p.width
        setDash(ctx, p.style, p.width)
        ctx.stroke()
      }
    }
  }

  /** They belong to the candles, so a study with an area of its own has none. */
  private dots() {
    const { ctx, view, area } = this
    if (area.study !== null) return
    for (const d of this.content.dots ?? []) {
      const index = view.indexOf(d.time)
      if (index < this.from - 1 || index > this.to + 1) continue
      const [x, y] = [view.x(index), area.y(d.price)]
      ctx.setLineDash([])
      ctx.lineWidth = 1
      // The split needs both colours, all else is one circle.
      const cuts = d.part ? [[0, d.part.share, d.part.color], [d.part.share, 1, d.color]] as const : [[0, 1, d.color]] as const
      for (const [a, b, color] of cuts) {
        if (b <= a) continue
        ctx.beginPath()
        if (b - a < 1) ctx.moveTo(x, y)
        ctx.arc(x, y, d.radius, (a - 0.25) * 2 * Math.PI, (b - 0.25) * 2 * Math.PI)
        ctx.closePath()
        ctx.fillStyle = d.solid ? color : `${color}8c`
        ctx.fill()
        ctx.strokeStyle = color
        ctx.stroke()
      }
      if (!d.text || d.radius < 10) continue
      ctx.font = fontOf(10, true)
      ctx.fillStyle = theme.bright
      const { width } = ctx.measureText(d.text)
      if (width < 2 * d.radius - 4) ctx.fillText(d.text, x - width / 2, y + 0.5)
    }
  }

  private ring() {
    const at = this.content.ring && ringAt(this.s.dragged === undefined ? this.content.ring : { ...this.content.ring, time: this.s.dragged }, this.view, this.area)
    if (!at) return
    const { ctx } = this
    ctx.setLineDash([])
    ctx.beginPath()
    ctx.arc(at.x, at.y, 6, 0, 2 * Math.PI)
    ctx.fillStyle = theme.background
    ctx.fill()
    ctx.strokeStyle = this.content.ring!.color
    ctx.lineWidth = 2
    ctx.stroke()
  }

  private trades() {
    const { ctx, view, area } = this
    for (const t of this.content.trades ?? []) {
      const index = view.indexOf(t.time)
      if (index < this.from || index > this.to) continue
      const buy = t.qty > 0
      const x = view.x(index)
      const y = area.y(t.price)
      const color = t.exit ? theme.warn : buy ? theme.accent : theme.down
      paintMark(ctx, { shape: buy ? 'arrowup' : 'arrowdown', color, text: t.label, textColor: color, size: 'small' }, x, y + (buy ? 3 : -3), buy ? 1 : -1)
      ctx.fillStyle = color
      ctx.fillRect(x - 4, y - 0.5, 8, 1)
    }
  }

  private table(t: Table) {
    const { ctx, view, area } = this
    if (t.columns < 1 || t.rows < 1) return
    const pad = 5
    const widths = new Array<number>(t.columns).fill(0)
    const heights = new Array<number>(t.rows).fill(0)
    const covered = new Set<number>()
    const spans = new Map<number, [number, number]>()
    for (const [c1, r1, c2, r2] of t.merged) {
      for (let r = r1; r <= r2; r++) for (let c = c1; c <= c2; c++) covered.add(r * t.columns + c)
      covered.delete(r1 * t.columns + c1)
      spans.set(r1 * t.columns + c1, [c2, r2])
    }
    t.cells.forEach((cell, k) => {
      if (covered.has(k)) return
      const [c, r] = [k % t.columns, Math.floor(k / t.columns)]
      const size = textSize(cell.size)
      ctx.font = fontOf(size, cell.bold)
      const box = cell.text ? textBox(ctx, linesOf(cell.text), size) : { width: 0, height: 0 }
      const span = spans.get(k)
      // A merged cell must not stretch its first column.
      if (!span || span[0] === c) widths[c] = Math.max(widths[c]!, cell.width > 0 ? (cell.width / 100) * view.width : box.width + (cell.text ? 2 * pad : 0))
      if (!span || span[1] === r) heights[r] = Math.max(heights[r]!, cell.height > 0 ? (cell.height / 100) * area.height : box.height + (cell.text ? 4 : 0))
    })
    const sum = (list: number[], from: number, to: number) => list.slice(from, to).reduce((a, b) => a + b, 0)
    const [width, height] = [sum(widths, 0, t.columns), sum(heights, 0, t.rows)]
    if (!width || !height) return
    const [vertical = 'top', horizontal = 'right'] = t.position.split('_')
    const x = horizontal === 'left' ? 8 : horizontal === 'center' ? (view.width - width) / 2 : view.width - width - 8
    const y = area.top + (vertical === 'top' ? 8 : vertical === 'middle' ? (area.height - height) / 2 : area.height - height - 8)
    if (t.background) {
      ctx.fillStyle = t.background
      ctx.fillRect(x, y, width, height)
    }
    ctx.setLineDash([])
    t.cells.forEach((cell, k) => {
      if (covered.has(k)) return
      const [c, r] = [k % t.columns, Math.floor(k / t.columns)]
      const [c2, r2] = spans.get(k) ?? [c, r]
      const [cx, cy] = [x + sum(widths, 0, c), y + sum(heights, 0, r)]
      const [cw, ch] = [sum(widths, c, c2 + 1), sum(heights, r, r2 + 1)]
      if (cell.background) {
        ctx.fillStyle = cell.background
        ctx.fillRect(cx, cy, cw, ch)
      }
      if (t.border && t.borderWidth > 0) {
        ctx.strokeStyle = t.border
        ctx.lineWidth = t.borderWidth
        ctx.strokeRect(cx, cy, cw, ch)
      }
      if (cell.text && cell.color) {
        const size = textSize(cell.size)
        ctx.font = fontOf(size, cell.bold)
        const lines = linesOf(cell.text)
        const box = textBox(ctx, lines, size)
        ctx.fillStyle = cell.color
        paintText(ctx, lines, aligned(cell.hAlign, cx, cw, box.width), aligned(cell.vAlign, cy, ch, box.height), size, side(cell.hAlign), box.width)
      }
      if (cell.tooltip) this.tips.push({ rect: { x: cx, y: cy, width: cw, height: ch }, text: cell.tooltip })
    })
    if (t.frame && t.frameWidth > 0) {
      ctx.strokeStyle = t.frame
      ctx.lineWidth = t.frameWidth
      ctx.strokeRect(x, y, width, height)
    }
  }
}

const side = (align: string): CanvasTextAlign => (align === 'left' || align === 'right' ? align : 'center')

/** The middle of something within a stretch. */
function aligned(align: string, from: number, length: number, own: number): number {
  if (align === 'left' || align === 'top') return from + 4 + own / 2
  if (align === 'right' || align === 'bottom') return from + length - 4 - own / 2
  return from + length / 2
}

function wrapped(ctx: Context, text: string, width: number): string[] {
  return linesOf(text).flatMap((line) => {
    const out: string[] = []
    let current = ''
    for (const word of line.split(' ')) {
      const longer = current ? `${current} ${word}` : word
      if (current && ctx.measureText(longer).width > width) {
        out.push(current)
        current = word
      } else current = longer
    }
    return [...out, current]
  })
}

/** Lets a line go on to the edge of the chart. Works in pixels. */
export function extended(
  x1: number, y1: number, x2: number, y2: number, back: boolean, on: boolean, width: number, area: { top: number; height: number },
): [number, number, number, number] {
  const [dx, dy] = [x2 - x1, y2 - y1]
  if (dx === 0 && dy === 0) return [x1, y1, x2, y2]
  /** How often the way fits until it leaves the area. */
  const reach = (x: number, y: number, dx: number, dy: number) => {
    const toX = dx > 0 ? (width - x) / dx : dx < 0 ? -x / dx : Infinity
    const toY = dy > 0 ? (area.top + area.height - y) / dy : dy < 0 ? (area.top - y) / dy : Infinity
    return Math.max(0, Math.min(toX, toY))
  }
  // Starting outside, the way to the nearer edge can end before the area
  // begins, so go on to the farther one.
  const far = (x: number, y: number, dx: number, dy: number) => {
    const inside = x >= 0 && x <= width && y >= area.top && y <= area.top + area.height
    if (inside) return reach(x, y, dx, dy)
    const size = Math.hypot(dx, dy)
    return (Math.hypot(Math.abs(x) + width, Math.abs(y) + area.top + area.height) + width) / size
  }
  const a = back ? far(x1, y1, -dx, -dy) : 0
  const b = on ? far(x2, y2, dx, dy) : 0
  return [x1 - dx * a, y1 - dy * a, x2 + dx * b, y2 + dy * b]
}

export function arrowHead(ctx: Context, x1: number, y1: number, x2: number, y2: number, width: number) {
  const angle = Math.atan2(y2 - y1, x2 - x1)
  const size = 6 + width * 2
  ctx.beginPath()
  ctx.moveTo(x2, y2)
  ctx.lineTo(x2 - size * Math.cos(angle - 0.45), y2 - size * Math.sin(angle - 0.45))
  ctx.lineTo(x2 - size * Math.cos(angle + 0.45), y2 - size * Math.sin(angle + 0.45))
  ctx.closePath()
  ctx.fill()
}
