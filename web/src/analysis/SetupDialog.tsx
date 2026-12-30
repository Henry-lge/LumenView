import { useState } from 'react'
import { useModal } from '../away'
import { Icon } from '../icons'
import { pick } from '../lang'
import { t } from '../strings'
import { parse, shown } from '../trading/numbers'
import { type AnalysisStore, goodSetup, type SetupRules, setupRange, usualSetup, weightRange } from './store'
import { checkShort, setupNames } from './words'

const words = pick({
  title: 'Setup', weights: 'Gewichte', weightsHint: 'Wie stark jede Prüfung zählt, im Vergleich zu den anderen. Mit 0 fällt sie weg.',
  kinds: 'Gesuchte Setups', sessions: 'Sessions, die zählen', asia: 'Asia', london: 'London', newYork: 'New York', limits: 'Grenzen',
  fields: {
    watch: ['Beobachten ab', 'von 10'], active: ['Aktiv ab', 'von 10'], recent: ['Sweep und CHoCH gelten', 'Kerzen'], volume: ['Volumen ab', '×'],
    near: ['Zone höchstens entfernt', 'ATR'], leastStop: ['Stop mindestens', 'ATR'], reward: ['Ziel mindestens', 'R'], rangeReward: ['Ziel in der Range', 'R'], edge: ['Rand der Range', '%'],
  },
  order: '„Aktiv“ darf nicht unter „Beobachten“ liegen.', none: 'Mindestens eine Prüfung muss zählen.',
  note: 'Gilt für alle Symbole, auch für Alarme und die KI.',
}, {
  title: 'Setup', weights: 'Weights', weightsHint: 'How much each check counts against the others. With 0 it is left out.',
  kinds: 'Setups to look for', sessions: 'Sessions that count', asia: 'Asia', london: 'London', newYork: 'New York', limits: 'Limits',
  fields: {
    watch: ['Watch from', 'of 10'], active: ['Active from', 'of 10'], recent: ['Sweep and CHoCH count for', 'candles'], volume: ['Volume from', '×'],
    near: ['Zone at most away', 'ATR'], leastStop: ['Stop at least', 'ATR'], reward: ['Target at least', 'R'], rangeReward: ['Target in a range', 'R'], edge: ['Edge of the range', '%'],
  },
  order: '"Active" cannot be below "Watch".', none: 'At least one check has to count.',
  note: 'Applies to all symbols, also to alerts and the AI.',
})
const checks = ['htfBias', 'sweep', 'choch', 'zone', 'volume', 'session'] as const
const limits = ['watch', 'active', 'recent', 'volume', 'near', 'leastStop', 'reward', 'rangeReward', 'edge'] as const
const kinds = ['sweepChochOrderBlock', 'fvgRetest', 'rangePlay'] as const
const sessions = ['asia', 'london', 'newYork'] as const

export const textsOf = <K extends string>(names: readonly K[], from: Record<K, number>) => Object.fromEntries(names.map((k) => [k, shown(from[k])])) as Record<K, string>
export const numbersOf = <K extends string>(names: readonly K[], from: Record<K, string>) => Object.fromEntries(names.map((k) => [k, parse(from[k]) ?? NaN])) as Record<K, number>
const within = (n: number, [least, most]: readonly [number, number]) => n >= least && n <= most

/** How the setup is judged. */
export function SetupDialog({ store, onClose }: { store: AnalysisStore; onClose: () => void }) {
  const box = useModal('section input')
  const begin = (x: SetupRules) => ({ weights: textsOf(checks, x.weights), limits: textsOf(limits, x), kinds: x.kinds, sessions: x.sessions })
  const [now, setNow] = useState(() => begin(store.snapshot().setup))
  const read: SetupRules = { ...numbersOf(limits, now.limits), weights: numbersOf(checks, now.weights), kinds: now.kinds, sessions: now.sessions }
  const good = goodSetup(read)
  const whole = (k: (typeof limits)[number]) => k !== 'watch' && k !== 'active' && k !== 'recent' || Number.isInteger(read[k])
  const problem = read.active < read.watch ? words.order : checks.every((k) => read.weights[k] === 0) ? words.none : null
  const field = (label: string | undefined, unit: string | undefined, value: string, bad: boolean, set: (text: string) => void) => (
    <label key={label}>{label}
      <span className="unit wide"><input inputMode="decimal" autoComplete="off" value={value} aria-invalid={bad} onChange={(e) => set(e.target.value)} /><span>{unit}</span></span>
    </label>
  )
  const turn = (label: string, on: boolean, set: (on: boolean) => void) => (
    <label key={label} className="switch"><span>{label}</span><input type="checkbox" role="switch" checked={on} onChange={(e) => set(e.target.checked)} /></label>
  )
  return (
    <dialog ref={box} className="settings" aria-labelledby="setup-settings" onCancel={onClose}>
      <form onSubmit={(e) => {
        e.preventDefault()
        if (!good) return
        void store.change({ setup: read })
        onClose()
      }}>
        <header>
          <h1 id="setup-settings">{words.title}</h1>
          <button type="button" className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={17} /></button>
        </header>
        <section>
          <h2>{words.weights}</h2>
          <p className="hint">{words.weightsHint}</p>
          {checks.map((k) => field(checkShort[k][0], '', now.weights[k], !within(read.weights[k], weightRange), (x) => setNow({ ...now, weights: { ...now.weights, [k]: x } })))}
        </section>
        <section>
          <h2>{words.kinds}</h2>
          {kinds.map((k) => turn(setupNames[k], now.kinds[k], (on) => setNow({ ...now, kinds: { ...now.kinds, [k]: on } })))}
        </section>
        <section>
          <h2>{words.sessions}</h2>
          {sessions.map((k) => turn(words[k], now.sessions[k], (on) => setNow({ ...now, sessions: { ...now.sessions, [k]: on } })))}
        </section>
        <section>
          <h2>{words.limits}</h2>
          {limits.map((k) => field(words.fields[k][0], words.fields[k][1], now.limits[k], !within(read[k], setupRange[k]) || !whole(k) || (k === 'active' && read.active < read.watch), (x) => setNow({ ...now, limits: { ...now.limits, [k]: x } })))}
        </section>
        {problem && <p className="error" role="alert">{problem}</p>}
        <p className="card-note"><Icon name="info" size={14} />{words.note}</p>
        <footer>
          <button type="button" className="quiet reset" onClick={() => setNow(begin(usualSetup))}>{t.pine.reset}</button>
          <button type="button" onClick={onClose}>{t.pine.cancel}</button>
          <button className="primary" disabled={!good}>{t.pine.ok}</button>
        </footer>
      </form>
    </dialog>
  )
}
