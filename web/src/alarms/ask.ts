import { call } from '../api'
import type { Studied, Study } from '../analysis/studies'

type Result<K extends Study['tool']> = Extract<Studied, { tool: K }>['result']

/** Asks one of the tools beyond a chart. */
export const study = async <K extends Study['tool']>(what: Extract<Study, { tool: K }>): Promise<Result<K>> =>
  (await call<Extract<Studied, { tool: K }>>('analysis/study', what)).result as Result<K>

/** The spreads of the last hours: `crates/analysis/src/service.rs`. */
export interface SpreadPast { unit: 'pips' | 'points'; usual: number | null; parts: { time: number; spread: number; ratio: number | null }[] }
export const spreads = (symbol: string) => call<SpreadPast>('analysis/spreads', { symbol })
