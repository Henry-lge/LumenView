import type { Recorded } from '../api'
import type { Gauges, Source } from '../markets/figures'
import { DAY } from './days'
import { dayMonth, dayMonthYear, w } from './words'

/** What a line about a source says, and the color of its dot. */
export interface Standing { text: string; dot: 'on' | 'bad' | '' }

const old = 300 * DAY
const shortest = (at: number, now: number) => (Math.abs(now - at) < old ? dayMonth : dayMonthYear)(at)

/** null: the program does not answer. */
export function ofSource(s: Source | null | undefined, every: string, now: number): Standing {
  if (!s) return { text: s === null ? w.publics.noAnswer : w.publics.loading, dot: '' }
  if (!s.on) return { text: w.publics.off, dot: '' }
  const failed = s.failure && w.publics.failures[s.failure]
  if (s.asOf === null) return failed ? { text: failed, dot: 'bad' } : { text: s.read === null ? w.publics.loading : w.publics.nothing, dot: '' }
  return { text: `${w.publics.asOf(shortest(s.asOf, now))}, ${failed ?? every}`, dot: failed ? 'bad' : 'on' }
}

export function ofGauges(g: Gauges | null | undefined): Standing {
  if (!g) return { text: g === null ? w.publics.noAnswer : w.publics.loading, dot: '' }
  const [first, second] = [g.vix, g.dxy].filter((s): s is string => !!s)
  if (!first) return { text: w.publics.noSymbol, dot: '' }
  return { text: second ? w.publics.both(first, second) : w.publics.only(first), dot: 'on' }
}

export function ofFiles(all: Recorded[] | null | undefined, now: number): Standing {
  if (!all) return { text: all === null ? w.publics.noAnswer : w.publics.loading, dot: '' }
  const files = all.filter((r) => r.source.startsWith('import/') && r.ticks)
  if (files.length === 0) return { text: w.publics.noFiles, dot: '' }
  const symbols = [...new Set(files.map((r) => r.symbol))]
  const [from, to] = [Math.min(...files.map((r) => r.ticks![0])), Math.max(...files.map((r) => r.ticks![1]))]
  const day = Math.abs(now - from) < old && Math.abs(now - to) < old ? dayMonth : dayMonthYear
  return { text: `${symbols.length === 1 ? symbols[0] : w.symbols(symbols.length)}, ${w.publics.span(day(from), day(to))}`, dot: 'on' }
}
