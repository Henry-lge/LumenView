import { screen } from './screen'
import { type Area, type Context, crisp, theme, type TimeView } from './view'

type Own = (index: number) => string | null

/** Draws the prices in the style of the view. `own` gives a candle another colour. */
export function paintPrices(ctx: Context, area: Area, view: TimeView, own: Own) {
  const { style } = view.look
  if (style === 'line' || style === 'area' || style === 'baseline') return paintLine(ctx, area, view, style)
  if (style === 'kagi') return paintKagi(ctx, area, view)
  if (view.spacing * screen.ratio < 2) return paintColumns(ctx, area, view, ...view.visible())
  if (style === 'bars') return paintBars(ctx, area, view, own)
  if (style === 'hollow') return paintHollow(ctx, area, view, own)
  if (style === 'pointFigure' && paintFigures(ctx, area, view, own)) return
  paintCandles(ctx, area, view, own)
}

function paintCandles(ctx: Context, area: Area, view: TimeView, own: Own) {
  const ratio = screen.ratio
  const { bars } = view
  const [from, to] = view.visible()
  // Whole pixels of the screen, so all candles look equally wide and sharp.
  const px = (v: number) => Math.round(v * ratio)
  const put = (color: string, x: number, y: number, w: number, h: number) => {
    if (color !== ctx.fillStyle) ctx.fillStyle = color
    ctx.fillRect(x / ratio, y / ratio, w / ratio, h / ratio)
  }
  const wick = Math.max(1, Math.floor(ratio))
  let body = Math.max(wick, Math.floor(view.spacing * 0.72 * ratio))
  if ((body - wick) % 2) body = Math.max(wick, body - 1)
  for (let i = from; i <= to; i++) {
    const [open, close] = [bars.open(i), bars.close(i)]
    const color = own(i) ?? (close >= open ? theme.up : theme.down)
    const left = px(view.x(i)) - (wick >> 1)
    const [high, low] = [px(area.y(bars.high(i))), px(area.y(bars.low(i)))]
    put(color, left, Math.min(high, low), wick, Math.max(1, Math.abs(low - high)))
    const [a, b] = [px(area.y(open)), px(area.y(close))]
    const [top, bottom] = [Math.min(a, b), Math.max(a, b)]
    put(color, left - (body - wick) / 2, top, body, Math.max(wick, bottom - top))
  }
}

/** Filled if it fell since its open. The colour compares with the close before. */
function paintHollow(ctx: Context, area: Area, view: TimeView, own: Own) {
  const { bars } = view
  const [from, to] = view.visible()
  const half = Math.max(0.5, view.spacing * 0.36)
  ctx.lineWidth = 1
  for (let i = from; i <= to; i++) {
    const [open, close] = [bars.open(i), bars.close(i)]
    const color = own(i) ?? (close >= (i ? bars.close(i - 1) : open) ? theme.up : theme.down)
    const x = crisp(view.x(i))
    const [a, b] = [crisp(area.y(open)), crisp(area.y(close))]
    const [top, bottom] = [Math.min(a, b), Math.max(a, b)]
    const [high, low] = [area.y(bars.high(i)), area.y(bars.low(i))]
    ctx.strokeStyle = ctx.fillStyle = color
    ctx.beginPath()
    ctx.moveTo(x, Math.min(high, low))
    ctx.lineTo(x, top)
    ctx.moveTo(x, bottom)
    ctx.lineTo(x, Math.max(high, low))
    ctx.stroke()
    const left = crisp(view.x(i) - half)
    const width = Math.max(1, 2 * Math.round(half))
    if (close < open || width < 3) ctx.fillRect(left, top, width, Math.max(1, bottom - top))
    ctx.strokeRect(left, top, width, bottom - top)
  }
}

/** A line from low to high, the open to its left and the close to its right. */
function paintBars(ctx: Context, area: Area, view: TimeView, own: Own) {
  const { bars } = view
  const [from, to] = view.visible()
  const half = view.spacing * 0.36
  ctx.lineWidth = Math.min(2, Math.max(1, Math.floor(view.spacing / 8)))
  for (let i = from; i <= to; i++) {
    const [open, close] = [crisp(area.y(bars.open(i))), crisp(area.y(bars.close(i)))]
    const x = crisp(view.x(i))
    ctx.strokeStyle = own(i) ?? (bars.close(i) >= bars.open(i) ? theme.up : theme.down)
    ctx.beginPath()
    ctx.moveTo(x, area.y(bars.high(i)))
    ctx.lineTo(x, area.y(bars.low(i)))
    ctx.moveTo(x - half, open)
    ctx.lineTo(x, open)
    ctx.moveTo(x, close)
    ctx.lineTo(x + half, close)
    ctx.stroke()
  }
}

/** The closes. */
function paintLine(ctx: Context, area: Area, view: TimeView, style: 'line' | 'area' | 'baseline') {
  const { bars } = view
  const [from, to] = view.visible()
  if (to < from) return
  const line = new Path2D()
  const first = Math.max(0, from - 1)
  const last = Math.min(bars.length - 1, to + 1)
  for (let i = first; i <= last; i++) line.lineTo(view.x(i), area.y(bars.close(i)))
  const under = (base: number) => {
    const path = new Path2D(line)
    path.lineTo(view.x(last), base)
    path.lineTo(view.x(first), base)
    path.closePath()
    return path
  }
  ctx.save()
  ctx.lineWidth = 2
  ctx.lineJoin = 'round'
  const bottom = area.top + area.height
  if (style === 'baseline') {
    const base = area.top + area.height / 2
    for (const [top, height, over] of [[area.top, base - area.top, true], [base, bottom - base, false]] as const) {
      const color = over !== area.inverted ? theme.up : theme.down
      ctx.save()
      ctx.beginPath()
      ctx.rect(0, top, view.width, height)
      ctx.clip()
      ctx.fillStyle = `${color}26`
      ctx.fill(under(base))
      ctx.strokeStyle = color
      ctx.stroke(line)
      ctx.restore()
    }
    ctx.strokeStyle = theme.crosshair
    ctx.lineWidth = 1
    ctx.setLineDash([4, 4])
    ctx.beginPath()
    ctx.moveTo(0, crisp(base))
    ctx.lineTo(view.width, crisp(base))
    ctx.stroke()
  } else {
    if (style === 'area') {
      const shade = ctx.createLinearGradient(0, area.top, 0, bottom)
      shade.addColorStop(0, `${theme.accent}52`)
      shade.addColorStop(1, `${theme.accent}05`)
      ctx.fillStyle = shade
      ctx.fill(under(bottom))
    }
    ctx.strokeStyle = theme.accent
    ctx.stroke(line)
  }
  ctx.restore()
}

