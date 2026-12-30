import type { Fill, Result } from './protocol'

/** Something a script reports now. `time` is the candle it belongs to. */
export interface Fired { time: number; title: string; message: string; fill?: Fill }

/**
 * Finds what is new in each run. A run covers the whole chart, so it also
 * repeats every alert of the past.
 */
export class AlertWatch {
  private seen = new Set<string>()
  /** The newest candle of the last run, null before the first one. */
  private newest: number | null = null

  /** The first run reports nothing: what it finds happened before. */
  next(result: Result, newest: number): Fired[] {
    const from = this.newest ?? newest
    const first = this.newest === null
    const before = this.seen
    const now = new Set<string>()
    const out: Fired[] = []
    const count = new Map<string, number>()
    const key = (...parts: unknown[]) => {
      const name = JSON.stringify(parts)
      const nth = (count.get(name) ?? 0) + 1
      count.set(name, nth)
      return `${name}${nth}`
    }
    for (const a of result.alerts) {
      if (a.time < from) continue
      const id = key(a.time, a.line, a.condition, a.title)
      // A condition can come and go until its candle is complete.
      if (!a.closed && (a.condition || a.freq === 'once_per_bar_close')) continue
      now.add(id)
      const again = a.freq === 'all' && !a.closed
      if (!first && (again || !before.has(id))) out.push({ time: a.time, title: a.title, message: a.message })
    }
    for (const fill of result.tested?.fills ?? []) {
      if (fill.time < from) continue
      const id = key('fill', fill.time, fill.label, fill.exit, fill.qty > 0)
      now.add(id)
      if (!first && !before.has(id)) out.push({ time: fill.time, title: '', message: '', fill })
    }
    // An alert of this candle can vanish on one tick and come back on the next.
    for (const id of before) if (from === newest) now.add(id)
    this.seen = now
    this.newest = newest
    return out
  }
}
