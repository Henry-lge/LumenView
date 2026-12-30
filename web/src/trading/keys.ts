/** Enter sends only what the user has had in sight for this long. */
export const settled = 300

interface Situation {
  /** The symbol of the chart that has the focus itself, not a field or button in it. */
  symbol: string | null
  /** A dialog or menu is open, or a line is being dragged. */
  busy: boolean
  now: number
}

type Key = Pick<KeyboardEvent, 'key' | 'repeat' | 'defaultPrevented' | 'ctrlKey' | 'altKey' | 'metaKey' | 'shiftKey' | 'isComposing'>

/** What a key means for the plan that was touched last. */
export function meaning(e: Key, plan: { at: number; ready: boolean } | null, s: Situation): 'confirm' | 'discard' | null {
  // Whoever handled Escape before ended a drag or a drawing with it.
  if (!plan || !s.symbol || s.busy || e.defaultPrevented || e.repeat || e.isComposing) return null
  if (e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return null
  if (e.key === 'Escape') return 'discard'
  return e.key === 'Enter' && plan.ready && s.now - plan.at >= settled ? 'confirm' : null
}

/**
 * For buttons that send. A closed search gives the focus back, maybe to such a
 * button, and an Enter that is still held down would press it.
 */
export const onlyFresh = (e: Pick<KeyboardEvent, 'key' | 'repeat' | 'preventDefault'>) => {
  if (e.repeat && e.key === 'Enter') e.preventDefault()
}
