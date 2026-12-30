import { type ReactNode, useId, useState } from 'react'
import { useAway } from '../away'
import { Icon } from '../icons'
import { live, now, useCell } from '../live'
import { venue } from '../practice/venue'
import { type LimitStatus, type Profile, rulesApi, type Status } from './model'
import { clockTime, dailySays, duration, gainName, gainSays, goal, left, maxSays, mood, readMoney, type Row, sentence, share, whole } from './text'
import './rules.css'
import { w } from './words'

export interface Known { accountId: string; profile: Profile; status: Status | null; currency: string }

/** The rules of the account at the broker, null while the user practises or without any. */
export function useRules(): Known | null {
  const view = useCell(live.rules)
  const portfolio = useCell(live.portfolio)
  const mode = useCell(venue.mode)
  if (mode !== 'broker' || !view.profile || !view.accountId || view.accountId !== portfolio?.accountId) return null
  return { accountId: view.accountId, profile: view.profile, status: view.status, currency: portfolio.currency }
}

/** The line about the lock, below the top bar. */
export function LockLine({ onWhat }: { onWhat?: () => void }) {
  const known = useRules()
  const at = useCell(now)
  const { locked, lockedUntil } = known?.status ?? {}
  const limit = locked && known!.status![locked]
  if (!known || !locked || !limit) return null
  return (
    <div className="lock-line" role="status">
      <Icon name="lock" size={15} />
      <b>{w.banner(w.limits[locked], whole(limit.limit, known.currency))}</b>
      <span>{lockedUntil ? w.freeAt(clockTime(known.profile.reset.minutes), duration(lockedUntil - at)) : w.untilRestart}</span>
      {onWhat && <button className="link" onClick={onWhat}>{w.whatIsIt}</button>}
    </div>
  )
}

interface FieldProps { onCard: () => void; onRules: () => void }

/** In the top bar, as long as the account has rules. */
export function RulesField({ onCard, onRules }: FieldProps) {
  const known = useRules()
  const [open, setOpen] = useState(false)
  const box = useAway(open, () => setOpen(false))
  if (!known) return null
  const { profile: p, status: s, currency } = known
  const target = s && goal(s)
  const part = (name: string, l: LimitStatus | null | undefined) => <span>{name}<b className={toneOf(l)}>{l ? left(l.left, currency) : w.unknown}</b></span>
  const run = (what: () => void) => () => { setOpen(false); what() }
  return (
    <div className={`drop rules-field ${s?.locked ? 'locked' : ''}`} ref={box}>
      <button aria-expanded={open} aria-label={`${w.title}: ${sentence(s)}`} title={w.title} onClick={() => setOpen(!open)}>
        <Icon name={s?.locked ? 'lock' : 'shield'} size={15} />
        {p.daily && part(w.day, s?.daily)}
        {p.max && part(w.all, s?.max)}
        {p.target && <span>{w.goal}<b>{target === null ? w.unknown : share(target)}</b></span>}
        {!p.daily && !p.max && !p.target && <span><b>{p.name || w.title}</b></span>}
        <Icon name={open ? 'chevron-up' : 'chevron-down'} size={13} />
      </button>
      {open && (
        <div className="menu" role="group" aria-label={w.title}>
          <header><strong>{p.name || w.title}</strong><Mood s={s} /></header>
          <Limits p={p} s={s} currency={currency} />
          {s?.target && <><hr /><Target s={s} currency={currency} says={gainSays(s, currency) ? `${gainName(p, currency)}: ${gainSays(s, currency)}` : null} /></>}
          <footer>
            <button className="link" onClick={run(onCard)}>{w.openCard}</button>
            <button className="link quiet" onClick={run(onRules)}><Icon name="settings" size={14} />{w.openRules}</button>
          </footer>
        </div>
      )}
    </div>
  )
}

const toneOf = (l: LimitStatus | null | undefined) => (l?.level === 'broken' ? 'bad' : l?.level === 'warn' ? 'warned' : '')

