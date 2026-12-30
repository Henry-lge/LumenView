import { type FormEvent, type ReactNode, useEffect, useId, useState, useSyncExternalStore } from 'react'
import type { AnalysisStore } from '../analysis/store'
import { api, type KnownAccount } from '../api'
import { useAway } from '../away'
import { Icon } from '../icons'
import { Cell, live, useCell } from '../live'
import { copyOf, type Draft, dayText, draftOf, emptyDraft, type Field, hasLimits, readDraft, type Switch, takeOver, type Unit } from './form'
import { type Base, type Follows, type Overview, type Profile, rulesApi, type Unlock, type Zone, zones } from './model'
import { beginOf, readMoney, whole } from './text'
import './rules.css'
import { w } from './words'

/** The account that the page begins with, null for the one in use. */
export const chosen = new Cell<string | null>(null)

const day = 86_400_000

/** The page of the options: every rule is typed by the user, for one account at a time. */
export function RulesPage({ analysis, onClose }: { analysis: AnalysisStore; onClose: () => void }) {
  const active = useCell(live.portfolio)?.accountId ?? null
  const server = useCell(live.state)?.server ?? ''
  const [known, setKnown] = useState<KnownAccount[]>([])
  const [all, setAll] = useState<Overview[] | null>(null)
  const [account, setAccount] = useState(() => chosen.value ?? active)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    chosen.set(null)
    api.accounts().then(setKnown, () => {})
    rulesApi.all().then(setAll, () => setFailed(true))
  }, [])
  if (failed) return <p className="intro error" role="alert">{w.failed}</p>
  if (!account) return <p className="intro">{w.noAccount}</p>
  if (!all) return null
  const accounts = known.some((a) => a.id === active) || !active ? known : [{ id: active, server, ending: '' }, ...known]
  const sorted = [...accounts].sort((a, b) => Number(b.id === active) - Number(a.id === active))
  return (
    <RulesForm
      key={account} account={account} accounts={sorted} active={active} all={all} analysis={analysis} onAccount={setAccount} onClose={onClose}
      onSaved={() => void rulesApi.all().then(setAll, () => {})}
    />
  )
}

interface FormProps {
  account: string
  accounts: KnownAccount[]
  active: string | null
  all: Overview[]
  analysis: AnalysisStore
  onAccount: (id: string) => void
  onSaved: () => void
  onClose: () => void
}

