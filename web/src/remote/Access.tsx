import { locale } from '../lang'
import { type FormEvent, useCallback, useEffect, useState } from 'react'
import { ApiError, call, type SymbolInfo } from '../api'
import type { Tools } from '../chart/tools'
import type { OrderRequest, OrderResult, TradeError } from '../core/trade'
import { lots, price } from '../format'
import { Icon } from '../icons'
import { live, useCell } from '../live'
import { t } from '../strings'
import { NumberField, parse, shown } from '../trading/common'
import { aiTickets, atBroker, endsPermission, latest } from './access'
import { removeAiDrawings } from './commands'
import { planner } from '../trading/ask'

interface Policy {
  enabled: boolean
  /** null: all. Each limit is off with null. */
  symbols: string[] | null
  requireStopLoss: boolean
  maxVolume: number | null
  maxRiskPerOrder: number | null
  maxMarginPerOrder: number | null
  maxOpen: number | null
  maxDailyLoss: number | null
  maxDeviationPoints: number | null
}

type Action =
  | { place: OrderRequest }
  | { modify: { ticket: string } }
  | { cancel: { ticket: string } }
  | { close: { ticket: string; volume: number | null } }

type LogEvent =
  | { type: 'refused'; client: string; action: Action; error: { code: TradeError } }
  | { type: 'intent'; client: string; action: Action }
  | { type: 'outcome'; result: OrderResult }
  | { type: 'notSent'; error: { code: TradeError } }
  | { type: 'policy'; policy: Policy }
  | { type: 'stopped'; stopped: boolean }
  | { type: 'clearing'; done: boolean; unclear?: string[] }
  | { type: 'acknowledged' | 'mixedClose' | 'lost' | 'untraced' }

/** What crates/app/src/ai.rs tells. */
interface Access {
  url: string
  token: string
  accountId: string | null
  currency: string | null
  /** null: the broker does not tell. */
  isDemo: boolean | null
  marginMode: 'hedging' | 'netting' | 'exchange' | null
  status: {
    policy: Policy
    stopped: boolean
    unknownOrders: string[]
    unknownPending: string[]
    unknownTickets: string[]
    mixedCloses: string[]
    historyLost: boolean
    ownedTickets: string[]
    cancelling: boolean
  } | null
  log: { time: number; event: LogEvent }[]
}

const refresh = 3000

/** What an AI outside may do here, read again and again. */
export function useAiAccess() {
  const [last, setLast] = useState<Access | null>(null)
  const account = useCell(live.portfolio)?.accountId ?? null
  const load = useCallback(() => {
    const now = () => live.portfolio.value?.accountId ?? null
    return call<Access>('ai/state').then((answer) => setLast((before) => latest(before, answer, now())), () => setLast((before) => latest(before, null, now())))
  }, [])
  useEffect(() => {
    void load()
    const timer = setInterval(() => void load(), refresh)
    return () => clearInterval(timer)
  }, [load])
  const access = latest(last, null, account)
  useEffect(() => aiTickets.set(access?.accountId && access.status ? { accountId: access.accountId, tickets: access.status.ownedTickets } : null), [access])
  return { access, load }
}

type Ai = ReturnType<typeof useAiAccess>

function useAtBroker() {
  return atBroker(useCell(live.portfolio), useCell(aiTickets))
}

/** In the top bar, with the emergency stop in reach as long as an AI may trade. */
export function AiStatus({ ai: { access, load }, onOpen }: { ai: Ai; onOpen: () => void }) {
  const stopped = access?.status?.stopped === true
  const cancelling = access?.status?.cancelling === true
  const { orders } = useAtBroker()
  const allowed = access?.status?.policy.enabled === true
  if (!stopped && !allowed && !cancelling && orders.length === 0) return null
  const text = cancelling ? t.ai.cancellingShort : stopped ? t.ai.stopped : allowed ? t.ai.allowed : t.ai.restingShort(orders.length)
  return (
    <span className="ai">
      <button className="chip" title={t.ai.title} aria-label={text} onClick={onOpen}><Icon name="bot" size={14} /><span className="label">{text}</span></button>
      {!stopped && <StopButton onDone={load} />}
    </span>
  )
}

/** The page for the access of an AI. The account can end while it is open. */
export function AiPage({ ai: { access, load }, symbols, tools, onClose }: { ai: Ai; symbols: Map<string, SymbolInfo>; tools: Tools; onClose: () => void }) {
  if (!access?.status || !access.accountId) return <p className="intro">{t.ai.noAccount}</p>
  return <Form key={access.accountId} access={{ ...access, status: access.status, accountId: access.accountId }} symbols={symbols} tools={tools} onChange={load} onClose={onClose} />
}

/** The emergency stop. It always tells what came of it. */
export const stopAi = () => call('ai/stop').then(() => planner.notice(t.ai.stopDone), () => planner.notice(t.ai.stopFailed))

/** Also counts if the log cannot be written, so the state is read again either way. */
function StopButton({ onDone }: { onDone: () => Promise<void> }) {
  return <button type="button" className="stop" title={t.ai.stopHint} onClick={() => void stopAi().then(onDone)}><Icon name="octagon-x" size={14} />{t.ai.stop}</button>
}

