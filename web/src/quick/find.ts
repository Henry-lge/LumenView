import { type Frame, readFrame } from '../core/frames'

export const groups = ['timeframe', 'symbol', 'template', 'indicator', 'layout', 'page', 'tool', 'action'] as const
export type Group = (typeof groups)[number]

export interface Entry {
  id: string
  group: Group
  text: string
  hint?: string
  /** Its shortcut. */
  keys?: string
  /** Other words to find it by. */
  words?: string
  run: () => void
}

const units: Record<string, string> = { m: 'M', min: 'M', h: 'H', s: 'H', d: 'D', t: 'D', w: 'W', mn: 'MN' }

/** Reads "15", "1h", "4h", "d" or "M15" as people type them. */
export function timeframeOf(text: string): Frame | null {
  const [, count, unit] = /^(\d*)([a-z]+)$/.exec(text.trim().toLowerCase()) ?? []
  // A single letter may be the start of a word, only those for a day and a week have no number.
  if (unit && Object.hasOwn(units, unit) && (count || /^[dtw]$/.test(unit))) return readFrame(`${units[unit]}${count || 1}`)
  return readFrame(text)
}

/** Every word has to be there. Names that begin with the text come first, then by group. */
export function matching(entries: readonly Entry[], query: string): Entry[] {
  const q = query.trim().toLowerCase()
  const words = q.split(/\s+/).filter(Boolean)
  const rank = (e: Entry): number => {
    const name = e.text.toLowerCase()
    const all = `${name} ${(e.words ?? '').toLowerCase()} ${(e.hint ?? '').toLowerCase()}`
    if (!words.every((w) => all.includes(w))) return 9
    if (name === q) return 0
    if (name.startsWith(q)) return 1
    if (name.split(/[\s\-/]+/).some((part) => part.startsWith(words[0]!))) return 2
    return name.includes(words[0]!) ? 3 : 4
  }
  return entries.map((e) => ({ e, r: q ? rank(e) : 0 })).filter((x) => x.r < 9)
    .sort((a, b) => a.r - b.r || groups.indexOf(a.e.group) - groups.indexOf(b.e.group)).map((x) => x.e)
}
