import { type FormEvent, useState } from 'react'
import { useAway } from '../away'
import { Icon, type IconName } from '../icons'
import { useCell } from '../live'
import { t } from '../strings'
import { planner } from '../trading/ask'
import { NumberField, parse, shown } from '../trading/common'
import { type Mode, venue } from './venue'

const icons: Record<Mode, IconName> = { broker: 'landmark', paper: 'flask-conical', replay: 'history' }

/** Which account the buttons trade on. Only the user changes it, and only here and in the strip. */
export function ModeMenu() {
  const mode = useCell(venue.mode)
  const [open, setOpen] = useState(false)
  const box = useAway(open, () => setOpen(false))
  const choose = (to: 'broker' | 'paper') => {
    setOpen(false)
    if (to !== mode && !venue.use(to)) planner.notice(t.practice.notNow)
  }
  return (
    <div className={`drop mode ${mode}`} ref={box}>
      <button aria-expanded={open} title={t.practice.mode} onClick={() => setOpen(!open)}>
        <Icon name={icons[mode]} /><span className="label">{t.practice.names[mode]}</span><Icon name="chevron-down" size={14} />
      </button>
      {open && (
        <div className="menu">
          <h1>{t.practice.mode}</h1>
          {(['broker', 'paper'] as const).map((m) => (
            <button key={m} className="account-choice" aria-pressed={m === mode} onClick={() => choose(m)}>
              <Icon name={icons[m]} /><span>{t.practice.names[m]}<small>{t.practice.hints[m]}</small></span>
            </button>
          ))}
          <Settings />
        </div>
      )}
    </div>
  )
}

function Settings() {
  const now = useCell(venue.choices)
  const [start, setStart] = useState(shown(now.start))
  const [commission, setCommission] = useState(shown(now.commission))
  const [spread, setSpread] = useState(now.spread === null ? '' : shown(now.spread))
  const [sure, setSure] = useState(false)
  const read = { start: parse(start), commission: parse(commission), spread: spread.trim() ? parse(spread) : null }
  const bad = {
    start: read.start === null || !(read.start > 0), commission: read.commission === null || !(read.commission >= 0),
    spread: spread.trim() !== '' && (read.spread === null || !(read.spread >= 0)),
  }
  const save = () => venue.choose({ start: read.start!, commission: read.commission!, spread: read.spread })
  const wrong = bad.start || bad.commission || bad.spread
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (!wrong) save()
  }
  const same = read.start === now.start && read.commission === now.commission && read.spread === now.spread
  return (
    <form onSubmit={submit}>
      <h2>{t.practice.settings}</h2>
      <NumberField label={t.practice.start} value={start} onChange={setStart} invalid={bad.start} />
      <NumberField label={t.practice.commission} value={commission} onChange={setCommission} invalid={bad.commission} />
      <NumberField label={t.practice.spread} value={spread} onChange={setSpread} invalid={bad.spread} placeholder={t.practice.spreadNow} />
      <p>{t.practice.startHint}</p>
      <footer>
        <button
          type="button" className="second" disabled={wrong} onBlur={() => setSure(false)}
          onClick={() => {
            if (!sure) return setSure(true)
            setSure(false)
            if (!venue.canSwitch()) return planner.notice(t.practice.notNow)
            save()
            venue.resetPaper()
          }}
        >
          {sure ? t.practice.resetSure : t.practice.reset}
        </button>
        <button className="primary" disabled={wrong || same}>{t.practice.apply}</button>
      </footer>
    </form>
  )
}
