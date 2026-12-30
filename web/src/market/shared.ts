import { own, type Own, type OwnId, ownIds, specs } from '../analysis/own'
import { type CardId, cardIds } from '../analysis/views'
import { isStrategy, library } from '../pine/library'
import type { Value } from '../pine/protocol'
import type { Template } from '../pine/store'

// Views and templates that others share: only names of what the program has
// already, and numbers for it. There is no code, no text to show and no
// address in them. One thing that does not fit, and the whole file is refused.

export type SharedTemplate = Required<Pick<Template, 'items' | 'own'>>

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const only = (x: Record<string, unknown>, keys: readonly string[]) => Object.keys(x).every((k) => keys.includes(k))
/** A file with nothing but its list. */
function listIn(source: string, kind: string, name: string, most: number): unknown[] | null {
  let x: unknown
  try {
    x = JSON.parse(source)
  } catch {
    return null
  }
  if (!isRecord(x) || !only(x, ['format', 'kind', name]) || x.format !== 1 || x.kind !== kind) return null
  const list = x[name]
  return Array.isArray(list) && list.length > 0 && list.length <= most ? list : null
}

/** `{"format": 1, "kind": "view", "cards": ["setup", "pulse"]}`, null if anything in it is wrong. */
export function readView(source: string): CardId[] | null {
  const list = listIn(source, 'view', 'cards', cardIds.length)
  const known = list?.every((c): c is CardId => (cardIds as readonly unknown[]).includes(c))
  return list && known && new Set(list).size === list.length ? (list as CardId[]) : null
}

const isValue = (x: unknown): x is Value => typeof x === 'boolean' || (typeof x === 'string' && x.length <= 200) || (typeof x === 'number' && Math.abs(x) <= 1e6)
const isOwn = (id: string): id is OwnId => (ownIds as readonly string[]).includes(id)

/** `{"format": 1, "kind": "template", "indicators": [{"id": "vwap"}, {"id": "builtin:rsi", "inputs": {"Length": 9}}]}` */
export function readTemplate(source: string): SharedTemplate | null {
  const list = listIn(source, 'template', 'indicators', 30)
  if (!list) return null
  const found: SharedTemplate = { items: [], own: [] }
  for (const x of list) {
    if (!isRecord(x) || !only(x, ['id', 'inputs']) || typeof x.id !== 'string') return null
    const { id, inputs = {} } = x
    if (!isRecord(inputs) || Object.keys(inputs).length > 40 || !Object.values(inputs).every(isValue)) return null
    if (isOwn(id)) {
      // What `own` leaves out is either as usual or wrong.
      const taken: Own = own(id, inputs)
      const usual = Object.fromEntries(specs[id].map((s) => [s.key, s.defval]))
      if (found.own.some((o) => o.id === id) || !Object.entries(inputs).every(([k, v]) => (Object.hasOwn(usual, k) && usual[k] === v) || taken.inputs?.[k] === v)) return null
      found.own.push(taken)
      continue
    }
    const script = library.find((s) => s.id === id)
    if (!script || isStrategy(script.source)) return null
    found.items.push({ script: id, inputs: inputs as Record<string, Value>, properties: {}, visible: true })
  }
  return found
}
