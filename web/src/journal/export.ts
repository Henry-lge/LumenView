import { csv, stampOf } from '../table'
import type { Entry } from './store'
import type { Trade } from './trades'

const names = [
  'position', 'symbol', 'side', 'volume', 'open_time', 'open_price', 'close_time', 'close_price', 'partly_open', 'profit', 'costs', 'tags', 'note', 'comment',
] as const
const round = (x: number) => Number(x.toFixed(2))

/** The names are for programs, so they are the same in every language, as are the tags. Times are on the server's clock. */
export function exported(trades: readonly Trade[], format: 'csv' | 'json', of: { entries: Record<string, Entry> | null; tags: (x: Trade) => readonly string[]; currency: string }): string {
  const rows = trades.map((x) => ({
    position: x.position, symbol: x.symbol, side: x.side, volume: x.volume, open_time: x.openTime === null ? null : stampOf(x.openTime), open_price: x.openPrice,
    close_time: stampOf(x.closeTime), close_price: x.closePrice, partly_open: x.open, profit: round(x.profit), costs: round(x.costs),
    tags: of.tags(x), note: of.entries?.[x.position]?.note ?? '', comment: x.comment ?? '',
  }))
  if (format === 'json') return `${JSON.stringify({ currency: of.currency, clock: 'server', trades: rows }, null, 2)}\n`
  return csv(names, rows.map((r) => ({ ...r, tags: r.tags.join(' ') })))
}
