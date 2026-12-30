import { limits, type NewAlarm } from '../alarms/store'
import { type Frame, serverFrame } from '../core/frames'
import type { Value } from '../pine/protocol'
import type { OwnId } from './own'

/** What counts as very large if the user shows smaller circles too, as in the list of the alarms. */
const usualTicks = 50

/** The alarm that belongs to one of the program's own indicators, if there is one. */
export function alarmFor(id: OwnId, inputs: Record<string, Value>, spec: { symbol: string; timeframe: Frame } | undefined, digits: number): NewAlarm | null {
  if (!spec?.symbol) return null
  const { symbol } = spec
  if (id === 'orderBlocks' || id === 'gaps') return { kind: 'zones', symbol, timeframe: serverFrame(spec.timeframe), digits }
  return id === 'dots' ? { kind: 'trades', symbol, ticks: Math.min(limits.ticks[1], Math.max(usualTicks, Number(inputs.from))) } : null
}
