// What crates/plugins answers.

export type Right = 'candles' | 'trades'

export interface Field { key: string; title: string; default: number | string | boolean; min?: number; max?: number }

/** What a plugin says about itself. Nobody checked it. */
export interface Manifest {
  id: string
  title: string
  version: string
  author: string
  about: string
  license: string
  overlay: boolean
  /** Has a card of its own in the analysis. */
  card: boolean
  /** false: only the card, nothing in the chart. */
  draws: boolean
  rights: Right[]
  inputs: Field[]
}

export interface Plugin {
  id: string
  /** 'changed': it was on, but the file is another one now. */
  state: 'off' | 'on' | 'changed' | 'unreadable'
  /** Of the text that the user sees, goes back when it is allowed. */
  hash: string | null
  manifest: Manifest | null
  allowed: Right[]
}

export type Sandbox = { state: 'ready'; python: string } | { state: 'noSandbox' | 'noPython' | 'refused' }
/** `folder`: where the files are. */
export interface View { sandbox: Sandbox; folder: string | null; plugins: Plugin[] }

export type Tone = 'up' | 'down' | 'warn'
/** Only text, numbers and lines. Nothing in it is ever read as HTML or as a link. */
export interface CardContent {
  /** One sentence that is enough. */
  says: string
  rows: { label: string; value: string | number; tone: Tone | null }[]
  /** All on the same scale, the oldest value first. */
  lines: { title: string; values: (number | null)[]; color: string | null }[]
}
export interface Drawn {
  plots: { title: string; style: 'line' | 'histogram'; color: string | null; values: (number | null)[] }[]
  levels: { price: number; title: string; color: string | null }[]
  card?: CardContent | null
}
export type Outcome = { kind: 'drawn'; drawn: Drawn; notes: string } | { kind: 'failed'; message: string; line: number; notes: string }

export interface Work {
  symbol: string
  timeframe: string
  digits: number
  bars: Record<'time' | 'open' | 'high' | 'low' | 'close' | 'volume', number[]>
  inputs: Record<string, number | string | boolean>
  /** Only reaches a plugin that may see them. */
  trades: object[]
}
