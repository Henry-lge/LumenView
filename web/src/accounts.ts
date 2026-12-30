import { api, call, codeOf, type KnownAccount } from './api'
import { Cell, live } from './live'
import { aiTickets, atBroker } from './remote/access'
import { t } from './strings'
import { planner } from './trading/ask'
import { isUnclear } from './trading/rules'

/** Whom the login page asks for next. The password is typed every time. */
export const nextAccount = new Cell<KnownAccount | null>(null)

export type Leaving = { kind: 'automation'; count: number } | { kind: 'aiOrders'; count: number } | { kind: 'unclear' } | { kind: 'sending' }

/** Asks whether to leave although there are reasons to stay. */
export const asked = new Cell<{ to: KnownAccount | null; warnings: Leaving[] } | null>(null)

/** What the user has to know before the account at the broker is left. */
export function warningsOf(): Leaving[] {
  const { value: account } = live.portfolio
  const { value: plans } = live.plans
  const running = account && plans?.accountId === account.accountId ? plans.plans.filter((p) => p.paused === null).length : 0
  const waiting = atBroker(account, aiTickets.value).orders.length
  return [
    ...(running > 0 ? [{ kind: 'automation' as const, count: running }] : []),
    ...(waiting > 0 ? [{ kind: 'aiOrders' as const, count: waiting }] : []),
    ...(account && (isUnclear(account) || account.checking.length > 0) ? [{ kind: 'unclear' as const }] : []),
  ]
}

/** Logs out, and goes on with `to` on the login page. Asks first if something speaks against it. */
export function leave(to: KnownAccount | null = null) {
  const warnings = warningsOf()
  if (warnings.length > 0) asked.set({ to, warnings })
  else void go(to)
}

/** Instead of leaving: the program ends the permission of the AI and cancels its waiting orders. */
export function cancelAiOrders() {
  const accountId = live.portfolio.value?.accountId
  asked.set(null)
  call('ai/cancel', { accountId }).then(() => planner.notice(t.ai.cancelStarted), () => planner.notice(t.ai.errors.other))
}

/** After the question. The program itself knows of orders that others sent, and says so only now. */
export async function go(to: KnownAccount | null, atOnce = false) {
  asked.set(null)
  // An answer that comes late would belong to an account that is gone.
  if (!atOnce && planner.isSending()) return planner.notice(t.accounts.sending)
  const slow = setTimeout(() => planner.notice(t.accounts.waiting), 500)
  nextAccount.set(to)
  try {
    await api.logout(atOnce)
  } catch (err) {
    nextAccount.set(null)
    if (codeOf(err) === 'busy') asked.set({ to, warnings: [{ kind: 'sending' }] })
    else planner.notice(t.programGone)
  } finally {
    clearTimeout(slow)
  }
}
