import { price } from '../format'
import { api } from '../api'
import { live } from '../live'
import { deliver, shows } from '../notify'
import { replay } from '../practice/replay'
import { t } from '../strings'
import { planner } from '../trading/ask'
import { PineClient } from './client'
import { number } from './numbers'
import { soundFromFirstUse } from './ring'
import { PineStore } from './store'

export { ChartList, OwnSettings } from './ChartList'
export { type Kind, Library } from './Indicators'
export { Editor } from './Editor'
export { PineSettings } from './Panels'
export { Tester } from './Tester'
export { type Notice, type PineStore, usePine } from './store'

let store: PineStore | null = null

/**
 * The one store of this page. Signing in again keeps it: what the program
 * said at the start may be older. `charts` are the ids of all known charts.
 */
export function openPine(saved: unknown, charts: string[]): PineStore {
  if (store) return store
  const spawn = () => new Worker(new URL('./worker.ts', import.meta.url), { type: 'module', name: 'pine' })
  store = new PineStore(saved, charts, {
    client: new PineClient(spawn),
    terms: (symbol) => planner.source.contract(symbol),
    // Half of the processor stays free for everything else.
    searchers: () => Array.from({ length: Math.min(4, Math.max(1, Math.floor((navigator.hardwareConcurrency || 2) / 2))) }, () => new PineClient(spawn)),
    past: () => (replay.isOn() ? replay.state.value.at * 1000 : null),
    now: () => Date.now() + (live.state.value?.clockOffset ?? 0) * 1000,
    save: api.setPine,
    ring: deliver,
    shows,
    describe: ({ fill, title, message }, digits) =>
      fill ? t.pine.filled(fill.qty > 0, number(Math.abs(fill.qty)), price(fill.price, digits), fill.label) : message || title || t.pine.alert,
    tooMany: t.pine.tooManyAlerts,
  })
  if (store.snapshot().active.some((a) => a.alerts)) soundFromFirstUse()
  addEventListener('pagehide', store.flush)
  return store
}
