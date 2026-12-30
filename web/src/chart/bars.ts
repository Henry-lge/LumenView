import type { Bar } from '../api'
import { barFields, type Bars } from './api'

/**
 * Candles in one array of numbers. That takes 48 bytes per candle, about a
 * third of an object, and leaves nothing for the garbage collector to visit.
 */
export class BarStore implements Bars {
  private data = new Float64Array(0)
  length = 0

  time = (i: number) => this.data[i * barFields]!
  open = (i: number) => this.data[i * barFields + 1]!
  high = (i: number) => this.data[i * barFields + 2]!
  low = (i: number) => this.data[i * barFields + 3]!
  close = (i: number) => this.data[i * barFields + 4]!
  volume = (i: number) => this.data[i * barFields + 5]!

  find(time: number): number {
    let low = 0
    let high = this.length
    while (low < high) {
      const middle = (low + high) >> 1
      if (this.time(middle) <= time) low = middle + 1
      else high = middle
    }
    return low - 1
  }

  packed(): Float64Array<ArrayBuffer> {
    return this.data.slice(0, this.length * barFields)
  }

  /** Replaces everything, `barFields` numbers per bar. */
  fill(rows: ArrayLike<number>) {
    this.data = Float64Array.from(rows)
    this.length = this.data.length / barFields
  }

  clear() {
    this.data = new Float64Array(0)
    this.length = 0
  }

  /** Puts older candles in front. Returns how many were new. */
  prepend(bars: readonly Bar[]): number {
    const first = this.length ? this.time(0) : Infinity
    const older = bars.filter((b) => b.time * 1000 < first)
    if (older.length === 0) return 0
    const next = new Float64Array((older.length + this.length + 64) * barFields)
    next.set(this.data.subarray(0, this.length * barFields), older.length * barFields)
    this.data = next
    this.length += older.length
    older.forEach((b, i) => this.write(i, b))
    return older.length
  }

  /** Takes over new and changed candles. Returns how many came after the last one. */
  merge(bars: readonly Bar[]): number {
    let added = 0
    for (const bar of bars) {
      const time = bar.time * 1000
      const at = this.find(time)
      if (at >= 0 && this.time(at) === time) {
        this.write(at, bar)
        continue
      }
      // Older than everything loaded: that is up to the paging.
      if (at < 0 && this.length > 0) continue
      this.reserve(this.length + 1)
      const to = at + 1
      this.data.copyWithin((to + 1) * barFields, to * barFields, this.length * barFields)
      this.length++
      this.write(to, bar)
      if (to === this.length - 1) added++
    }
    return added
  }

  private write(i: number, b: Bar) {
    const at = i * barFields
    const d = this.data
    d[at] = b.time * 1000
    d[at + 1] = b.open
    d[at + 2] = b.high
    d[at + 3] = b.low
    d[at + 4] = b.close
    d[at + 5] = b.volume
  }

  private reserve(count: number) {
    if (count * barFields <= this.data.length) return
    const next = new Float64Array(Math.ceil(count * 1.25 + 64) * barFields)
    next.set(this.data)
    this.data = next
  }
}
