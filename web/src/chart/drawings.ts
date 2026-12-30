import type { Dash } from './api'

export const kinds = [
  'trend', 'ray', 'extended', 'arrow', 'horizontal', 'horizontalRay', 'vertical', 'channel', 'pitchfork',
  'fibonacci', 'fibExtension', 'gannFan', 'gannBox',
  'elliottImpulse', 'elliottCorrection', 'headShoulders', 'abcd', 'xabcd',
  'rectangle', 'ellipse', 'triangle', 'path', 'brush', 'position', 'text', 'callout', 'ruler',
] as const
export type Kind = (typeof kinds)[number]

/** Clicks each kind takes. 0: as many as one likes, at least 2. */
export const pointsOf: Record<Kind, number> = {
  trend: 2, ray: 2, extended: 2, arrow: 2, horizontal: 1, horizontalRay: 1, vertical: 1, channel: 3, pitchfork: 3,
  fibonacci: 2, fibExtension: 3, gannFan: 2, gannBox: 2,
  elliottImpulse: 6, elliottCorrection: 4, headShoulders: 7, abcd: 4, xabcd: 5,
  rectangle: 2, ellipse: 2, triangle: 3, path: 0, brush: 0, position: 3, text: 1, callout: 2, ruler: 2,
}
export const mostPoints = 1000
export const takesPoints = (kind: Kind, count: number) => (pointsOf[kind] ? count === pointsOf[kind] : count >= 2 && count <= mostPoints)
/** Its width is the size of the letters. */
export const hasText = (kind: Kind) => kind === 'text' || kind === 'callout'

/** Tied to time and price, so a drawing stays in place in every timeframe. */
export interface Anchor { time: number; price: number }

export interface Style { color: string; width: number; dash: Dash }

export interface Drawing extends Style {
  id: string
  kind: Kind
  points: Anchor[]
  text: string
  locked: boolean
  /** Not shown, but still there. */
  hidden?: boolean
}

export const colors = ['#4c8dff', '#089981', '#f23645', '#ff9800', '#bf52cb', '#4fc3d9', '#ebebf0', '#a0a6b2']
export const plainStyle: Style = { color: colors[0]!, width: 2, dash: 'solid' }

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const isAnchor = (x: unknown): x is Anchor => isRecord(x) && Number.isFinite(x.time) && Number.isFinite(x.price)

/** Takes what it understands: the file may come from another version. */
export function readDrawings(value: unknown): Map<string, Drawing[]> {
  const out = new Map<string, Drawing[]>()
  if (!isRecord(value)) return out
  for (const [symbol, list] of Object.entries(value)) {
    if (!Array.isArray(list)) continue
    const good = list.flatMap((d): Drawing[] => {
      if (!isRecord(d) || typeof d.id !== 'string' || !kinds.includes(d.kind as Kind)) return []
      const kind = d.kind as Kind
      if (!Array.isArray(d.points) || !takesPoints(kind, d.points.length) || !d.points.every(isAnchor)) return []
      return [{
        id: d.id, kind, points: d.points.map(({ time, price }) => ({ time, price })),
        color: typeof d.color === 'string' && /^#[0-9a-f]{6}$/i.test(d.color) ? d.color : plainStyle.color,
        width: typeof d.width === 'number' && d.width >= 1 && d.width <= 6 ? d.width : plainStyle.width,
        dash: d.dash === 'dashed' || d.dash === 'dotted' ? d.dash : 'solid',
        text: typeof d.text === 'string' ? d.text : '', locked: d.locked === true, ...(d.hidden === true && { hidden: true }),
      }]
    })
    if (good.length) out.set(symbol, good)
  }
  return out
}

interface Step { symbol: string; before: readonly Drawing[]; after: readonly Drawing[] }
const none: readonly Drawing[] = []

/** The drawings of all symbols. Every chart of a symbol shows the same ones. */
export class DrawingStore {
  private lists: Map<string, readonly Drawing[]>
  private past: Step[] = []
  private future: Step[] = []
  private listeners = new Set<() => void>()
  /** Counts changes, for React. */
  version = 0

  constructor(saved: unknown, private save: () => void) {
    this.lists = readDrawings(saved)
  }

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  snapshot = () => this.version

  of = (symbol: string): readonly Drawing[] => this.lists.get(symbol) ?? none
  get canUndo() { return this.past.length > 0 }
  get canRedo() { return this.future.length > 0 }

  /** Shows a list without a step to undo, for example while dragging. */
  preview(symbol: string, list: readonly Drawing[]) {
    if (list.length) this.lists.set(symbol, list)
    else this.lists.delete(symbol)
    this.version++
    this.listeners.forEach((f) => f())
  }

  /** `before` is what undoing brings back. */
  commit(symbol: string, after: readonly Drawing[], before = this.of(symbol)) {
    this.past.push({ symbol, before, after })
    if (this.past.length > 100) this.past.shift()
    this.future = []
    this.preview(symbol, after)
    this.save()
  }

  change(symbol: string, id: string, part: Partial<Drawing>) {
    this.commit(symbol, this.of(symbol).map((d) => (d.id === id ? { ...d, ...part } : d)))
  }

  remove(symbol: string, id: string) {
    this.commit(symbol, this.of(symbol).filter((d) => d.id !== id))
  }

  clear(symbol: string) {
    if (this.of(symbol).length) this.commit(symbol, none)
  }

  undo = () => this.travel(this.past, this.future, 'before')
  redo = () => this.travel(this.future, this.past, 'after')

  private travel(from: Step[], to: Step[], side: 'before' | 'after') {
    const step = from.pop()
    if (!step) return
    to.push(step)
    this.preview(step.symbol, step[side])
    this.save()
  }

  toJSON() {
    return Object.fromEntries(this.lists)
  }
}
