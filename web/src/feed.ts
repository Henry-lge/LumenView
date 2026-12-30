import { api, codeOf, type Bar } from './api'
import type { Source } from './chart/engine'
import { followBars, type Timeframe } from './core/feed'
import { type Frame, withOwnFrames } from './core/frames'
import { live } from './live'
import { replay } from './practice/replay'

export const timeframes: { name: Timeframe; label: string }[] = [
  ...(['M1', 'M5', 'M15', 'M30', 'H1', 'H4', 'D1', 'W1'] as const).map((name) => ({ name, label: name })),
  { name: 'MN1', label: 'MN' },
]

/** Only the monthly one is shorter here than on the server. */
export const labelOf = (frame: Frame): string => timeframes.find((x) => x.name === frame)?.label ?? frame

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

/** The candles of the local program, in the replay those of the past. It remembers the symbol of the `main` chart. Without `follows` it stays with the present. */
export function createSource(main: boolean, follows = true): Source & { close(): void } {
  let closed = false
  const server = withOwnFrames({
    // Waits for the connection to come back instead of failing.
    async history(symbol, timeframe, before, count): Promise<Bar[]> {
      for (;;) {
        try {
          if (follows && replay.isOn()) return await replay.source.history(symbol, timeframe, before, count)
          return (await api.history(symbol, timeframe, before, count)) ?? []
        } catch (err) {
          const code = codeOf(err)
          if (closed || code === 'loggedOut' || code === 'input' || code === 'session') throw err
          await sleep(1500)
          if (closed) throw err
        }
      }
    },
    follow: (symbol, timeframe, onBars) => (follows && replay.isOn() ? replay.source.follow(symbol, timeframe, onBars) : main ? live.followChart(symbol, timeframe, onBars) : followBars(symbol, timeframe, onBars)),
  })
  return { ...server, close: () => void (closed = true) }
}
