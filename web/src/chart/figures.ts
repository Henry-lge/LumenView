// The shape of the drawings that consist of more than a line or a box.
// Everything here is in pixels, so it also tells what the pointer touches.

import { price as format } from '../format'
import type { Drawing } from './drawings'
import { extended } from './study'
import { type Area, crisp, type TimeView } from './view'

export type Dot = [number, number]
export type Stroke = [number, number, number, number]

export interface Figure {
  strokes: Stroke[]
  /** Thin lines that belong to it but cannot be taken. */
  faint?: Stroke[]
  /** Filled in a colour, by default that of the drawing. `inside`: can be taken there. */
  fills?: { dots: Dot[]; color?: string; inside?: boolean }[]
  texts?: { x: number; y: number; text: string; color?: string; align?: CanvasTextAlign }[]
  /** Colours for single strokes. */
  colors?: string[]
}

export const levels: [number, string][] = [
  [0, '#a0a6b2'], [0.236, '#f23645'], [0.382, '#ff9800'], [0.5, '#089981'], [0.618, '#4fc3d9'], [0.786, '#4c8dff'], [1, '#a0a6b2'], [1.618, '#bf52cb'],
]
const further: [number, string][] = [...levels.filter(([l]) => l !== 0.236 && l !== 0.786), [2, '#f23645'], [2.618, '#ff9800']]
/** Price for time: 1/2 rises half as fast as the line through both points. */
const fan: [string, number, string][] = [
  ['1/8', 1 / 8, '#a0a6b2'], ['1/4', 1 / 4, '#4c8dff'], ['1/3', 1 / 3, '#4fc3d9'], ['1/2', 1 / 2, '#089981'], ['1/1', 1, '#ebebf0'],
  ['2/1', 2, '#ff9800'], ['3/1', 3, '#f23645'], ['4/1', 4, '#bf52cb'], ['8/1', 8, '#a0a6b2'],
]
const parts = [0, 0.25, 0.382, 0.5, 0.618, 0.75, 1]

const middle = (a: Dot, b: Dot): Dot => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2]
const chain = (dots: Dot[]): Stroke[] => dots.slice(1).map((d, i) => [...dots[i]!, ...d])

/** Names at the points of a chain, on the outer side of each turn. */
function names(dots: Dot[], words: string[]) {
  return dots.flatMap(([x, y], i) => {
    if (!words[i]) return []
    const beside = [dots[i - 1], dots[i + 1]].filter((d) => d !== undefined)
    const above = beside.reduce((sum, d) => sum + d[1] - y, 0) >= 0
    return [{ x, y: y + (above ? -14 : 14), text: words[i]!, align: 'center' as const }]
  })
}

/** How far one leg went compared to another. */
const ratio = (d: Drawing, [a, b]: [number, number], [c, e]: [number, number]) => {
  const p = d.points.map((x) => x.price)
  const whole = Math.abs(p[b]! - p[a]!)
  return whole > 0 ? format(Math.abs(p[e]! - p[c]!) / whole, 3) : ''
}
const between = (a: Dot, b: Dot, text: string) => ({ x: middle(a, b)[0], y: middle(a, b)[1] - 9, text, align: 'center' as const })