const numbers = ['maxVolume', 'maxRiskPerOrder', 'maxDailyLoss', 'maxMarginPerOrder', 'maxOpen', 'maxDeviationPoints'] as const
const whole: readonly string[] = ['maxOpen', 'maxDeviationPoints']

interface FormProps {
  access: Access & { status: NonNullable<Access['status']>; accountId: string }
  symbols: Map<string, SymbolInfo>
  tools: Tools
  onChange: () => Promise<void>
  onClose: () => void
}

function Form({ access, symbols, tools, onChange, onClose }: FormProps) {
  const { status, accountId, currency, isDemo } = access
  const [enabled, setEnabled] = useState(status.policy.enabled)
  const [names, setNames] = useState((status.policy.symbols ?? []).join(', '))
  const [stopLoss, setStopLoss] = useState(status.policy.requireStopLoss)
  const [texts, setTexts] = useState(() => Object.fromEntries(numbers.map((n) => [n, shown(status.policy[n])])) as Record<(typeof numbers)[number], string>)
  const [message, setMessage] = useState<{ good: boolean; text: string } | null>(null)
  const [removed, setRemoved] = useState<number | null>(null)

  // The stop and its end both take the permission away. What is typed stays.
  const [before, setBefore] = useState(status)
  if (before !== status) {
    setBefore(status)
    if (endsPermission(before, status)) {
      setEnabled(false)
      if (status.stopped) setMessage(null)
    }
  }

  const values = Object.fromEntries(numbers.map((n) => [n, parse(texts[n])])) as Record<(typeof numbers)[number], number | null>
  const wrong = (n: (typeof numbers)[number]) => {
    const value = values[n]
    return value !== null && (Number.isNaN(value) || value <= 0 && n !== 'maxDeviationPoints' || whole.includes(n) && !Number.isInteger(value))
  }
  const chosen = names.split(/[,;\s]+/).filter(Boolean)
  const unknown = chosen.filter((s) => !symbols.has(s))
  const problem = unknown.length ? t.ai.unknownSymbols(unknown.join(', ')) : null

  async function send(name: string, body: object, done: string) {
    try {
      await call(`ai/${name}`, body)
      setMessage({ good: true, text: done })
    } catch (err) {
      const code = err instanceof ApiError ? (err.code as string) : 'program'
      setMessage({ good: false, text: (t.ai.errors as Record<string, string>)[`${name} ${code}`] ?? t.ai.errors.other })
    }
    await onChange()
  }
  function save(e: FormEvent) {
    e.preventDefault()
    if (problem || numbers.some(wrong)) return
    const policy = { ...values, enabled: enabled && !status.stopped, symbols: chosen.length ? [...new Set(chosen)] : null, requireStopLoss: stopLoss }
    void send('policy', { accountId, policy }, enabled ? t.ai.savedOn(kind) : t.ai.savedOff)
  }

  const kind = isDemo === null ? t.ai.unknownAccount : isDemo ? t.ai.demoAccount : t.ai.realAccount
  const limited = stopLoss || chosen.length > 0 || numbers.some((n) => values[n] !== null)
  const command = `claude mcp add --transport http lumenview ${access.url} --header "Authorization: Bearer ${access.token}"`
  const { orders, positions, bare } = useAtBroker()
  const unclear = status.unknownOrders.length + status.unknownTickets.length + status.mixedCloses.length > 0
  return (
    <form className="ai-access" onSubmit={save}>
      <div className="scroll">
        <p className="intro">{t.ai.intro}</p>
        <div className="command">
          <code>{command.replace(access.token, '••••••')}</code>
          <button type="button" className="second" onClick={() => void navigator.clipboard.writeText(command).then(() => setMessage({ good: true, text: t.ai.copied }), () => setMessage({ good: false, text: t.ai.notCopied }))}><Icon name="copy" size={15} />{t.ai.copy}</button>
        </div>
        <p className="hint">{t.ai.connectHint}</p>

        {status.stopped && (
          <section className="attention">
            <p>{t.ai.stoppedText}</p>
            <button type="button" className="second" onClick={() => void send('resume', {}, t.ai.resumed)}>{t.ai.resume}</button>
          </section>
        )}
        {status.cancelling ? (
          <section className="attention"><p>{t.ai.cancellingText(orders)}</p></section>
        ) : !status.policy.enabled && orders.length > 0 && (
          <section className="attention">
            <p>{t.ai.restingText(orders)}</p>
            <button type="button" className="second" onClick={() => void send('cancel', { accountId }, t.ai.cancelStarted)}>{t.ai.cancelAll}</button>
          </section>
        )}
        {!status.policy.enabled && positions.length > 0 && <section className="attention"><p>{t.ai.positionsText(positions, bare)}</p></section>}
        {status.unknownPending.length > 0 && <section className="attention"><p>{t.ai.unclearPending(status.unknownPending.join(', '))}</p></section>}
        {(unclear || status.historyLost) && (
          <section className="attention">
            <p>{status.historyLost ? t.ai.lostText : t.ai.unclearText([...status.unknownOrders, ...status.unknownTickets, ...status.mixedCloses].join(', '))}</p>
            <button type="button" className="second" onClick={() => void send('acknowledge', { accountId }, t.ai.checkedDone)}>{t.ai.checked}</button>
          </section>
        )}

        {access.marginMode !== 'hedging' && <section className="attention"><p>{access.marginMode === null ? t.ai.modeUnknown : t.ai.netting}</p></section>}
        {limited && (
          <section className="attention">
            <p>{t.ai.limitsText}</p>
            <button type="button" className="second" onClick={() => { setNames(''); setStopLoss(false); setTexts(Object.fromEntries(numbers.map((n) => [n, ''])) as typeof texts) }}>{t.ai.noLimits}</button>
          </section>
        )}

        <div className="allow">
          <p><label htmlFor="ai-enabled">{t.ai.enable(kind)}</label><small>{status.stopped ? t.ai.afterStop : status.cancelling ? t.ai.afterCancel : enabled !== status.policy.enabled ? t.ai.notYet : t.ai.ends}</small></p>
          {!status.stopped && <StopButton onDone={onChange} />}
          <input id="ai-enabled" type="checkbox" role="switch" checked={enabled && !status.stopped} disabled={status.stopped || status.cancelling} onChange={(e) => setEnabled(e.target.checked)} />
        </div>
        <p className={isDemo === true ? 'hint' : 'hint real'}>{t.ai.ownRisk(kind)}</p>
        <label className="names"><span>{t.ai.symbols}</span><input value={names} placeholder={t.ai.allSymbols} spellCheck={false} aria-invalid={unknown.length > 0} onChange={(e) => setNames(e.target.value)} /></label>
        <div className="limits">
          {numbers.map((n) => (
            <NumberField key={n} label={t.ai.limits[n](currency ?? '')} value={texts[n]} placeholder={t.ai.noLimit} invalid={wrong(n)} onChange={(text) => setTexts({ ...texts, [n]: text })} />
          ))}
        </div>
        <label className="require"><input type="checkbox" checked={stopLoss} onChange={(e) => setStopLoss(e.target.checked)} />{t.ai.requireStopLoss}</label>
        <p className="hint">{t.ai.fixedRules}</p>

        <h3>{t.ai.log}</h3>
        {access.log.length === 0 ? <p className="hint">{t.ai.emptyLog}</p> : (
          <ol className="log">{access.log.map(({ time, event }, i) => <li key={`${time} ${i}`}><time>{new Date(time).toLocaleString(locale, { dateStyle: 'short', timeStyle: 'medium' })}</time><span>{describe(event)}</span></li>)}</ol>
        )}
      </div>
      {(problem || message) && <p className={`told-now ${problem || !message!.good ? 'error' : 'good'}`} role="status">{problem ?? message!.text}</p>}
      <footer>
        <button type="button" className="reset" onClick={() => setRemoved(removeAiDrawings(tools.store))}>{removed === null ? t.ai.removeDrawings : t.ai.removedDrawings(removed)}</button>
        <button type="button" onClick={onClose}>{t.closeDialog}</button>
        <button className="primary" disabled={problem !== null || numbers.some(wrong)}>{t.ai.save}</button>
      </footer>
    </form>
  )
}

