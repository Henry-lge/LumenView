import type { Bar } from '../api'

// Which symbols the cards compare with, and what they work out from candles.

const usual = ['EURUSD', 'GBPUSD', 'AUDUSD', 'USDJPY', 'USDCHF', 'XAUUSD', 'US500']
const others = ['DXY', 'USDX', 'NZDUSD', 'USDCAD', 'EURJPY', 'EURGBP', 'XAGUSD', 'NAS100', 'US30', 'GER40', 'UK100', 'BTCUSD', 'ETHUSD']
const close: Record<string, string[]> = {
  EURUSD: ['GBPUSD'], GBPUSD: ['EURUSD'], AUDUSD: ['NZDUSD'], NZDUSD: ['AUDUSD'], USDJPY: ['EURJPY'], USDCHF: ['EURUSD'], USDCAD: ['AUDUSD'],
  XAUUSD: ['XAGUSD'], XAGUSD: ['XAUUSD'], US500: ['NAS100', 'US30'], NAS100: ['US500'], US30: ['US500'], GER40: ['US500'], BTCUSD: ['ETHUSD'], ETHUSD: ['BTCUSD'],
}

/** Brokers put something behind the usual names, such as `EURUSD.a`. */
export function finder(names: Iterable<string>): (usual: string) => string | null {
  const all = [...names]
  return (name) => all.find((n) => n === name) ?? all.find((n) => n.startsWith(name) && !/^[A-Z]/i.test(n.slice(name.length))) ?? null
}
type Find = ReturnType<typeof finder>

const known = (find: Find, names: string[], but: string) => [...new Set(names.flatMap((n) => find(n) ?? []))].filter((n) => n !== but)

/** The symbol of the chart first, then the usual ones. */
export const compared = (symbol: string, find: Find): string[] => [symbol, ...known(find, usual, symbol)].slice(0, 7)

export const choices = (symbol: string, find: Find): string[] => known(find, [...usual, ...others], symbol)

/** The one that a symbol is usually compared with. The index of the dollar moves with all of its pairs. */
export function partnerOf(symbol: string, find: Find, dollar: boolean): string | null {
  const plain = Object.keys(close).find((n) => symbol.startsWith(n))
  const first = dollar && symbol.includes('USD') ? ['DXY', 'USDX'] : []
  return known(find, [...first, ...(plain ? close[plain]! : []), 'EURUSD', 'GBPUSD'], symbol)[0] ?? null
}

export interface Hour { hour: number; now: number | null; usual: number | null }

/** The ticks of each hour of the newest day, against the same hour of the 20 days before. From candles of an hour, ascending. */
export function hoursOf(bars: Bar[]): Hour[] {
  const day = (b: Bar) => Math.floor(b.time / 86_400)
  const last = bars.at(-1)
  if (!last) return []
  const today = day(last)
  const before = [...new Set(bars.map(day))].filter((d) => d < today).slice(-20)
  const at = (b: Bar) => Math.floor((b.time % 86_400) / 3600)
  return Array.from({ length: 24 }, (_, hour) => {
    const old = bars.filter((b) => at(b) === hour && before.includes(day(b)))
    return { hour, now: bars.find((b) => day(b) === today && at(b) === hour)?.volume ?? null, usual: old.length ? old.reduce((sum, b) => sum + b.volume, 0) / old.length : null }
  })
}
