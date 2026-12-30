import { useEffect, useRef, useState, useSyncExternalStore, type FormEvent, type ReactNode } from 'react'
import { asked, cancelAiOrders, go, leave, type Leaving } from './accounts'
import { api, type KnownAccount, type State } from './api'
import { useAway } from './away'
import { type Frame, isOwn, readFrame, stepOf } from './core/frames'
import { type DeskStore, mostFrames, useDesk } from './desk'
import { timeframes } from './feed'
import { money } from './format'
import type { SymbolInfo } from './api'
import type { CandleChart } from './chart/engine'
import { CompareMenu } from './CompareMenu'
import { ShareMenu } from './ShareMenu'
import { connectionOpen, dataWords } from './data'
import { Icon } from './icons'
import { LookMenu } from './LookMenu'
import { LayoutMenu } from './LayoutMenu'
import { Licenses } from './Licenses'
import { live, useCell } from './live'
import { ModeMenu } from './practice/ModeMenu'
import { ReplayButton } from './practice/ReplayBar'
import { venue } from './practice/venue'
import { AccountRows, RulesField } from './rules'
import { t } from './strings'
import { onlyFresh } from './trading/keys'
import { AccountChip } from './trading/Money'
import { useSum } from './trading/Portfolio'

interface Props {
  desk: DeskStore
  state: State
  symbols: Map<string, SymbolInfo>
  /** The active one, if it shows something. */
  chart: () => CandleChart | null
  small: boolean
  ai: ReactNode
  onSearch: () => void
  onLibrary: () => void
  /** Opens where the rules of the account are set, and where all of them stand. */
  onRules: () => void
  onStanding: () => void
}

export function TopBar({ desk, state, symbols, chart, small, ai, onSearch, onLibrary, onRules, onStanding }: Props) {
  const { scene, active } = useDesk(desk)
  const { symbol } = scene.charts.find((c) => c.id === active)!
  const { store } = desk.tools
  useSyncExternalStore(store.subscribe, store.snapshot)
  return (
    <header className="topbar">
      <button className="symbol" onClick={onSearch} title={t.searchSymbols}><Icon name="search" size={15} />{symbol || t.searchSymbols}</button>
      <hr />
      <Timeframes desk={desk} small={small} />
      <LookMenu desk={desk} chart={chart} />
      <CompareMenu desk={desk} symbols={symbols} />
      <hr />
      <button aria-haspopup="dialog" title={t.pine.indicators} aria-label={t.pine.indicators} onClick={onLibrary}><Icon name="activity" /><span className="label">{t.pine.indicators}</span></button>
      <LayoutMenu store={desk} />
      <ReplayButton />
      <hr />
      <button className="square" title={t.draw.undo} aria-label={t.draw.undo} disabled={!store.canUndo} onClick={store.undo}><Icon name="undo-2" /></button>
      <button className="square" title={t.draw.redo} aria-label={t.draw.redo} disabled={!store.canRedo} onClick={store.redo}><Icon name="redo-2" /></button>
      <ShareMenu chart={chart} />
      <span className="space" />
      {ai}
      <ModeMenu />
      <RulesField onCard={onStanding} onRules={onRules} />
      <Equity />
      <Account state={state} onRules={onRules} />
    </header>
  )
}

/** In a small window these stay, the others are in a menu. */
const important = ['M15', 'H1', 'H4', 'D1']

/** Those of the program's own window. The others have their own, see `Windows.tsx`. */
function Timeframes({ desk, small }: { desk: DeskStore; small: boolean }) {
  const { scene, home } = useDesk(desk)
  const now = scene.charts.find((c) => c.id === home)!.timeframe
  const show = (timeframe: Frame) => {
    desk.activate(home)
    desk.show({ timeframe })
  }
  const [open, setOpen] = useState(false)
  const box = useAway(open, () => setOpen(false))
  const { times } = useDesk(desk)
  const [text, setText] = useState('')
  const [wrong, setWrong] = useState(false)
  const add = (e: FormEvent) => {
    e.preventDefault()
    const frame = readFrame(text)
    setWrong(!frame)
    if (!frame) return
    if (isOwn(frame) && !times.frames.includes(frame)) desk.time({ frames: [...times.frames, frame].slice(-mostFrames) })
    show(frame)
    setText('')
    setOpen(false)
  }
  const own = [...new Set([...times.frames, ...(isOwn(now) ? [now] : [])])].sort((a, b) => stepOf(a) - stepOf(b)).map((name) => ({ name, label: name }))
  const button = (x: { name: Frame; label: string }) => (
    <button key={x.name} aria-pressed={x.name === now} onClick={() => { show(x.name); setOpen(false) }}>{x.label}</button>
  )
  const shown = timeframes.filter((x) => !small || important.includes(x.name) || x.name === now)
  return (
    <nav aria-label={t.timeframes}>
      {shown.map(button)}
      {!small && own.filter((x) => x.name === now).map(button)}
        <div className="drop frames" ref={box}>
          <button className="square" aria-expanded={open} aria-label={t.moreTimeframes} title={t.moreTimeframes} onClick={() => setOpen(!open)}><Icon name="chevron-down" size={14} /></button>
          {open && (
            <div className="menu">
              {small && timeframes.filter((x) => !shown.includes(x)).map(button)}
              {own.map((x) => (
                <div key={x.name}>
                  {button(x)}
                  <button type="button" className="square" title={t.frames.remove(x.name)} aria-label={t.frames.remove(x.name)} onClick={() => desk.time({ frames: times.frames.filter((f) => f !== x.name) })}><Icon name="x" size={14} /></button>
                </div>
              ))}
              <form onSubmit={add}>
                <label>{t.frames.own}<input autoFocus value={text} placeholder={t.frames.example} aria-invalid={wrong} onChange={(e) => { setText(e.target.value); setWrong(false) }} /></label>
                <button className="second">{t.frames.add}</button>
                {wrong && <p role="alert">{t.frames.unknown}</p>}
              </form>
            </div>
          )}
        </div>
    </nav>
  )
}

