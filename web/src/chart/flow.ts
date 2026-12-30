import type { Bars } from './api'
import { BarStore } from './bars'
import type { Derived } from './derive'
import { type Area, type Context, crisp, fontOf, theme, type TimeView } from './view'

// Styles that need more than the candles: what happened at each price.

export interface PrintRow { price: number; up: number; down: number; imbalance: 'buy' | 'sell' | null }
/** Ticks at each price of a candle. */
export interface Print { time: number; rows: PrintRow[]; delta: number; ticks: number }
/** The half hours of a day at each price. */
export interface ProfileDay {
  from: number
  to: number
  bottom: number
  step: number
  rows: number[][]
  poc: number
  vah: number
  val: number
  balanceHigh: number
  balanceLow: number
  singlePrints: { top: number; bottom: number }[]
}
export interface TickBar { time: number; open: number; high: number; low: number; close: number; ticks: number }

export type Flow =
  | { kind: 'ticks'; bars: TickBar[] }
  | { kind: 'footprint'; bars: Print[]; step: number }
  | { kind: 'marketProfile'; days: ProfileDay[] }

/** Below this width the numbers of a candle have no room. */
const narrowest = 62
/** Below the candles of a footprint: their delta and ticks. */
export const footHeight = 45

export const showsPrints = (flow: Flow | null, view: TimeView): flow is Extract<Flow, { kind: 'footprint' }> =>
  flow?.kind === 'footprint' && view.look.style === 'footprint' && view.spacing >= narrowest
export const showsProfile = (flow: Flow | null, view: TimeView, step: number): flow is Extract<Flow, { kind: 'marketProfile' }> =>
  flow?.kind === 'marketProfile' && view.look.style === 'marketProfile' && (day / step) * view.spacing >= 90

export const day = 86_400_000

/** Bars of ticks beside the candles they lie in. */
export function tickBars(all: readonly TickBar[], real: Bars): Derived | null {
  if (real.length === 0) return null
  const list = all.filter((b) => b.time >= real.time(0))
  if (list.length === 0) return null
  const at = list.map((b) => real.find(b.time))
  const bars = new BarStore()
  bars.fill(list.flatMap((b) => [b.time, b.open, b.high, b.low, b.close, b.ticks]))
  // Each holds the candles up to the one in which the next begins.
  return { bars, source: list.map((_, i) => (i + 1 < list.length ? Math.max(at[i]!, at[i + 1]! - 1) : real.length - 1)), strokes: [], begin: at[0]! }
}

const alpha = (color: string, part: number) => color + Math.round(Math.min(1, Math.max(0, part)) * 255).toString(16).padStart(2, '0')
const signed = (n: number) => (n > 0 ? `+${n}` : n < 0 ? `−${-n}` : '0')

