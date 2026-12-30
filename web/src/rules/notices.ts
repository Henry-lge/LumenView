import { live, now } from '../live'
import { planner } from '../trading/ask'
import { LockWatch } from './lock'
import { isFriday, share, whole } from './text'
import { w } from './words'

/** What was already said, so that nobody hears it with every price. */
const said = new Set<string>()
/** Where it goes: like every other notice, in the ways that the user chose. */
export const teller = { tell: (text: string) => planner.notice(text) }
const tell = (key: string, text: string) => {
  if (said.has(key)) return
  said.add(key)
  teller.tell(text)
}

const lock = new LockWatch()

function look() {
  const { accountId, profile: p, status: s } = live.rules.value
  if (!accountId || !p || !s) return
  const hit = lock.next(accountId, s)
  const reached = hit && s[hit]
  if (hit && reached) teller.tell(w.banner(w.limits[hit], whole(reached.limit, live.portfolio.value?.currency ?? '')))
  for (const limit of ['daily', 'max'] as const) {
    const l = s[limit]
    const key = `${accountId} ${limit} ${limit === 'daily' ? s.dayBegin : p.since}`
    if (l?.level === 'warn') tell(`${key} warn`, `${w.used(w.limits[limit], share(Math.floor(l.used ?? 0)))}.`)
    if (l?.level === 'broken' && !s.locked) tell(`${key} broken`, `${w.broke(w.limits[limit])}.`)
  }
  if (p.weekend !== null && live.portfolio.value?.positions.length && isFriday(now.value, live.state.value?.clockOffset ?? null)) tell(`${accountId} weekend ${s.dayBegin}`, w.weekendSoon)
}

live.rules.subscribe(look)