/** Upright lines, joined where they turn. Thick once the price is above the turn before. */
function paintKagi(ctx: Context, area: Area, view: TimeView) {
  const { bars, strokes } = view
  const [from, to] = view.visible()
  ctx.save()
  ctx.lineCap = 'square'
  const draw = (thick: boolean, x1: number, y1: number, x2: number, y2: number) => {
    ctx.strokeStyle = thick ? theme.up : theme.down
    ctx.lineWidth = thick ? 3 : 1.5
    ctx.beginPath()
    ctx.moveTo(x1, y1)
    ctx.lineTo(x2, y2)
    ctx.stroke()
  }
  for (let i = from; i <= to; i++) {
    const { thick, turn } = strokes[i]!
    const x = view.x(i)
    const [open, close] = [area.y(bars.open(i)), area.y(bars.close(i))]
    if (i > 0) draw(thick, view.x(i - 1), open, x, open)
    if (Number.isFinite(turn)) {
      draw(thick, x, open, x, area.y(turn))
      draw(!thick, x, area.y(turn), x, close)
    } else draw(thick, x, open, x, close)
  }
  ctx.restore()
}

/** X for rising columns, O for falling ones. Returns false if the boxes are too small for that. */
function paintFigures(ctx: Context, area: Area, view: TimeView, own: Own): boolean {
  const { bars } = view
  const { box } = view
  const [from, to] = view.visible()
  if (to < from) return true
  const tall = Math.abs(area.y(bars.low(to)) - area.y(bars.low(to) + box))
  if (view.spacing < 5 || tall < 4) return false
  const wide = view.spacing * 0.38
  ctx.lineWidth = 1.5
  for (let i = from; i <= to; i++) {
    const rises = bars.close(i) >= bars.open(i)
    const x = view.x(i)
    ctx.strokeStyle = own(i) ?? (rises ? theme.up : theme.down)
    ctx.beginPath()
    const count = Math.round((bars.high(i) - bars.low(i)) / box)
    for (let k = 0; k < count; k++) {
      const [a, b] = [area.y(bars.low(i) + k * box), area.y(bars.low(i) + (k + 1) * box)]
      if (Math.max(a, b) < area.top || Math.min(a, b) > area.top + area.height) continue
      const y = (a + b) / 2
      const high = Math.abs(a - b) * 0.42
      if (rises) {
        ctx.moveTo(x - wide, y - high)
        ctx.lineTo(x + wide, y + high)
        ctx.moveTo(x + wide, y - high)
        ctx.lineTo(x - wide, y + high)
      } else {
        ctx.moveTo(x + wide, y)
        ctx.ellipse(x, y, wide, high, 0, 0, Math.PI * 2)
      }
    }
    ctx.stroke()
  }
  return true
}

/** When many candles share a pixel, one bar for all of them. */
function paintColumns(ctx: Context, area: Area, view: TimeView, from: number, to: number) {
  const ratio = screen.ratio
  const { bars } = view
  let i = from
  while (i <= to) {
    const column = Math.round(view.x(i) * ratio)
    const open = bars.open(i)
    let high = bars.high(i)
    let low = bars.low(i)
    let close = bars.close(i)
    for (i++; i <= to && Math.round(view.x(i) * ratio) === column; i++) {
      high = Math.max(high, bars.high(i))
      low = Math.min(low, bars.low(i))
      close = bars.close(i)
    }
    ctx.fillStyle = close >= open ? theme.up : theme.down
    const [a, b] = [area.y(high), area.y(low)]
    ctx.fillRect(column / ratio, Math.min(a, b), 1 / ratio, Math.max(1 / ratio, Math.abs(b - a)))
  }
}

/** Tick volume along the lower edge. */
export function paintVolume(ctx: Context, area: Area, view: TimeView, share: number) {
  const { bars } = view
  const [from, to] = view.visible()
  let most = 0
  for (let i = from; i <= to; i++) most = Math.max(most, bars.volume(i))
  if (most <= 0) return
  const ratio = screen.ratio
  const width = Math.max(1, Math.floor(view.spacing * 0.72 * ratio)) / ratio
  const left = (i: number) => Math.round((view.x(i) - width / 2) * ratio) / ratio
  const bottom = area.top + area.height
  for (const rising of [true, false]) {
    ctx.fillStyle = rising ? theme.upVolume : theme.downVolume
    let i = from
    while (i <= to) {
      const x = left(i)
      // Of candles that share a pixel, only the busiest shows.
      let busiest = i
      for (i++; i <= to && left(i) === x; i++) if (bars.volume(i) > bars.volume(busiest)) busiest = i
      if (bars.close(busiest) >= bars.open(busiest) !== rising) continue
      const height = (bars.volume(busiest) / most) * area.height * share
      ctx.fillRect(x, bottom - height, width, height)
    }
  }
}