/** A thin candle, and right of it the ticks down and up at each price. */
export function paintPrints(ctx: Context, area: Area, view: TimeView, flow: { bars: Print[]; step: number }, own: (i: number) => string | null) {
  const { bars, spacing } = view
  const [from, to] = view.visible()
  const seen = new Map<number, Print>()
  for (const p of flow.bars) seen.set(p.time, p)
  let most = 1
  for (let i = from; i <= to; i++) for (const r of seen.get(bars.time(i))?.rows ?? []) most = Math.max(most, r.up + r.down)
  const size = Math.min(11, Math.floor(Math.abs(area.y(0) - area.y(flow.step)) - 3), Math.floor(spacing / 8))
  ctx.textBaseline = 'middle'
  for (let i = from; i <= to; i++) {
    const left = view.x(i) - spacing / 2
    const [open, close] = [bars.open(i), bars.close(i)]
    ctx.fillStyle = own(i) ?? (close >= open ? theme.up : theme.down)
    const [high, low] = [area.y(bars.high(i)), area.y(bars.low(i))]
    ctx.fillRect(left + 7.5, Math.min(high, low), 1, Math.max(1, Math.abs(low - high)))
    const [a, b] = [area.y(open), area.y(close)]
    ctx.fillRect(left + 5, Math.min(a, b), 6, Math.max(1, Math.abs(b - a)))

    const print = seen.get(bars.time(i))
    if (!print) continue
    const [x, width] = [left + 17, spacing - 22]
    const busiest = print.rows.reduce((m, r) => (r.up + r.down > m.up + m.down ? r : m), print.rows[0]!)
    for (const r of print.rows) {
      const [y1, y2] = [area.y(r.price), area.y(r.price + flow.step)]
      const [top, height] = [Math.min(y1, y2) + 0.75, Math.max(1, Math.abs(y2 - y1) - 1.5)]
      ctx.fillStyle = alpha(r.up >= r.down ? theme.up : theme.down, 0.12 + (0.3 * (r.up + r.down)) / most)
      ctx.fillRect(x, top, width, height)
      if (r === busiest) {
        ctx.strokeStyle = theme.warn
        ctx.lineWidth = 1
        ctx.strokeRect(x + 0.5, top + 0.5, width - 1, height - 1)
      }
      if (size < 7) continue
      const middle = x + width / 2
      const put = (text: number, at: number, align: CanvasTextAlign, strong: string | null) => {
        ctx.font = fontOf(size, strong !== null)
        ctx.fillStyle = strong ?? theme.bright
        ctx.textAlign = align
        ctx.fillText(String(text), at, top + height / 2 + 0.5)
      }
      put(r.down, middle - 6, 'right', r.imbalance === 'sell' ? theme.down : null)
      put(r.up, middle + 6, 'left', r.imbalance === 'buy' ? theme.up : null)
    }
  }
}

/** What each candle comes to, on a strip of its own at the bottom. */
export function paintFoot(ctx: Context, area: Area, view: TimeView, flow: { bars: Print[] }, ticks: string) {
  const top = area.top + area.height - footHeight
  ctx.fillStyle = theme.background
  ctx.fillRect(0, top, view.width, footHeight)
  ctx.strokeStyle = theme.line
  ctx.lineWidth = 1
  ctx.beginPath()
  ctx.moveTo(0, crisp(top))
  ctx.lineTo(view.width, crisp(top))
  ctx.stroke()
  const seen = new Map(flow.bars.map((p) => [p.time, p]))
  const [from, to] = view.visible()
  ctx.textBaseline = 'middle'
  for (let i = from; i <= to; i++) {
    const print = seen.get(view.bars.time(i))
    if (!print) continue
    const x = view.x(i) + 6
    ctx.font = fontOf(11)
    const [mark, value] = ['Δ ', signed(print.delta)]
    const first = ctx.measureText(mark).width
    ctx.font = fontOf(11, true)
    const start = x - (first + ctx.measureText(value).width) / 2
    ctx.textAlign = 'left'
    ctx.fillStyle = print.delta > 0 ? theme.up : print.delta < 0 ? theme.down : theme.text
    ctx.fillText(value, start + first, top + 14)
    ctx.font = fontOf(11)
    ctx.fillStyle = theme.text
    ctx.fillText(mark, start, top + 14)
    ctx.textAlign = 'center'
    ctx.fillText(`${print.ticks} ${ticks}`, x, top + 31)
  }
}

/** A to Z for the half hours until 13:00, a to v after. */
export const letterOf = (half: number) => String.fromCharCode(half < 26 ? 65 + half : 71 + half)

/** The letters begin this far from where the day does. */
export const profileLeft = 24

