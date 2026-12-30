import { type FormEvent, useState, useSyncExternalStore } from 'react'
import { api } from '../api'
import { useModal } from '../away'
import { Icon } from '../icons'
import { pick } from '../lang'
import { live, useCell } from '../live'
import { dayText, hasLimits } from '../rules/form'
import { rulesApi } from '../rules/model'
import { sign } from '../rules/Form'
import { beginOf, readMoney } from '../rules/text'
import { t } from '../strings'
import { parse, shown } from '../trading/numbers'
import { type Limits, limitsDraft, limitsOf, withLimits } from './simulation'
import { type AnalysisStore, goodSimulated, type Origin } from './store'
import { useOrigin } from './studyCards'
import { useStudy } from './study'
import { s } from './studyWords'

const words = pick({
  title: 'Regeln für die Simulation', intro: 'Trag die Regeln deines Prop-Kontos ein. Sie gelten auch für „Kontoregeln“.',
  start: 'Startkapital', daily: 'Tagesverlust-Limit', max: 'Max Drawdown', counts: 'Max Drawdown zählt', fromStart: 'ab Startkapital', fromPeak: 'ab Höchststand',
  perDay: 'Trades am Tag', risk: 'Risiko je Trade', days: 'Handelstage', asBefore: 'wie bisher',
  noStop: 'Das Risiko je Trade geht nur mit Papierkonto und Replay. Bei echten Trades nennt der Broker den ersten Stop nicht.',
  stops: (n: number, of: number) => `Mit Risiko je Trade zählen nur Trades mit bekanntem Stop: ${n} von ${of}.`,
  least: 'Unter 30 Trades zeigt die Karte kein Ergebnis, weil es zu unsicher wäre.',
  noLock: 'Neue Regeln zählen und warnen nur. Dass sie Orders sperren, schaltest du in den Kontoregeln ein.',
  elsewhere: 'In den Kontoregeln steht ein Wert, der so nicht geht. Öffne sie bitte in den Optionen.',
  run: 'Neu rechnen', failed: 'Die Regeln wurden nicht gespeichert. Solange das Konto gesperrt ist, lassen sie sich nicht ändern.', offline: 'Die Kontoregeln sind gerade nicht lesbar. Du kannst nur die Simulation ändern.',
}, {
  title: 'Rules of the simulation', intro: 'Enter the rules of your prop account. They also count for “Account rules”.',
  start: 'Starting balance', daily: 'Daily loss limit', max: 'Max drawdown', counts: 'Max drawdown counts', fromStart: 'from the start', fromPeak: 'from the peak',
  perDay: 'Trades a day', risk: 'Risk per trade', days: 'Trading days', asBefore: 'as before',
  noStop: 'The risk per trade needs the paper account or the replay. For real trades the broker does not tell the first stop.',
  stops: (n: number, of: number) => `With a risk per trade only trades with a known stop count: ${n} of ${of}.`,
  least: 'Below 30 trades the card shows no result, as it would be too uncertain.',
  noLock: 'New rules only count and warn. That they stop orders is turned on in the account rules.',
  elsewhere: 'The account rules hold a value that does not work. Please open them in the options.',
  run: 'Calculate again', failed: 'The rules were not saved. They cannot be changed while the account is locked.', offline: 'The account rules cannot be read right now. You can only change the simulation.',
})

const origins = ['broker', 'paper', 'replay'] as const

