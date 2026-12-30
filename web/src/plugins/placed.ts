import type { Work } from './types'

/** A plugin in a chart. `inputs`: only what the user changed. */
export interface Placed { id: string; plugin: string; chart: string; inputs: Work['inputs']; hidden?: boolean }

/** What came from the marketplace, by its id there. `script`: that of an indicator in Pine. `made`: the id of the view or template. */
export type Installed = Record<string, { version: string; script?: string; made?: string }>

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const isInput = (x: unknown) => typeof x === 'string' || typeof x === 'boolean' || Number.isFinite(x)

/** Takes what it understands. */
export function readPlaced(value: unknown): Placed[] {
  const seen = new Set<string>()
  return (Array.isArray(value) ? value : []).flatMap((p): Placed[] => {
    if (!isRecord(p) || typeof p.id !== 'string' || typeof p.plugin !== 'string' || typeof p.chart !== 'string' || seen.has(p.id)) return []
    seen.add(p.id)
    const inputs = Object.fromEntries(Object.entries(isRecord(p.inputs) ? p.inputs : {}).filter(([, x]) => isInput(x))) as Placed['inputs']
    return [{ id: p.id, plugin: p.plugin, chart: p.chart, inputs, ...(p.hidden === true && { hidden: true }) }]
  }).slice(0, 100)
}

export const readInstalled = (value: unknown): Installed =>
  Object.fromEntries(Object.entries(isRecord(value) ? value : {}).flatMap(([id, x]) =>
    isRecord(x) && typeof x.version === 'string' ? [[id, { version: x.version, ...(typeof x.script === 'string' && { script: x.script }), ...(typeof x.made === 'string' && { made: x.made }) }]] : []))
