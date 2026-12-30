import { useSyncExternalStore } from 'react'
import { now, useCell } from '../live'
import { replay } from '../practice/replay'
import { calendar } from '.'
import { w } from './words'

/** Next to an order that is planned while an important release is near. */
export function NewsWarning({ symbol }: { symbol: string }) {
  useSyncExternalStore(calendar.subscribe, calendar.snapshot)
  const real = useCell(now)
  const { phase, at: then } = useCell(replay.state)
  // In the replay its own time counts.
  const at = phase === 'on' ? calendar.utc(then) : real
  const near = calendar.near(symbol, at)
  return near && <p className="warn">{w.warning(near, at)}</p>
}