/** null for the kinds that `tools.ts` draws itself. */
export function figureOf(d: Drawing, dots: Dot[], area: Area, view: TimeView): Figure | null {
  const [a, b, c] = dots as [Dot, Dot, Dot]
  const on = (from: Dot, to: Dot): Stroke => extended(...from, ...to, false, true, view.width, area)
  switch (d.kind) {
    case 'horizontalRay':
      return { strokes: [[a[0], crisp(a[1]), Math.max(a[0], view.width), crisp(a[1])]] }
    case 'pitchfork': {
      const m = middle(b, c)
      const [dx, dy] = [m[0] - a[0], m[1] - a[1]]
      if (dx === 0 && dy === 0) return { strokes: [[...b, ...c]] }
      const [upper, lower] = [b, c].map((p) => on(p, [p[0] + dx, p[1] + dy])) as [Stroke, Stroke]
      return {
        strokes: [on(a, m), upper, lower, [...b, ...c]],
        fills: [{ dots: [[upper[0], upper[1]], [upper[2], upper[3]], [lower[2], lower[3]], [lower[0], lower[1]]] }],
      }
    }
    case 'fibExtension': {
      const [p, q, r] = d.points.map((x) => x.price) as [number, number, number]
      const left = Math.min(...dots.map((x) => x[0]))
      const right = Math.max(...dots.map((x) => x[0]), left + 40)
      const rows = further.map(([level, color]) => {
        const price = r + (q - p) * level
        return { level, color, price, y: area.y(price) }
      })
      return {
        strokes: rows.map(({ y }) => [left, crisp(y), right, crisp(y)]), colors: rows.map((x) => x.color), faint: chain(dots),
        texts: rows.map((x) => ({ x: left + 4, y: x.y - 8, text: `${format(x.level, 3)}  ${format(x.price, view.market.digits)}`, color: x.color })),
      }
    }
    case 'gannFan': {
      const [dx, dy] = [b[0] - a[0], b[1] - a[1]]
      if (dx === 0) return { strokes: [[...a, ...b]] }
      const rays = fan.map(([, k]) => on(a, k > 1 ? [a[0] + dx / k, b[1]] : [b[0], a[1] + dy * k]))
      return {
        strokes: rays, colors: fan.map((f) => f[2]),
        texts: fan.map(([text, k, color]) => ({ x: (k > 1 ? a[0] + dx / k : b[0]) + 4, y: k > 1 ? b[1] : a[1] + dy * k, text, color })),
      }
    }
    case 'gannBox': {
      const x = (k: number) => a[0] + (b[0] - a[0]) * k
      const y = (k: number) => a[1] + (b[1] - a[1]) * k
      const [left, top] = [Math.min(a[0], b[0]), Math.min(a[1], b[1])]
      return {
        strokes: parts.flatMap((k): Stroke[] => [[crisp(x(k)), a[1], crisp(x(k)), b[1]], [a[0], crisp(y(k)), b[0], crisp(y(k))]]),
        faint: [[...a, ...b], [a[0], b[1], b[0], a[1]]],
        fills: [{ dots: [a, [b[0], a[1]], b, [a[0], b[1]]], inside: true }],
        texts: parts.flatMap((k) => [
          { x: left - 5, y: y(k), text: format(k, 3), align: 'right' as const }, { x: x(k), y: top - 9, text: format(k, 3), align: 'center' as const },
        ]),
      }
    }
    case 'elliottImpulse': return { strokes: chain(dots), texts: names(dots, ['(0)', '(1)', '(2)', '(3)', '(4)', '(5)']) }
    case 'elliottCorrection': return { strokes: chain(dots), texts: names(dots, ['(0)', '(A)', '(B)', '(C)']) }
    case 'headShoulders': {
      const neck = dots[2]![0] === dots[4]![0] ? [] : [extended(...dots[2]!, ...dots[4]!, true, true, view.width, area)]
      const n = names(dots, ['', 'S', '', 'K', '', 'S', ''])
      return { strokes: chain(dots), faint: neck, fills: [1, 3, 5].map((i) => ({ dots: [dots[i - 1]!, dots[i]!, dots[i + 1]!] })), texts: n }
    }
    case 'abcd': return {
      strokes: chain(dots), faint: [[...a, ...c], [...b, ...dots[3]!]],
      texts: [...names(dots, ['A', 'B', 'C', 'D']), between(a, c, ratio(d, [0, 1], [1, 2])), between(b, dots[3]!, ratio(d, [1, 2], [2, 3]))],
    }
    case 'xabcd': {
      const [x, a, b, c, e] = dots as [Dot, Dot, Dot, Dot, Dot]
      return {
        strokes: chain(dots), faint: [[...x, ...b], [...a, ...c], [...b, ...e], [...x, ...e]],
        fills: [{ dots: [x, a, b] }, { dots: [b, c, e] }],
        texts: [
          ...names(dots, ['X', 'A', 'B', 'C', 'D']), between(x, b, ratio(d, [0, 1], [1, 2])), between(a, c, ratio(d, [1, 2], [2, 3])),
          between(b, e, ratio(d, [2, 3], [3, 4])), between(x, e, ratio(d, [0, 1], [1, 4])),
        ],
      }
    }
    case 'triangle': return { strokes: chain([a, b, c, a]), fills: [{ dots: [a, b, c], inside: true }] }
    case 'ellipse': {
      const [m, rx, ry] = [middle(a, b), Math.abs(b[0] - a[0]) / 2, Math.abs(b[1] - a[1]) / 2]
      const ring = Array.from({ length: 65 }, (_, i): Dot => [m[0] + rx * Math.cos((i * Math.PI) / 32), m[1] + ry * Math.sin((i * Math.PI) / 32)])
      return { strokes: chain(ring), fills: [{ dots: ring, inside: true }] }
    }
    case 'path': case 'brush': return { strokes: chain(dots) }
    default: return null
  }
}

/** Whether a place lies inside a shape. */
export function inside(x: number, y: number, dots: Dot[]): boolean {
  let within = false
  for (let i = 0, k = dots.length - 1; i < dots.length; k = i++) {
    const [[x1, y1], [x2, y2]] = [dots[i]!, dots[k]!]
    if (y1 > y !== y2 > y && x < ((x2 - x1) * (y - y1)) / (y2 - y1) + x1) within = !within
  }
  return within
}
