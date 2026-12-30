import { createContext, useContext, useEffect, useState } from 'react'
import { api, ApiError, type Bar } from '../api'
import type { Timeframe } from '../core/feed'
import type { AnalysisStore } from './store'
import type { Studied, Study } from './studies'
import type { AnyCard } from './views'

export type Tool = Study['tool']
export type Result<T extends Tool> = NonNullable<Extract<Studied, { tool: T }>['result']>

export type Answer<T> =
  | { kind: 'loading' }
  /** The program could not tell, and why. */
  | { kind: 'failed'; code: string }
  /** Too little to say anything. That is no error. */
  | { kind: 'few' }
  /** `stale`: the newest question went unanswered, so this is from before. */
  | { kind: 'ready'; value: T; at: number; stale: boolean }

/** For the cards of a page, so that not each one has to hand it on. */
export const Asking = createContext<AnalysisStore | null>(null)
/** The cards that are on the page now. */
export const Together = createContext<readonly AnyCard[]>([])

/** Candles stay the same for half a minute. Only what was recorded changes with each tick. */
const recorded: readonly Tool[] = ['pulse', 'flow', 'footprint', 'bubbles', 'tickProfile', 'tickBars', 'cumulativeDelta']
const pauseOf = (tool: Tool) => (recorded.includes(tool) ? 3000 : 30_000)

/** Asks as long as the card is there. null asks nothing. Another `again` asks at once and keeps the answer until then. */
export function useStudy<T extends Tool>(study: Extract<Study, { tool: T }> | null, again = ''): Answer<Result<T>> {
  const store = useContext(Asking)
  const key = study && JSON.stringify(study)
  const [answer, setAnswer] = useState<{ key: string | null; is: Answer<Result<T>> }>({ key, is: { kind: 'loading' } })
  // Right after the start the account is often not there yet. That passes within seconds.
  const offline = answer.key === key && answer.is.kind === 'failed' && answer.is.code === 'notConnected'
  useEffect(() => {
    if (!store || !key) return
    const asked = JSON.parse(key) as Study
    return store.study(asked, (got) => setAnswer((old) => ({ key, is: next(old.key === key ? old.is : { kind: 'loading' }, got) })), offline ? 3000 : pauseOf(asked.tool))
  }, [store, key, again, offline])
  // What was asked before says nothing about this question.
  return answer.key === key ? answer.is : { kind: 'loading' }
}

/** What a card knows after an answer, or after none. */
export function next<T>(old: Answer<T>, got: Studied | Error, at = Date.now()): Answer<T> {
  if (!(got instanceof Error)) return got.result === null ? { kind: 'few' } : { kind: 'ready', value: got.result as T, at, stale: false }
  if (old.kind === 'ready') return { ...old, stale: true }
  return { kind: 'failed', code: got instanceof ApiError ? got.code : 'program' }
}

/** The newest candles of a symbol, for a drawing in a card. null while they are not there. */
export function useBars(symbol: string | null, timeframe: Timeframe, count: number): Bar[] | null {
  const [bars, setBars] = useState<{ key: string; bars: Bar[] } | null>(null)
  const key = `${symbol} ${timeframe} ${count}`
  useEffect(() => {
    if (!symbol) return
    let ended = false
    const ask = () => {
      if (!document.hidden) api.history(symbol, timeframe, 0, count).then((got) => !ended && got && setBars({ key, bars: got }), () => {})
    }
    ask()
    const timer = setInterval(ask, 30_000)
    return () => {
      ended = true
      clearInterval(timer)
    }
  }, [symbol, timeframe, count, key])
  return bars?.key === key ? bars.bars : null
}
