import { api, practiceId } from '../api'
import { type Contract, trade } from '../core/trade'
import { Cell, live } from '../live'
import { tag } from '../practice/tag'
import { venue } from '../practice/venue'
import { t } from '../strings'
import { startCare, untilListed } from './after'
import { Instant } from './instant'
import { type MenuPlace, TradeLines } from './lines'
import { type Ask, Planner } from './plan'

export type { Ask }

/** The dialog that is open, for the table and for the lines in the charts. */
export const asking = new Cell<Ask | null>(null)
/** The menu for a new order in a chart. */
export const menu = new Cell<MenuPlace | null>(null)
/** Whether moved lines are sent at once on the account that is chosen. */
export const instant = new Instant(venue.portfolio, api.setWithoutConfirmation, () => planner.notice(t.plan.instantUnsaved))

const contracts = new Map<string, Contract | 'loading' | 'failed'>()
let changed = () => {}
let account: string | null = null

/** Asks again after a while if it did not work. */
function contract(symbol: string): Contract | null {
  const known = contracts.get(symbol)
  if (known && typeof known === 'object') return known
  if (!known && live.state.value?.phase === 'online') {
    contracts.set(symbol, 'loading')
    const own = account
    trade.contract(symbol).then(
      (c) => {
        if (own !== account) return
        contracts.set(symbol, c)
        changed()
        // The rate to the account's currency may not have been there yet.
        if (c.unitValue === null) setTimeout(() => contracts.get(symbol) === c && contracts.delete(symbol), 5000)
      },
      () => {
        if (own !== account) return
        contracts.set(symbol, 'failed')
        setTimeout(() => {
          if (contracts.get(symbol) === 'failed') contracts.delete(symbol)
          changed()
        }, 3000)
      },
    )
  }
  return null
}

export const planner = new Planner({
  portfolio: () => venue.portfolio.value,
  open: () => live.state.value?.phase === 'online' && venue.portfolio.value?.blocked === null && venue.portfolio.value.problem === null,
  quote: (symbol) => venue.prices(symbol),
  contract,
  instant: () => instant.now(),
  trade,
  plans() {
    const plans = live.plans.value
    return plans && plans.accountId === venue.portfolio.value?.accountId ? plans.plans : []
  },
  subscribe(listener) {
    changed = listener
    live.plans.subscribe(listener)
    // The lots of the broker do not depend on the account that trades with them.
    live.portfolio.subscribe(() => {
      const now = live.portfolio.value?.accountId ?? null
      if (now === account) return
      contracts.clear()
      account = now
      listener()
    })
    venue.portfolio.subscribe(listener)
    live.state.subscribe(listener)
  },
  onResult(listener) {
    // What the broker says about a change counts too while the user practises.
    live.result.subscribe(() => live.result.value && listener(live.result.value))
    venue.result.subscribe(() => venue.mode.value !== 'broker' && venue.result.value && listener(venue.result.value))
  },
  report: (result) => venue.result.set(result),
  ask(ask) {
    // One at a time: what was open counts as cancelled.
    asking.value?.done?.(null)
    asking.set(ask)
  },
  placed(accountId, result, order) {
    // The program only looks after what is at the broker.
    if (accountId.startsWith(practiceId)) return planner.notice(t.templates.onlyBroker)
    const tools = {
      listed: (a: string, ticket: string) => untilListed(() => live.portfolio.value, live.portfolio.subscribe, a, ticket),
      setPlan: trade.setPlan, wait: (ms: number) => new Promise<void>((done) => setTimeout(done, ms)),
    }
    void startCare(tools, accountId, result, order.care!, order.digits).then((ok) => ok || planner.notice(t.templates.notStarted(order.symbol)))
  },
  now: () => performance.now(),
  tag,
})

// Whoever counts on a trailing stop has to notice when it stands still.
const paused = new Set<string>()
live.plans.subscribe(() => {
  const plans = live.plans.value?.plans ?? []
  const practising = venue.mode.value !== 'broker'
  for (const p of plans) if (p.paused && !paused.has(p.ticket)) planner.notice(t.care.nowPaused(p.symbol, p.ticket, t.care.paused[p.paused.why], practising))
  paused.clear()
  for (const p of plans) if (p.paused) paused.add(p.ticket)
})

export const lines = new TradeLines(planner, (place) => menu.set(place))

// Prices only matter for symbols with a plan.
const followed = new Map<string, () => void>()
planner.subscribe(() => {
  const { order, changes } = planner.snapshot()
  const wanted = new Set(changes.map((c) => c.item.symbol))
  if (order.side) wanted.add(order.symbol)
  for (const [symbol, off] of followed) {
    if (wanted.has(symbol)) continue
    off()
    followed.delete(symbol)
  }
  for (const symbol of wanted) if (!followed.has(symbol)) followed.set(symbol, venue.quote(symbol).subscribe(() => changed()))
})

/** How many dialogs about a trade are open, also those that no line and no table asked for. */
let dialogs = 0
export function dialogOpened() {
  dialogs++
  return () => void dialogs--
}

/** Whether the user is in the middle of a trade: holds a line, has a plan, or a dialog or menu for it is open. */
export const isTrading = () => planner.isBusy() || dialogs > 0 || asking.value !== null || menu.value !== null

venue.connect({ contract, sending: () => planner.isSending() || dialogs > 0 || asking.value !== null, unsaved: () => planner.notice(t.practice.unsaved[venue.mode.value === 'broker' ? 'broker' : 'paper']) })
