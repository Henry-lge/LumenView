import type { Right } from '../plugins/types'

// What crates/app/src/market.rs answers.

export interface Entry {
  id: string
  kind: 'plugin' | 'indicator' | 'strategy' | 'view' | 'template'
  title: string
  author: string
  about: { de: string; en: string }
  license: string
  version: string
  /** As 2026-12-29. */
  date: string
  file: string
  sha256: string
  rights: Right[]
  /** How many cards or indicators, for a view or a template. */
  count?: number
}
/** `failed`: the list could not be read now, so this is the one from before. */
export interface Offers { failed: boolean; entries: Entry[] }
