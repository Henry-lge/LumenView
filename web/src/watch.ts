import { api } from './api'
import { Cell } from './live'

// The program knows one list of extra symbols per window, so everybody who
// needs quotes puts theirs together here.

/** MAX_WATCHED in crates/app/src/server.rs. A longer list is refused as a whole. */
export const mostWatched = 50
/** Who comes first if there is not enough room: a stop without prices would not close anything. */
const owners = ['paper', 'alarms', 'markets'] as const
type Owner = (typeof owners)[number]

const wanted = new Map<Owner, string[]>()
/** Symbols that did not fit any more. */
export const unwatched = new Cell<string[]>([])

/** Keeps the quotes of these symbols coming. Replaces what the same `owner` asked for before. */
export function watch(owner: Owner, symbols: string[]) {
  wanted.set(owner, symbols)
  const all = [...new Set(owners.flatMap((o) => wanted.get(o) ?? []))]
  const left = all.slice(mostWatched)
  if (left.join() !== unwatched.value.join()) unwatched.set(left)
  // Without an answer the watchlist and the open charts still bring their quotes, and the next connection asks again.
  void api.watch(all.slice(0, mostWatched).sort()).catch(() => {})
}