export function paintProfile(ctx: Context, area: Area, view: TimeView, days: readonly ProfileDay[], words: { single: string }) {
  for (const d of days) {
    const left = view.x(view.indexOf(d.from)) - view.spacing / 2
    const right = Math.max(left + 90, view.x(view.indexOf(d.to)) - view.spacing / 2)
    if (right < 0 || left > view.width) continue
    const [x, end] = [left + profileLeft, right - 6]
    const row = Math.abs(area.y(d.bottom) - area.y(d.bottom + d.step))
    const longest = Math.max(1, ...d.rows.map((r) => r.length))
    const pitch = Math.min(10, (end - x - 4) / longest)
    const size = Math.min(11, Math.floor(row), Math.floor(pitch * 1.35))
    const letters = size >= 7
    const yOf = (price: number) => area.y(price)
    const box = (bottom: number, top: number): [number, number] => {
      const [a, b] = [yOf(top), yOf(bottom)]
      return [Math.min(a, b), Math.abs(b - a)]
    }
    ctx.fillStyle = theme.accent
    const [high, low] = [yOf(d.balanceHigh), yOf(d.balanceLow)]
    ctx.fillRect(left + 15, Math.min(high, low), 3, Math.max(2, Math.abs(low - high)))

    const busiest = Math.floor((d.poc - d.bottom) / d.step + 1e-6)
    const [pocTop, pocHeight] = box(d.bottom + busiest * d.step, d.bottom + (busiest + 1) * d.step)
    ctx.fillStyle = alpha(theme.warn, 0.2)
    ctx.fillRect(x, pocTop, end - x, pocHeight)
    for (const s of d.singlePrints) {
      const [top, height] = box(s.bottom, s.top)
      ctx.fillStyle = alpha(purple, 0.5)
      ctx.fillRect(x - 2, top, Math.max(6, pitch + 4), height)
    }

    ctx.textAlign = 'center'
    ctx.textBaseline = 'middle'
    ctx.font = `${size}px ${mono}`
    d.rows.forEach((row, r) => {
      const price = d.bottom + (r + 0.5) * d.step
      const inside = price > d.val && price < d.vah
      ctx.fillStyle = r === busiest ? theme.warn : inside ? theme.bright : theme.text
      const y = yOf(price)
      if (y < area.top - 20 || y > area.top + area.height + 20) return
      row.forEach((half, k) => {
        if (letters) ctx.fillText(letterOf(half), x + (k + 0.5) * pitch, y + 0.5)
        else ctx.fillRect(x + k * pitch, y - rowHeight(d, area) / 2 + 0.5, Math.max(0.5, pitch - (pitch > 3 ? 1 : 0)), Math.max(1, rowHeight(d, area) - 1))
      })
    })

    ctx.strokeStyle = theme.text
    ctx.lineWidth = 1
    ctx.setLineDash([4, 3])
    ctx.beginPath()
    for (const price of [d.vah, d.val]) {
      ctx.moveTo(x, crisp(yOf(price)))
      ctx.lineTo(end, crisp(yOf(price)))
    }
    ctx.stroke()
    ctx.setLineDash([])
    // A word needs room beside the letters.
    if (end - x < 150) continue
    ctx.font = fontOf(11)
    const name = (text: string, y: number, color: string) => {
      ctx.textAlign = 'right'
      ctx.lineJoin = 'round'
      ctx.lineWidth = 3
      ctx.strokeStyle = theme.background
      ctx.strokeText(text, end - 11, y)
      ctx.fillStyle = color
      ctx.fillText(text, end - 11, y)
    }
    name('VAH', yOf(d.vah) - 14, theme.text)
    name('VAL', yOf(d.val) + 8, theme.text)
    ctx.fillStyle = theme.warn
    ctx.fillText('POC', end - 11, pocTop + pocHeight / 2)
    const s = d.singlePrints.at(-1)
    if (s && letters) {
      ctx.textAlign = 'left'
      ctx.fillStyle = purple
      ctx.fillText(words.single, x + pitch + 12, yOf((s.top + s.bottom) / 2) + 0.5)
    }
  }
}

const rowHeight = (d: ProfileDay, area: Area) => Math.abs(area.y(d.bottom) - area.y(d.bottom + d.step))
const purple = '#ba55c9'
const mono = '"JetBrains Mono", ui-monospace, Menlo, Consolas, monospace'