function Mood({ s }: { s: Status | null }) {
  const now = mood(s)
  const text = { fine: w.kept, warn: null, broken: w.notKept, unknown: w.notKnown }[now]
  const warned = s?.max?.level === 'warn' ? 'max' : 'daily'
  return (
    <span className={`chip mood ${now}`}>
      <Icon name={now === 'fine' ? 'check' : now === 'broken' ? 'x' : now === 'warn' ? 'triangle-alert' : 'clock'} size={12} width={2.5} />{text ?? w.used(w.limits[warned], share(Math.floor(s?.[warned]?.used ?? 0)))}
    </span>
  )
}

/** Name and number, how much of it is left, and one line more. */
function Measure({ name, value, part, tone = '', children }: { name: string; value: string; part: number | null; tone?: string; children?: ReactNode }) {
  return (
    <div className={`measure ${tone}`}>
      <p><span>{name}</span><b>{value}</b></p>
      {part !== null && <span className="rail-of" role="img" aria-label={`${name}: ${value}`}><i style={{ width: `${Math.max(0, Math.min(1, part)) * 100}%` }} /></span>}
      {children && <small>{children}</small>}
    </div>
  )
}

export function Limits({ p, s, currency }: { p: Profile; s: Status | null; currency: string }) {
  const at = useCell(now)
  if (!s) return <p className="hint">{w.reading}</p>
  const one = (kind: 'daily' | 'max', name: string, says: string) => {
    const l = s[kind]!
    return (
      <Measure name={name} value={left(l.left, currency)} part={l.left === null ? null : l.left / l.limit} tone={toneOf(l)}>
        {says}{l.approximate && <Approximate kind={kind} />}
      </Measure>
    )
  }
  return (
    <>
      {s.daily && one('daily', w.leftToday, dailySays(s.daily, s, at, currency))}
      {s.max && one('max', w.leftAll, maxSays(s.max, p, currency))}
      {s.mismatch !== null && <p className="note"><Icon name="triangle-alert" size={16} /><span>{w.mismatch(whole(Math.abs(s.mismatch), currency))}</span></p>}
    </>
  )
}

export const Target = ({ s, currency, says }: { s: Status; currency: string; says?: string | null }) => {
  const x = s.target!
  return (
    <Measure name={w.target} value={w.of(whole(x.gained, ''), whole(x.target, currency))} part={x.gained / x.target} tone="goal">
      {says ?? (x.reached ? w.reached : w.more(whole(Math.ceil(x.left), currency)))}
    </Measure>
  )
}

/** A value that LumenView could not see itself. The provider shows the right one. */
function Approximate({ kind }: { kind: 'daily' | 'max' }) {
  const { accountId } = useCell(live.rules)
  const [open, setOpen] = useState(false)
  const [text, setText] = useState('')
  const [bad, setBad] = useState(false)
  const id = useId()
  const save = async () => {
    const value = readMoney(text)
    if (value === null || !(value > 0) || !accountId) return setBad(true)
    try {
      await (kind === 'daily' ? rulesApi.correct(accountId, value, null) : rulesApi.correct(accountId, null, value))
      setOpen(false)
    } catch {
      setBad(true)
    }
  }
  return (
    <span className="approximate">
      <em title={w.correctHint}>{w.approximate}</em>
      <button className="link" aria-expanded={open} onClick={() => setOpen(!open)}>{w.correct}</button>
      {open && (
        <span className="correct">
          <span>{w.correctHint}</span>
          <label htmlFor={id}>{kind === 'daily' ? w.correctBase : w.correctPeak}</label>
          <span>
            <input id={id} inputMode="decimal" autoComplete="off" value={text} aria-invalid={bad} onChange={(e) => { setText(e.target.value); setBad(false) }} onKeyDown={(e) => e.key === 'Enter' && void save()} />
            <button className="second" onClick={() => void save()}>{w.save}</button>
          </span>
        </span>
      )}
    </span>
  )
}

export function Rows({ rows }: { rows: Row[] }) {
  return (
    <ul className="rule-rows">
      {rows.map((r, i) => (
        <li key={i} className={r.is}>
          <Icon name={r.is === 'ok' ? 'check' : r.is === 'bad' ? 'x' : 'clock'} size={14} width={r.is === 'open' ? 1.75 : 2.5} /><span>{r.name}</span><span title={r.value}>{r.value}</span>
        </li>
      ))}
    </ul>
  )
}
