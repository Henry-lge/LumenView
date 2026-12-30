import { type Draft, draftOf, emptyDraft, readDraft, takeOver } from '../rules/form'
import type { Profile } from '../rules/model'
import type { RiskRules } from './store'

// The limits in the window of the simulation are the rules of the account.

/** What the window shows of them. */
export interface Limits { start: string; daily: string; max: string; peak: boolean }

export const limitsDraft = (profile: Profile | null, balance: number | null, risk: RiskRules, now: number): Draft =>
  // Rules made here only count and warn. Only the page of the account rules turns on what stops orders.
  profile ? draftOf(profile, now) : { ...takeOver(emptyDraft(balance, now), risk), lock: false }

export const limitsOf = (d: Draft): Limits => ({ start: d.text.start, daily: d.on.daily ? d.text.daily : '', max: d.on.max ? d.text.max : '', peak: d.follows !== 'nothing' })

/** null: nothing to save. An empty field is no rule. */
export function withLimits(d: Draft, to: Limits, before: Profile | null, now: number, begin: number | null): ReturnType<typeof readDraft> | null {
  const was = limitsOf(d)
  const [daily, max] = [to.daily.trim() !== '', to.max.trim() !== '']
  if (before ? JSON.stringify(was) === JSON.stringify(to) : !daily && !max) return null
  return readDraft({
    ...d, on: { ...d.on, daily, max }, text: { ...d.text, start: to.start, daily: to.daily, max: to.max },
    // One that already follows in its own way stays like that.
    follows: to.peak ? (d.follows === 'nothing' ? 'equity' : d.follows) : 'nothing',
  }, before, now, begin)
}
