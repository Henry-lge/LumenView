// Which timeframes of the matrix decide on the bias, the same as `Lead` in the program. Free of state.

export const leadNames = ['m15', 'h1', 'h4', 'd1'] as const
export type Lead = Record<(typeof leadNames)[number], boolean>
export const usualLead: Lead = { m15: false, h1: false, h4: true, d1: true }

/** One has to lead. */
export const goodLead = (x: Lead) => leadNames.some((k) => x[k])
/** All or nothing, like the setup. */
export function readLead(value: unknown): Lead {
  const own = typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : {}
  const read = Object.fromEntries(leadNames.map((k) => [k, k in own ? own[k] : usualLead[k]])) as Lead
  return leadNames.every((k) => typeof read[k] === 'boolean') && goodLead(read) ? read : usualLead
}
