import type { Installed } from '../plugins/placed'
import type { Entry } from './types'

export const parts = ['all', 'indicators', 'strategies', 'plugins', 'shared', 'installed', 'updates'] as const
export type Part = (typeof parts)[number]

/** Whether `a` is newer than `b`, number by number. */
export function isNewer(a: string, b: string): boolean {
  const [x, y] = [a, b].map((v) => v.split(/[^0-9]+/).filter(Boolean).map(Number)) as [number[], number[]]
  for (let i = 0; i < Math.max(x.length, y.length); i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0)
  return false
}

const belongs: Record<Part, (e: Entry, has: string | undefined) => boolean> = {
  all: () => true,
  indicators: (e) => e.kind === 'indicator',
  strategies: (e) => e.kind === 'strategy',
  plugins: (e) => e.kind === 'plugin',
  shared: (e) => e.kind === 'view' || e.kind === 'template',
  installed: (_, has) => has !== undefined,
  updates: (e, has) => has !== undefined && isNewer(e.version, has),
}
/** `installed`: only what is really there still. */
export const partOf = (all: readonly Entry[], part: Part, installed: Installed) => all.filter((e) => belongs[part](e, installed[e.id]?.version))

/** Every word has to be somewhere. */
export function searched(all: readonly Entry[], query: string): Entry[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  return all.filter((e) => words.every((x) => `${e.title} ${e.author} ${e.about.de} ${e.about.en}`.toLowerCase().includes(x)))
}