/** What the simulation of the account goes by. Its limits are those of the account. */
export function SimulationDialog({ store, onClose }: { store: AnalysisStore; onClose: () => void }) {
  const box = useModal('section input:enabled')
  const portfolio = useCell(live.portfolio)
  const view = useCell(live.rules)
  const { risk } = useSyncExternalStore(store.subscribe, store.snapshot)
  // What was there when the window opened. The balance changes with every trade.
  const [first] = useState(() => ({
    account: view.accountId, before: view.profile, sim: store.snapshot().simulation,
    draft: limitsDraft(view.profile, portfolio?.balance ?? null, risk, Date.now()),
  }))
  const readable = first.account !== null && !view.unreadable
  const [limits, setLimits] = useState<Limits>(() => limitsOf(first.draft))
  const [text, setText] = useState({ perDay: shown(first.sim.perDay), risk: shown(first.sim.risk), days: shown(first.sim.days) })
  const [origin, setOrigin] = useState<Origin>(first.sim.trades)
  const { can, of } = useOrigin()
  const counted = useStudy<'monteCarlo'>({ tool: 'monteCarlo', horizon: 1, runs: 100 })
  const [wrong, setWrong] = useState<ReadonlySet<string>>(new Set())
  const [failed, setFailed] = useState(false)
  const [elsewhere, setElsewhere] = useState(false)
  const [busy, setBusy] = useState(false)
  const from = can(origin) ? origin : 'broker'
  const trades = from === 'broker' ? null : of(from)
  const count = (o: Origin) => (o === 'broker' ? (counted.kind === 'ready' ? counted.value.trades : null) : can(o) ? of(o).length : null)

  const save = async (e: FormEvent) => {
    e.preventDefault()
    const bad = new Set<string>()
    const read = (name: keyof typeof text, empty: number | null) => {
      if (text[name].trim() === '' && name !== 'days') return empty
      const n = parse(text[name])
      if (!goodSimulated[name](n)) bad.add(name)
      return n
    }
    const simulation = { trades: from, perDay: read('perDay', null), risk: read('risk', null), days: read('days', null)! }
    const { account, before, draft } = first
    const now = Date.now()
    setBusy(true)
    setFailed(false)
    setElsewhere(false)
    try {
      let rules: ReturnType<typeof withLimits> = null
      if (readable) {
        rules = withLimits(draft, limits, before, now, null)
        if (rules && 'wrong' in rules) rules.wrong.forEach((x) => bad.add(x))
        // An account that was already traded on began before today.
        const start = readMoney(limits.start)
        if (rules && !before && bad.size === 0 && portfolio && start !== null) {
          const deals = await api.deals(account!, now - 3 * 365 * 86_400_000, now + 2 * 86_400_000)
          const begin = beginOf(start, portfolio.balance, deals, live.state.value?.clockOffset ?? 0)
          if (begin !== null) rules = withLimits({ ...draft, day: dayText(begin) }, limits, before, now, begin)
        }
      }
      setWrong(bad)
      if (bad.size > 0) {
        // Something that only the page of the account rules shows.
        setElsewhere([...bad].some((x) => !['start', 'daily', 'max', 'perDay', 'risk', 'days'].includes(x)))
        return
      }
      if (rules && 'profile' in rules) await rulesApi.set(account!, rules.profile)
      // From now on they belong to this account.
      const taken = rules !== null && !before && hasLimits(risk)
      void store.change({ simulation, ...(taken && { risk: { ...risk, daily: null, max: null, startBalance: null } }) })
      onClose()
    } catch {
      setFailed(true)
    } finally {
      setBusy(false)
    }
  }

  const field = (name: string, label: string, value: string, onChange: (value: string) => void, unit = '', off = false, placeholder = '') => (
    <label>{label}
      <span className="unit"><input inputMode="decimal" autoComplete="off" value={value} placeholder={placeholder} disabled={off} aria-invalid={wrong.has(name)} onChange={(e) => onChange(e.target.value)} />{unit && <span>{unit}</span>}</span>
    </label>
  )
  const limit = (name: 'start' | 'daily' | 'max', unit: string) => field(name, words[name], limits[name], (value) => setLimits({ ...limits, [name]: value }), unit, !readable)
  const { percent } = first.draft
  const money = sign(portfolio?.currency ?? 'EUR')
  const segments = <T,>(label: string, all: readonly [T, string, boolean][], now: T, choose: (x: T) => void) => (
    <div className="full"><span id={`sim-${label}`}>{label}</span>
      <div className="segments" role="group" aria-labelledby={`sim-${label}`}>
        {all.map(([x, name, on]) => <button type="button" key={name} aria-pressed={x === now} disabled={!on} onClick={() => choose(x)}>{name}</button>)}
      </div>
    </div>
  )
  return (
    <dialog ref={box} className="settings sim-rules" aria-labelledby="simulation-title" onCancel={onClose}>
      <form onSubmit={(e) => void save(e)}>
        <header>
          <h1 id="simulation-title">{words.title}</h1>
          <button type="button" className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={17} /></button>
        </header>
        <p className="intro">{readable ? words.intro : words.offline}</p>
        <section>
          {limit('start', money)}{limit('daily', percent.daily ? '%' : money)}{limit('max', percent.max ? '%' : money)}
          {segments(words.counts, [[false, words.fromStart, readable], [true, words.fromPeak, readable]], limits.peak, (peak) => setLimits({ ...limits, peak }))}
        </section>
        <section>
          {field('perDay', words.perDay, text.perDay, (perDay) => setText({ ...text, perDay }), '', false, words.asBefore)}
          {field('risk', words.risk, from === 'broker' ? '' : text.risk, (value) => setText({ ...text, risk: value }), '%', from === 'broker', from === 'broker' ? '–' : words.asBefore)}
          {field('days', words.days, text.days, (days) => setText({ ...text, days }))}
          {segments(s.source, origins.map((o) => [o, count(o) === null ? s.sources[o] : `${s.sources[o]} (${count(o)})`, can(o)]), from, setOrigin)}
          <p className="hint">{trades === null ? words.noStop : words.stops(trades.filter((x) => x.stopLoss).length, trades.length)}</p>
        </section>
        <p className="card-note"><Icon name="info" size={14} />{words.least}{readable && !first.before && ` ${words.noLock}`}</p>
        {failed && <p className="error" role="alert">{words.failed}</p>}
        {elsewhere && <p className="error" role="alert">{words.elsewhere}</p>}
        <footer>
          <button type="button" onClick={onClose}>{t.pine.cancel}</button>
          <button className="primary" disabled={busy}>{words.run}</button>
        </footer>
      </form>
    </dialog>
  )
}
