import { api, type RecordedTick } from '../api'
import { DAY } from './days'

const line = (t: RecordedTick) => `${new Date(t.time).toISOString().slice(0, 23).replace('T', ' ')},${t.bid},${t.ask},${t.last ?? ''},${t.volume ?? ''}\n`

/** The recorded ticks from `from` to before `to` as a table, with times on the broker's clock. */
export async function csvOf(symbol: string, from: number, to: number, read = api.recordedTicks): Promise<Blob> {
  const parts: string[] = ['time,bid,ask,last,volume\n']
  for (let day = from; day < to; day += DAY) {
    // An answer has the newest ones of its time, so the older ones come afterwards.
    const pieces: string[] = []
    for (let end = Math.min(day + DAY, to); end > day;) {
      const { ticks, more } = await read(symbol, day, end)
      const first = ticks[0]?.time
      // Those of the first moment may not be complete, so they come with the next answer.
      const whole = more && first !== undefined && ticks.at(-1)!.time > first ? ticks.filter((t) => t.time > first) : ticks
      pieces.unshift(whole.map(line).join(''))
      if (!more || first === undefined) break
      end = whole === ticks ? first : first + 1
    }
    parts.push(...pieces)
  }
  return new Blob(parts, { type: 'text/csv' })
}