function RulesForm({ account, accounts, active, all, analysis, onAccount, onSaved, onClose }: FormProps) {
  const own = all.find((x) => x.accountId === account) ?? null
  const before = own?.profile ?? null
  const portfolio = useCell(live.portfolio)
  const view = useCell(live.rules)
  const currency = portfolio?.currency ?? 'EUR'
  const { risk } = useSyncExternalStore(analysis.subscribe, analysis.snapshot)
  const isActive = account === active
  const [taken] = useState(() => !before && isActive && hasLimits(risk))
  const [draft, setDraft] = useState<Draft>(() => {
    if (before) return draftOf(before, Date.now())
    const empty = emptyDraft(isActive ? (portfolio?.balance ?? null) : null, Date.now())
    return taken ? takeOver(empty, risk) : empty
  })
  const [touched, setTouched] = useState(before !== null)
  const [begin, setBegin] = useState<number | null>(null)
  const [tried, setTried] = useState(false)
  const [error, setError] = useState(false)
  const [busy, setBusy] = useState(false)
  const start = readMoney(draft.text.start)

  // An account that was already traded on began before today.
  useEffect(() => {
    if (touched || !isActive || !portfolio || start === null || !(start > 0)) return
    let current = true
    const { clockOffset } = live.state.value!
    api.deals(account, Date.now() - 3 * 365 * day, Date.now() + 2 * day).then((deals) => {
      if (!current) return
      const at = beginOf(start, portfolio.balance, deals, clockOffset ?? 0)
      setBegin(at)
      setDraft((d) => ({ ...d, day: dayText(at ?? Date.now()) }))
    }, () => {})
    return () => void (current = false)
    // The balance changes with every trade, but the form is only open for a moment.
  }, [start, touched, isActive, account])

  const read = readDraft(draft, before, Date.now(), begin)
  const wrong = 'wrong' in read && tried ? read.wrong : new Set()
  const change = (part: Partial<Draft>) => setDraft((d) => ({ ...d, ...part }))
  const type = (field: Field) => (value: string) => setDraft((d) => ({ ...d, text: { ...d.text, [field]: value } }))

  const send = async (what: () => Promise<unknown>) => {
    setBusy(true)
    setError(false)
    try {
      await what()
      return true
    } catch {
      setError(true)
      return false
    } finally {
      setBusy(false)
    }
  }
  const save = async (e: FormEvent) => {
    e.preventDefault()
    setTried(true)
    if (!('profile' in read) || !(await send(() => rulesApi.set(account, read.profile)))) return
    // From now on they belong to this account.
    if (taken) void analysis.change({ risk: { ...risk, daily: null, max: null, startBalance: null } })
    onSaved()
    onClose()
  }

  const number = (field: Field, unit: string | Unit, label: string, width?: number, prefix?: string) => (
    <Value
      label={label} value={draft.text[field]} invalid={wrong.has(field)} width={width} prefix={prefix} onChange={type(field)}
      unit={unit in draft.percent ? (draft.percent[unit as Unit] ? '%' : sign(currency)) : unit}
      onUnit={unit in draft.percent ? () => setDraft((d) => ({ ...d, percent: { ...d.percent, [unit]: !d.percent[unit as Unit] } })) : undefined}
    />
  )
  const rule = (name: Switch, title: string, hint: string, control: ReactNode, height = 48) => (
    <Line title={title} hint={hint} height={height} on={draft.on[name]} onSwitch={(on) => setDraft((d) => ({ ...d, on: { ...d.on, [name]: on } }))}>{control}</Line>
  )
  const { on } = draft
  const gainMoney = parseMoney(draft, start)
  // Unless another one was typed, the money that is there now is the new start.
  const anew = isActive && portfolio && start === before?.startBalance ? portfolio.balance : start
  const locked = own?.locked ?? (isActive ? view.status?.locked : null) ?? null
  return (
    <form className="rules-form" onSubmit={(e) => void save(e)}>
      <div className="scroll">
        <div className="top">
          <AccountPick accounts={accounts} account={account} active={active} onChoose={onAccount} />
          <label className="named">
            <input value={draft.name} maxLength={60} aria-label={w.name} onChange={(e) => change({ name: e.target.value })} /><span>{w.name}</span>
          </label>
          <Copy accounts={accounts} all={all.filter((x) => x.accountId !== account)} onCopy={(p) => setDraft((d) => copyOf(p, d, Date.now()))} />
        </div>
        {taken && <p className="note"><Icon name="info" size={16} /><span>{w.taken}</span></p>}
        <div className="columns">
          <div>
            <Group title={w.sections.limits}>
              <Line
                title={w.start}
                hint={<>{w.startHint} <input type="date" aria-label={w.since} value={draft.day} aria-invalid={wrong.has('day')} onChange={(e) => { setTouched(true); change({ day: e.target.value }) }} /></>}
              >
                {number('start', sign(currency), w.start, 130)}
              </Line>
              {rule('daily', w.daily, w.dailyHint, number('daily', 'daily', w.daily))}
              <Line sub off={!on.daily} title={w.base} hint={w.baseHint}><Pick<Base> label={w.base} value={draft.base} names={w.bases} onChange={(base) => change({ base })} /></Line>
              <Line sub off={!on.daily && !on.gainDays && !on.tradingDays && !on.bestDay} title={w.reset} hint={w.resetHint}>
                <span className="clock">
                  <input value={draft.time} aria-label={w.resetTime} aria-invalid={wrong.has('time')} onChange={(e) => change({ time: e.target.value })} />
                  <select aria-label={w.reset} value={draft.zone} onChange={(e) => change({ zone: e.target.value as Zone })}>{zones.map((z) => <option key={z} value={z}>{w.zones[z]}</option>)}</select>
                  <Icon name="chevron-down" size={14} />
                </span>
              </Line>
              {rule('max', w.max, w.maxHint, number('max', 'max', w.max))}
              <Line sub off={!on.max} title={w.follows} hint={w.followsHint}><Pick<Follows> label={w.follows} value={draft.follows} names={w.following} onChange={(follows) => change({ follows })} /></Line>
              <Line sub off={!on.max || draft.follows === 'nothing'} title={w.stops} hint={w.stopsHint(start !== null && start > 0 ? whole(start, currency) : w.start)}>
                <Toggle label={w.stops} on={draft.stops} onChange={(stops) => change({ stops })} />
              </Line>
            </Group>
            <hr />
            <Group title={w.sections.reached}>
              <Line title={w.warnAt} hint={w.warnHint} height={42}>{number('warnAt', '%', w.warnAt)}</Line>
              <Line title={w.lock} hint={w.lockHint}><Toggle label={w.lock} on={draft.lock} onChange={(lock) => change({ lock })} /></Line>
              <Line title={w.early} hint={w.earlyHint} off={!draft.lock}>{number('early', sign(currency), w.early)}</Line>
              <Line title={w.unlock} height={42} off={!draft.lock}><Pick<Unlock> label={w.unlock} width={196} value={draft.unlock} names={w.unlocks} onChange={(unlock) => change({ unlock })} /></Line>
            </Group>
          </div>
          <i />
          <div>
            <Group title={w.sections.goals}>
              {rule('target', w.target, '', number('target', 'target', w.target), 42)}
              {rule('tradingDays', w.tradingDays, '', number('tradingDays', w.units.days, w.tradingDays), 42)}
              {rule('gainDays', w.gainDays, gainMoney === null ? '' : w.gainHint(whole(gainMoney, currency)), number('gain', 'gain', w.gainDays))}
              <Line sub off={!on.gainDays} title={w.gainCount} height={38}>{number('gainCount', w.units.days, w.gainCount)}</Line>
              {rule('bestDay', w.best, w.bestHint, number('bestDay', '%', w.best))}
            </Group>
            <hr />
            <Group title={w.sections.trade}>
              {rule('lots', w.lotsMost, '', number('lots', w.units.lots, w.lotsMost), 42)}
              {rule('openTrades', w.openMost, '', number('openTrades', w.units.trades, w.openMost), 42)}
              {rule('noHedging', w.noHedging, w.noHedgingHint, null)}
              {rule('requireStop', w.requireStop, w.requireStopHint, null)}
              {rule('news', w.noNews, w.noNewsHint, number('news', w.units.minutes, w.noNews, undefined, '±'))}
              {rule('weekend', w.noWeekend, w.noWeekendHint, null)}
              {draft.own.map((o, i) => {
                const put = (part: Partial<typeof o>) => change({ own: draft.own.map((x, k) => (k === i ? { ...x, ...part } : x)) })
                return (
                  <div className="own" key={i}>
                    <input type="checkbox" aria-label={o.name || w.own} checked={o.done} onChange={(e) => put({ done: e.target.checked })} />
                    <input value={o.name} maxLength={60} placeholder={w.own} aria-label={w.own} aria-invalid={wrong.has('own') && !o.name.trim()} onChange={(e) => put({ name: e.target.value })} />
                    <input value={o.text} maxLength={500} placeholder={w.ownText} aria-label={w.ownText} onChange={(e) => put({ text: e.target.value })} />
                    <button type="button" className="icon" aria-label={w.removeOwn(o.name)} title={w.removeOwn(o.name)} onClick={() => change({ own: draft.own.filter((_, k) => k !== i) })}><Icon name="x" size={14} /></button>
                  </div>
                )
              })}
            </Group>
            {draft.own.length < 20 && <button type="button" className="add" onClick={() => change({ own: [...draft.own, { name: '', text: '', done: false }] })}><Icon name="plus" size={15} />{w.own}</button>}
          </div>
        </div>
      </div>
      <footer>
        <div className="about">
          {error ? <span className="error" role="alert">{w.failed}</span> : 'wrong' in read && tried ? <span className="error" role="alert">{w.wrong}</span> : <span>{w.footer}</span>}
          {own && <Sure label={w.restart} sure={w.restartSure(whole(anew ?? 0, currency))} title={w.restartHint} disabled={busy || anew === null || !(anew > 0)} onSure={async () => { if (await send(() => rulesApi.restart(account, anew!))) onClose() }} />}
          {own && <Sure label={w.remove} sure={w.removeSure} title={locked ? w.isLockedNow : undefined} disabled={busy || locked !== null} onSure={async () => { if (await send(() => rulesApi.remove(account))) onClose() }} />}
        </div>
        <button type="button" onClick={onClose}>{w.cancel}</button>
        <button className="primary" disabled={busy}>{w.apply}</button>
      </footer>
    </form>
  )
}

