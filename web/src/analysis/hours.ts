// When the sessions begin and end, the same as `Hours` in the program. Free of state.

/** Minutes of a day. An end that is not after the begin is on the next day. */
export interface Times { from: number; to: number }
export interface Hours {
  /** By UTC. Without an end it lasts until London opens. */
  asia: { from: number; to: number | null }
  /** By the clock there, like New York. */
  london: Times
  newYork: Times
}
export const usualHours: Hours = { asia: { from: 0, to: null }, london: { from: 480, to: 1020 }, newYork: { from: 480, to: 1020 } }
export const hourNames = ['asia', 'london', 'newYork'] as const

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const isTime = (x: unknown): x is number => Number.isInteger(x) && (x as number) >= 0 && (x as number) < 1440
const isSpan = (x: unknown, open: boolean) => isRecord(x) && isTime(x.from) && ((open && x.to === null) || (isTime(x.to) && x.to !== x.from))
export const goodHours = (x: unknown): x is Hours => isRecord(x) && hourNames.every((k) => isSpan(x[k], k === 'asia'))
/** All or nothing, like the setup. */
export function readHours(value: unknown): Hours {
  const read = { ...usualHours, ...(isRecord(value) ? value : {}) }
  return goodHours(read) ? { asia: read.asia, london: read.london, newYork: read.newYork } : usualHours
}
export const sameHours = (a: Hours, b: Hours) => hourNames.every((k) => a[k].from === b[k].from && a[k].to === b[k].to)
