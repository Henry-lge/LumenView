import { type Context, fontOf } from './view'

const textSizes: Record<string, number> = { tiny: 9, small: 10, normal: 12, auto: 12, large: 16, huge: 22 }

/** Pine's names for sizes, or points as a number. */
export const textSize = (size: string): number => textSizes[size] ?? Math.min(60, Math.max(6, Number(size) || 12))

export const linesOf = (text: string): string[] => text.split('\n')

export function textBox(ctx: Context, lines: string[], size: number): { width: number; height: number } {
  return { width: Math.max(...lines.map((l) => ctx.measureText(l).width)), height: lines.length * size * 1.3 }
}

/** Text around a point. `align` is relative to the widest line. */
export function paintText(ctx: Context, lines: string[], x: number, y: number, size: number, align: CanvasTextAlign = 'center', width = 0) {
  ctx.textAlign = align
  ctx.textBaseline = 'middle'
  const at = align === 'left' ? x - width / 2 : align === 'right' ? x + width / 2 : x
  lines.forEach((line, i) => ctx.fillText(line, at, y + (i - (lines.length - 1) / 2) * size * 1.3))
}

export interface Mark {
  shape: string
  /** null draws the outline of nothing, so only the text. */
  color: string | null
  text: string
  textColor: string | null
  size: string
  bold?: boolean
  align?: string
}

export interface Rect { x: number; y: number; width: number; height: number }

/** Which way a speech bubble lies from its point. */
const bubbles: Record<string, [number, number]> = {
  label_down: [0, -1], label_up: [0, 1], label_left: [1, 0], label_right: [-1, 0], label_center: [0, 0],
  label_lower_left: [1, -1], label_lower_right: [-1, -1], label_upper_left: [1, 1], label_upper_right: [-1, 1],
}

/**
 * Draws a mark at a point. `side` is -1 to stay above it, 1 below and 0 on
 * it. Returns the room it takes.
 */
export function paintMark(ctx: Context, mark: Mark, x: number, y: number, side: -1 | 0 | 1): Rect {
  const size = textSize(mark.size)
  const lines = linesOf(mark.text)
  ctx.font = fontOf(size, mark.bold)
  const text = mark.text ? textBox(ctx, lines, size) : { width: 0, height: 0 }
  const align: CanvasTextAlign = mark.align === 'left' || mark.align === 'right' ? mark.align : 'center'
  const bubble = bubbles[mark.shape]

  if (bubble) {
    const [dx, dy] = bubble
    const width = text.width + size * 0.9
    const height = Math.max(text.height, size * 0.6) + size * 0.5
    const tip = mark.shape === 'label_center' ? 0 : size * 0.45
    const cx = x + dx * (width / 2 + (dy === 0 ? tip : 0))
    const cy = y + dy * (height / 2 + tip)
    const rect = { x: cx - width / 2, y: cy - height / 2, width, height }
    if (mark.color) {
      ctx.fillStyle = mark.color
      ctx.beginPath()
      ctx.roundRect(rect.x, rect.y, width, height, 3)
      if (tip) {
        // The tip starts at the edge nearest to the point.
        const ex = dy === 0 ? cx - (dx * width) / 2 : dx === 0 ? x : cx - dx * (width / 2 - tip)
        const ey = dy === 0 ? y : cy - (dy * height) / 2
        const across: [number, number] = dy === 0 ? [0, tip * 0.8] : [tip * 0.8, 0]
        ctx.moveTo(x, y)
        ctx.lineTo(ex + across[0], ey + across[1])
        ctx.lineTo(ex - across[0], ey - across[1])
        ctx.closePath()
      }
      ctx.fill()
    }
    if (mark.text && mark.textColor) {
      ctx.fillStyle = mark.textColor
      paintText(ctx, lines, cx, cy, size, align, text.width)
    }
    return rect
  }

  const none = mark.shape === 'none' || mark.shape === 'text_outline'
  const r = none ? 0 : size * 0.42
  const cy = y + side * (r + (none ? 0 : 1))
  if (!none && mark.color) paintShape(ctx, mark.shape, x, cy, r, mark.color)
  const away = side || -1
  const ty = none && side === 0 ? y : cy + away * (r + text.height / 2 + 1)
  if (mark.text && mark.textColor) {
    if (mark.shape === 'text_outline' && mark.color) {
      ctx.strokeStyle = mark.color
      ctx.lineWidth = 3
      ctx.setLineDash([])
      ctx.textAlign = 'center'
      ctx.textBaseline = 'middle'
      lines.forEach((l, i) => ctx.strokeText(l, x, ty + (i - (lines.length - 1) / 2) * size * 1.3))
    }
    ctx.fillStyle = mark.textColor
    paintText(ctx, lines, x, ty, size, align, text.width)
  }
  const top = Math.min(cy - r, mark.text ? ty - text.height / 2 : Infinity)
  const bottom = Math.max(cy + r, mark.text ? ty + text.height / 2 : -Infinity)
  const width = Math.max(2 * r, text.width)
  return { x: x - width / 2, y: top, width, height: bottom - top }
}

