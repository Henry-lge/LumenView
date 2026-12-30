import { type Frame, fromPine, pineFrame, readFrame, stepOf as lengthOf } from '../core/frames'

export const pineTimeframe = (name: string): string => pineFrame(readFrame(name) ?? 'H1')
export const stepOf = (name: string): number => lengthOf(readFrame(name) ?? 'H1')

/** Our name for a timeframe a script asks for, if there are such candles. */
export const ownTimeframe = (pine: string): Frame | undefined => fromPine(pine) ?? undefined
