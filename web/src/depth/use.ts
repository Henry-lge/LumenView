import { useEffect } from 'react'
import { useCell } from '../live'
import { venue } from '../practice/venue'
import { depth, type Known } from './source'
import type { Depth } from './book'

/** 'past': a replay runs. */
export type Shown = Known | 'past'

/** The book of the symbol that the user works with, as long as the part is there. null asks for nothing. */
export function useBook(symbol: string | null, history = false): { state: Shown; book: Depth | null } {
  // The book is that of now and has no place beside the past.
  const past = useCell(venue.mode) === 'replay'
  useEffect(() => (symbol === null || past ? undefined : depth.follow(symbol, { first: true, history })), [symbol, history, past])
  const book = useCell(depth.book(symbol ?? ''))
  const state = useCell(depth.state(symbol ?? ''))
  if (past) return { state: 'past', book: null }
  // Steps count only while they are certain.
  return { state, book: state === 'live' && book?.state === 'live' ? book : null }
}
export const useHistory = (symbol: string) => useCell(depth.history(symbol))