function paintShape(ctx: Context, shape: string, x: number, y: number, r: number, color: string) {
  ctx.fillStyle = color
  ctx.strokeStyle = color
  ctx.lineWidth = Math.max(1.5, r * 0.4)
  ctx.setLineDash([])
  ctx.beginPath()
  const path = (points: [number, number][]) => {
    points.forEach(([px, py], i) => (i ? ctx.lineTo(x + px * r, y + py * r) : ctx.moveTo(x + px * r, y + py * r)))
    ctx.closePath()
    ctx.fill()
  }
  switch (shape) {
    case 'cross':
      ctx.moveTo(x - r, y)
      ctx.lineTo(x + r, y)
      ctx.moveTo(x, y - r)
      ctx.lineTo(x, y + r)
      return ctx.stroke()
    case 'xcross':
      ctx.moveTo(x - r, y - r)
      ctx.lineTo(x + r, y + r)
      ctx.moveTo(x + r, y - r)
      ctx.lineTo(x - r, y + r)
      return ctx.stroke()
    case 'triangleup': return path([[0, -1], [1, 1], [-1, 1]])
    case 'triangledown': return path([[0, 1], [1, -1], [-1, -1]])
    case 'arrowup': return path([[0, -1], [1, 0.1], [0.4, 0.1], [0.4, 1], [-0.4, 1], [-0.4, 0.1], [-1, 0.1]])
    case 'arrowdown': return path([[0, 1], [1, -0.1], [0.4, -0.1], [0.4, -1], [-0.4, -1], [-0.4, -0.1], [-1, -0.1]])
    case 'diamond': return path([[0, -1], [1, 0], [0, 1], [-1, 0]])
    case 'square': return path([[-0.9, -0.9], [0.9, -0.9], [0.9, 0.9], [-0.9, 0.9]])
    case 'flag': return path([[-0.8, -1], [1, -1], [0.5, -0.4], [1, 0.2], [-0.5, 0.2], [-0.5, 1], [-0.8, 1]])
    case 'bell': {
      ctx.arc(x, y, r, 0, Math.PI * 2)
      ctx.fill()
      // The icon of the page, 24 units wide.
      ctx.save()
      ctx.translate(x - 0.6 * r, y - 0.6 * r)
      ctx.scale(r / 20, r / 20)
      ctx.strokeStyle = '#ffffff'
      ctx.lineWidth = 2
      ctx.lineCap = ctx.lineJoin = 'round'
      ctx.stroke(new Path2D('M10.268 21a2 2 0 0 0 3.464 0 M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326'))
      return ctx.restore()
    }
    default:
      ctx.arc(x, y, r, 0, Math.PI * 2)
      ctx.fill()
  }
}
