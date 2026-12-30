import type { Timeframe } from '../core/feed'
import type { PineClient } from '../pine/client'
import type { Prepared, Result, Value } from '../pine/protocol'
import { Session } from '../pine/session'
import { type Markets, Unseen } from './market'
import { w } from './texts'

/** What a script plots, one number per candle. The last candle is still running. */
export interface Computed {
  times: ArrayLike<number>
  close: ArrayLike<number>
  plots: { title: string; values: ArrayLike<number | null> }[]
}

export interface Engine {
  client: PineClient
  /** The server's clock in Unix milliseconds. */
  now: () => number
}

export interface Wanted { symbol: string; timeframe: Timeframe; digits: number; source: string; inputs: Record<string, Value> }

/** The lines of a run that an alarm can use. Two of the same name get a number. */
export function linesOf(result: Pick<Result, 'plots'>): Computed['plots'] {
  const count = new Map<string, number>()
  return result.plots.flatMap((p, i) => {
    if (p.kind === 'shape') return []
    const name = p.title || `Plot ${i + 1}`
    const nth = (count.get(name) ?? 0) + 1
    count.set(name, nth)
    return [{ title: nth === 1 ? name : `${name} (${nth})`, values: 'values' in p ? p.values : p.close }]
  })
}

/** Computes a script once per candle, without a chart, until the returned function runs. */
export function compute(
  markets: Markets, { client, now }: Engine, want: Wanted,
  on: { got: (c: Computed) => void; failed: (message: string) => void; prepared?: (script: Prepared) => void },
): () => void {
  const chart = new Unseen(markets, want.symbol, want.timeframe, want.digits)
  const session = new Session('alarm', client, now, chart, { source: want.source, inputs: want.inputs, properties: {}, hidden: false }, {
    prepared: (script) => on.prepared?.(script), alerts() {}, settings() {}, visible() {}, removed() {},
    result(result, times) {
      const { bars } = chart
      // The candles may have gone on while the script ran, but only at the end.
      const first = bars.find(times[0]!)
      on.got({ times, close: Array.from({ length: times.length }, (_, i) => bars.close(first + i)), plots: linesOf(result) })
    },
    error: on.failed,
  })
  return () => {
    session.stop()
    chart.end()
  }
}

export interface Probe { script: Prepared; lines: string[] }

/** What an alarm can use of a script. Fails with the mistake in the script. */
export function probe(markets: Markets, engine: Engine, want: Wanted, signal?: AbortSignal, patience = 20_000): Promise<Probe> {
  return new Promise((resolve, reject) => {
    let script: Prepared
    const done = (run: () => void) => {
      end()
      clearTimeout(timer)
      run()
    }
    const failed = (message: string) => done(() => reject(new Error(message)))
    const end = compute(markets, engine, want, {
      prepared: (s) => void (script = s),
      got: ({ plots }) => done(() => resolve({ script, lines: plots.map((p) => p.title) })),
      failed,
    })
    const timer = setTimeout(() => failed(w.noCandles), patience)
    signal?.addEventListener('abort', () => failed('stopped'), { once: true })
  })
}
