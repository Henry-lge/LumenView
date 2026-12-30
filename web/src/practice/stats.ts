import type { Closed } from './book'

export interface Stats {
  trades: number
  profit: number
  /** Share of the trades that earned something. */
  won: number | null
  /** What was won per what was lost. null without a loss. */
  factor: number | null
  average: number | null
  /** The largest way down from a high of the balance. */
  drawdown: number
}

export function statsOf(closed: Pick<Closed, 'profit'>[]): Stats {
  let [sum, high, drawdown, gains, losses, won] = [0, 0, 0, 0, 0, 0]
  for (const { profit } of closed) {
    sum += profit
    high = Math.max(high, sum)
    drawdown = Math.max(drawdown, high - sum)
    if (profit > 0) [gains, won] = [gains + profit, won + 1]
    else losses -= profit
  }
  const trades = closed.length
  return { trades, profit: sum, won: trades ? won / trades : null, factor: losses ? gains / losses : null, average: trades ? sum / trades : null, drawdown }
}
