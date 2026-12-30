import { createContext } from 'react'
import type { ExportPage } from './Export'

export { Export, type ExportPage } from './Export'

/** Opens the window, the journal below the chart or all events, from anywhere on the page. */
export const Exporting = createContext<{ open: (page: ExportPage) => void; journal: () => void; events: () => void } | null>(null)