function parseMoney(d: Draft, start: number | null): number | null {
  const value = d.percent.gain ? Number(d.text.gain.replace(',', '.')) : readMoney(d.text.gain)
  if (value === null || !(value > 0)) return null
  return d.percent.gain ? (start !== null && start > 0 ? (value / 100) * start : null) : value
}

/** The sign of a currency, or its name. */
export const sign = (currency: string) => whole(0, currency).replace(/[\d\s  ]/g, '') || currency

/** Has to be pressed twice, because it cannot be taken back. */
export function Sure({ label, sure, title, disabled, className = 'link', onSure }: { label: string; sure: string; title?: string; disabled?: boolean; className?: string; onSure: () => unknown }) {
  const [asked, setAsked] = useState(false)
  return (
    <button type="button" className={className} title={title} disabled={disabled} onBlur={() => setAsked(false)} onClick={() => { setAsked(!asked); if (asked) void onSure() }}>{asked ? sure : label}</button>
  )
}

const Group = ({ title, children }: { title: string; children: ReactNode }) => <section className="group"><h3>{title}</h3>{children}</section>

function Line({ title, hint, height = 48, sub, off, on, onSwitch, children }: {
  title: string; hint?: ReactNode; height?: number; sub?: boolean; /** Has no meaning right now. */ off?: boolean; on?: boolean; onSwitch?: (on: boolean) => void; children?: ReactNode
}) {
  const id = useId()
  return (
    <div className={`line ${sub ? 'sub' : ''} ${off || on === false ? 'off' : ''}`} style={{ minHeight: height }}>
      {onSwitch && <input type="checkbox" role="switch" aria-labelledby={id} checked={on} onChange={(e) => onSwitch(e.target.checked)} />}
      <div><span id={id}>{title}</span>{hint && <small>{hint}</small>}</div>
      <fieldset disabled={off || on === false}>{children}</fieldset>
    </div>
  )
}