/** With as many digits as the price has. */
const exact = (value: number) => price(value, `${value}`.split('.')[1]?.length ?? 0)

function action(a: Action): string {
  if ('place' in a) {
    const { side, volume, symbol, kind, price: at, stopLimitPrice } = a.place
    const prices = [at, stopLimitPrice].filter((x) => x !== null).map(exact)
    return [side === 'buy' ? t.ai.buy : t.ai.sell, lots(volume), symbol, ...(kind === 'market' ? [] : [t.trade.kinds[kind], prices.join(' / ')])].join(' ')
  }
  if ('modify' in a) return t.ai.modify(a.modify.ticket)
  if ('cancel' in a) return t.ai.cancel(a.cancel.ticket)
  return t.ai.close(a.close.ticket)
}

function describe(e: LogEvent): string {
  switch (e.type) {
    case 'refused': return t.ai.events.refused(e.client, action(e.action), e.error.code === 'tradingDisabled' ? t.ai.events.disabled : t.trade.errors[e.error.code])
    case 'intent': return t.ai.events.intent(e.client, action(e.action))
    case 'outcome': return t.ai.events.outcome[e.result.status]
    case 'notSent': return t.trade.errors[e.error.code]
    case 'policy': return e.policy.enabled ? t.ai.events.allowed(e.policy.symbols?.join(', ') ?? t.ai.allSymbols) : t.ai.events.locked
    case 'stopped': return e.stopped ? t.ai.events.stopped : t.ai.events.resumed
    case 'clearing': return !e.done ? t.ai.events.clearing : e.unclear?.length ? t.ai.unclearPending(e.unclear.join(', ')) : t.ai.events.cleared
    default: return t.ai.events[e.type]
  }
}