function Equity() {
  const account = useCell(venue.portfolio)
  const sum = useSum(account)
  if (!account) return null
  return (
    <span className="equity">
      {t.trade.equity} <b>{sum === null ? '–' : money(account.balance + account.credit + sum, account.currency)}</b>
    </span>
  )
}

const phases = { online: t.online, reconnecting: t.reconnecting, failed: t.failed, connecting: t.connecting, loggedOut: t.failed }

/** The connection, and everything that has to do with being signed in. */
export function Account({ state, onRules }: { state: State; onRules?: () => void }) {
  const link = useCell(live.link)
  const [open, setOpen] = useState(false)
  const [licenses, setLicenses] = useState(false)
  const [accounts, setAccounts] = useState<KnownAccount[]>([])
  const leaving = useCell(asked)
  const box = useAway(open, () => setOpen(false))
  useEffect(() => {
    if (open) api.accounts().then(setAccounts, () => {})
  }, [open])
  const phase = link === 'ok' ? state.phase : 'failed'
  const run = (what: () => unknown) => () => {
    setOpen(false)
    what()
  }
  return (
    <div className={`drop account ${phase}`} ref={box}>
      <button aria-expanded={open} title={`${t.accountMenu}: ${state.server}`} onClick={() => setOpen(!open)}>
        <i role="img" aria-label={phases[phase]} />
        <span className="server">{state.server}</span>
        <AccountChip />
        <Icon name="chevron-down" size={14} />
      </button>
      {open && (
        <div className="menu">
          {onRules && <><AccountRows accounts={accounts} onRules={onRules} onDone={() => setOpen(false)} /><hr /></>}
          {(!onRules || phase !== 'online') && <><p><strong>{state.server}</strong>{link === 'ok' ? phases[phase] : t.programGone}</p><hr /></>}
          <button onClick={run(() => connectionOpen.set(true))}>{dataWords.connection}</button>
          {state.phase === 'online' && <button onClick={run(() => api.reconnect().catch(() => {}))}>{t.reconnect}</button>}
          <button onClick={run(() => setLicenses(true))}>{t.licenses}</button>
          <button onClick={run(() => leave(null))}>{t.logout}</button>
        </div>
      )}
      {licenses && <Licenses onClose={() => setLicenses(false)} />}
      {leaving && <Leave key={leaving.warnings[0]!.kind} warnings={leaving.warnings} onLeave={() => void go(leaving.to, leaving.warnings.some((x) => x.kind === 'sending'))} onClose={() => asked.set(null)} />}
    </div>
  )
}

function Leave({ warnings, onLeave, onClose }: { warnings: Leaving[]; onLeave: () => void; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => dialog.current?.showModal(), [])
  return (
    <dialog ref={dialog} className="trade" aria-labelledby="leave-title" onCancel={onClose}>
      <form onKeyDown={onlyFresh} onSubmit={(e) => { e.preventDefault(); onLeave() }}>
        <h1 id="leave-title">{t.accounts.leave}</h1>
        {warnings.map((x) => <p key={x.kind} className="note"><Icon name="triangle-alert" size={16} /><span>{x.kind === 'automation' ? t.accounts.automation(x.count) : x.kind === 'aiOrders' ? t.accounts.aiOrders(x.count) : t.accounts[x.kind === 'unclear' ? 'unclear' : 'underWay']}</span></p>)}
        <footer>
          {warnings.some((x) => x.kind === 'aiOrders') && <button type="button" onClick={cancelAiOrders}>{t.ai.cancelAll}</button>}
          <button type="button" autoFocus onClick={onClose}>{t.accounts.stay}</button>
          <button className="primary">{t.accounts.leaveNow}</button>
        </footer>
      </form>
    </dialog>
  )
}
