import { api, type Bar } from '../api'
import { live } from '../live'
import { endOf as frameEnd } from './frames'

// The candles for everything that computes with them, such as Pine Script.
// Times are Unix milliseconds on the server's clock, see docs/core-api.md.

export type Timeframe = 'M1' | 'M5' | 'M15' | 'M30' | 'H1' | 'H4' | 'D1' | 'W1' | 'MN1'

/** null means unknown. */
export interface SymbolInfo {
  name: string
  description: string | null
  path: string | null
  digits: number
  contractSize: number | null
  tickSize: number | null
  /** In the account's currency. */
  tickValue: number | null
  volumeMin: number | null
  volumeMax: number | null
  volumeStep: number | null
  tradable: boolean | null
}

export interface Candle {
  time: number
  open: number
  high: number
  low: number
  close: number
  tickVolume: number
  /** false while the candle is still running. */
  closed: boolean
}

export interface CandleFeed {
  symbolInfo(symbol: string): Promise<SymbolInfo>
  /** The newest candles that begin before `to`, ascending, at most 5000. Empty: nothing older. */
  candles(symbol: string, tf: Timeframe, range: { to?: number; count: number }): Promise<Candle[]>
  /**
   * New and changed candles. Each one comes again with `closed: true` once
   * the next has begun; the server may still correct it after that.
   */
  subscribe(symbol: string, tf: Timeframe, onCandle: (candle: Candle) => void): () => void
}

export const endOf = (time: number, tf: Timeframe): number => frameEnd(tf, time)

const toCandle = ({ time, volume, ...prices }: Bar, closed: boolean): Candle => ({
  ...prices, time: time * 1000, tickVolume: volume, closed,
})

/** Rejects with the ApiError of `../api`. */
export const candleFeed: CandleFeed = {
  async symbolInfo(symbol) {
    const found = (await api.symbols()).find((s) => s.name === symbol)
    if (!found) throw new Error(`unknown symbol ${symbol}`)
    return {
      name: found.name, description: found.description || null, path: found.path || null, digits: found.digits,
      contractSize: null, tickSize: null, tickValue: null, volumeMin: null, volumeMax: null, volumeStep: null, tradable: null,
    }
  },

  async candles(symbol, tf, { to, count }) {
    const before = to === undefined ? 0 : Math.ceil(to / 1000)
    const bars = (await api.history(symbol, tf, before, Math.min(count, 5000))) ?? []
    // Until the server's clock is measured, assume the earliest one possible.
    const offset = live.state.value?.clockOffset ?? -14 * 3600
    const serverNow = Date.now() + offset * 1000
    return bars.map((b, i) => toCandle(b, i < bars.length - 1 || endOf(b.time * 1000, tf) <= serverNow))
  },

  subscribe(symbol, tf, onCandle) {
    let last: Bar | null = null
    function receive(bars: Bar[]) {
      const newest = Math.max(last?.time ?? 0, bars.at(-1)?.time ?? 0)
      if (last && last.time < newest && !bars.some((b) => b.time === last!.time)) bars = [last, ...bars]
      for (const bar of bars) {
        onCandle(toCandle(bar, bar.time < newest))
        if (bar.time === newest) last = bar
      }
    }

    return followBars(symbol, tf, receive)
  },
}

/**
 * The newest candles as the core sends them. One connection follows one
 * chart, so everyone who follows has their own. `background` keeps it from
 * becoming the chart that is remembered.
 */
export function followBars(symbol: string, tf: Timeframe, onBars: (bars: Bar[]) => void): () => void {
  let ended = false
  let socket: WebSocket
  function connect() {
    socket = new WebSocket(`ws://${location.host}/api/events`)
    socket.onopen = () => socket.send(JSON.stringify({ symbol, timeframe: tf, background: true }))
    socket.onmessage = (e) => {
      const chart = JSON.parse(e.data).chart
      if (chart && !ended) onBars(chart.bars)
    }
    socket.onclose = () => {
      if (!ended) setTimeout(() => ended || connect(), 1500)
    }
  }
  connect()
  return () => {
    ended = true
    socket.close()
  }
}
