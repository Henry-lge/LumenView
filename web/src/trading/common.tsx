import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { caretToEnd } from '../away'
import type { OrderResult } from '../core/trade'
import { Icon } from '../icons'
import { tag } from '../practice/tag'
import { t } from '../strings'
import { dialogOpened } from './ask'
import { attempt, describe, isGood } from './send'
import { RealMoney } from './Money'
import { onlyFresh } from './keys'

export { describe }
export { parse, shown } from './numbers'

export function NumberField({ label, value, onChange, invalid, placeholder, autoFocus, onClear }: {
  label: string
  value: string
  onChange: (text: string) => void
  invalid?: boolean
  placeholder?: string
  autoFocus?: boolean
  /** Shows a cross while there is something to clear. */
  onClear?: () => void
}) {
  const id = useId()
  return (
    <div className="number">
      <label htmlFor={id}>{label}</label>
      <input id={id} inputMode="decimal" autoComplete="off" value={value} placeholder={placeholder} autoFocus={autoFocus} aria-invalid={invalid} onChange={(e) => onChange(e.target.value)} />
      {onClear && value && <button type="button" className="icon" aria-label={t.clear(label)} title={t.clear(label)} onClick={onClear}><Icon name="x" size={14} /></button>}
    </div>
  )
}

/**
 * Sends once per click and holds the outcome. Without an answer of the program
 * nobody knows what happened, so that counts as unknown.
 */
export function useSend(send: () => Promise<OrderResult>, done: (result: OrderResult) => void) {
  const [busy, setBusy] = useState(false)
  const [result, setResult] = useState<OrderResult | null>(null)
  const [error, setError] = useState<string | null>(null)
  const running = useRef(false)
  async function run() {
    if (running.current) return
    running.current = true
    setBusy(true)
    setError(null)
    const { result: r, error: why } = await attempt(send)
    running.current = false
    if (r && isGood(r)) return done(r)
    setResult(r)
    setError(why)
    setBusy(false)
  }
  return { busy, result, error, run }
}

interface DialogProps {
  title: string
  side?: string
  confirm: string
  disabled?: boolean
  digits: number
  sending: ReturnType<typeof useSend>
  /** All is sent, only closing is left. */
  finished?: boolean
  /** With the outcome if something was sent. */
  onClose: (result: OrderResult | null) => void
  children: ReactNode
}

/** Nothing is sent before its button is pressed, and it stays open until the outcome is known. */
export function TradeDialog({ title, side, confirm, disabled, digits, sending, finished, onClose, children }: DialogProps) {
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    dialog.current?.showModal()
    caretToEnd()
    return dialogOpened()
  }, [])
  const { busy, result, error, run } = sending
  return (
    <dialog
      ref={dialog}
      className="trade"
      aria-labelledby="trade-title"
      onCancel={(e) => {
        e.preventDefault()
        if (!busy) onClose(result)
      }}
    >
      <form
        onKeyDown={onlyFresh}
        onSubmit={(e) => {
          e.preventDefault()
          if (!disabled && !result && !finished) void run()
        }}
      >
        <h1 id="trade-title">{title}</h1>
        <RealMoney />
        {children}
        {error && <p className="error" role="alert">{error}</p>}
        {result && <p className={result.status === 'partial' ? 'warn' : 'error'} role="alert">{describe(result, digits)}</p>}
        <footer>
          <button type="button" disabled={busy} onClick={() => onClose(result)}>{result || finished ? t.trade.close : t.cancel}</button>
          {!result && !finished && <button className={`primary ${side ?? ''}`} disabled={busy || disabled}>{busy ? t.trade.sending : tag(confirm)}</button>}
        </footer>
      </form>
    </dialog>
  )
}

export function Rows({ rows }: { rows: [string, ReactNode][] }) {
  return (
    <dl>
      {rows.map(([name, value]) => (
        <div key={name}><dt>{name}</dt><dd>{value}</dd></div>
      ))}
    </dl>
  )
}