const Toggle = ({ label, on, onChange }: { label: string; on: boolean; onChange: (on: boolean) => void }) => (
  <input type="checkbox" role="switch" aria-label={label} checked={on} onChange={(e) => onChange(e.target.checked)} />
)

/** A click on the unit takes the other one. */
function Value({ label, value, unit, width = 104, prefix, invalid, onChange, onUnit }: {
  label: string; value: string; unit: string; width?: number; prefix?: string; invalid: boolean; onChange: (value: string) => void; onUnit?: () => void
}) {
  return (
    <span className={`value ${invalid ? 'bad' : ''}`} style={{ width }}>
      {prefix && <b>{prefix}</b>}
      <input inputMode="decimal" autoComplete="off" aria-label={label} aria-invalid={invalid} value={value} onChange={(e) => onChange(e.target.value)} />
      {onUnit ? <button type="button" title={w.changeUnit} aria-label={`${label}: ${unit}. ${w.changeUnit}`} onClick={onUnit}>{unit}</button> : <span>{unit}</span>}
    </span>
  )
}

function Pick<T extends string>({ label, value, names, width = 178, onChange }: { label: string; value: T; names: Record<T, string>; width?: number; onChange: (value: T) => void }) {
  return (
    <span className="pick" style={{ width }}>
      <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value as T)}>{(Object.keys(names) as T[]).map((x) => <option key={x} value={x}>{names[x]}</option>)}</select>
      <Icon name="chevron-down" size={14} />
    </span>
  )
}

const nameOf = (a: KnownAccount) => (a.ending ? `${a.server} · ${a.ending}` : a.server)

function AccountPick({ accounts, account, active, onChoose }: { accounts: KnownAccount[]; account: string; active: string | null; onChoose: (id: string) => void }) {
  const at = accounts.find((a) => a.id === account)
  const online = useCell(live.state)?.phase === 'online'
  return (
    <span className="account-pick">
      <i className={account === active && online ? 'on' : ''} /><b>{at?.server ?? account}</b>
      <span>{account === active ? w.active : at?.ending}</span><Icon name="chevron-down" size={15} />
      <select aria-label={w.whichAccount} value={account} onChange={(e) => onChoose(e.target.value)}>
        {!at && <option value={account}>{account}</option>}
        {accounts.map((a) => <option key={a.id} value={a.id}>{nameOf(a)}</option>)}
      </select>
    </span>
  )
}

function Copy({ accounts, all, onCopy }: { accounts: KnownAccount[]; all: Overview[]; onCopy: (p: Profile) => void }) {
  const [open, setOpen] = useState(false)
  const box = useAway(open, () => setOpen(false))
  return (
    <div className="drop" ref={box}>
      <button type="button" className="second" aria-expanded={open} onClick={() => setOpen(!open)}><Icon name="copy" size={15} />{w.copy}</button>
      {open && (
        <div className="menu">
          {all.length === 0 && <p className="hint">{w.noOther}</p>}
          {all.map((x) => {
            const at = accounts.find((a) => a.id === x.accountId)
            return <button type="button" key={x.accountId} onClick={() => { setOpen(false); onCopy(x.profile) }}>{x.profile.name || (at ? nameOf(at) : x.accountId)}</button>
          })}
        </div>
      )}
    </div>
  )
}
