import type { Settings } from './api'

// A new user begins with candles and nothing else: no indicators, no cards, no
// lines, no templates. Before that the program came with a choice of them, and
// left out of its files what the user had not changed. So whoever has files
// without the mark keeps that choice. The mark is stored in both files.

const marked = (x: unknown) => typeof x === 'object' && x !== null && (x as { bare?: unknown }).bare === true

/** Whether the user began with an empty program, or begins now. */
export const isBare = ({ analysis, layouts, pine }: Pick<Settings, 'analysis' | 'layouts' | 'pine'>) =>
  marked(analysis) || marked(layouts) || [analysis, layouts, pine].every((x) => x === undefined || x === null)
