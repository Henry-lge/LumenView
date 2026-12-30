import { locale } from '../lang'
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import type { State } from '../api'
import { type DeskStore, useDesk } from '../desk'
import { Icon } from '../icons'
import { now, useCell } from '../live'
import { calendar } from '.'
import { lineChoices, type News, newsFor, type Release, sourceNames, warnChoices } from './news'
import { Sources } from './Source'
import { w } from './words'

const day = 86_400_000
const dayName = new Intl.DateTimeFormat(locale, { weekday: 'long', day: 'numeric', month: 'long', timeZone: 'UTC' })
const clock = (ms: number) => new Date(ms).toISOString().slice(11, 16)

/** The figures of this week, by day. */
export function CalendarPanel({ desk, symbol, state }: { desk: DeskStore; symbol: string; state: State }) {
  const { news } = useDesk(desk)
  const agenda = useSyncExternalStore(calendar.subscribe, calendar.snapshot)
  const at = useCell(now)
  const [open, setOpen] = useState(false)
  // Unknown until the first quote of the broker.
  const shift = state.clockOffset === null ? -new Date(at).getTimezoneOffset() * 60_000 : state.clockOffset * 1000
  const today = Math.floor((at + shift) / day)
  // Since Monday.
  const monday = (today - ((today + 3) % 7)) * day - shift
  const releases = (news.own && symbol ? newsFor(symbol, agenda.releases, 'holiday') : agenda.releases)
    .filter((r) => r.at >= monday && (news.all || r.impact === 'high' || r.impact === 'medium'))
  const next = releases.find((r) => r.at >= at)
  const days = new Map<number, Release[]>()
  for (const r of releases) {
    const d = Math.floor((r.at + shift) / day)
    days.set(d, [...(days.get(d) ?? []), r])
  }
  // Begins at what comes next, once.
  const first = useRef<HTMLLIElement>(null)
  const loaded = agenda.read !== null
  useEffect(() => void first.current?.scrollIntoView({ block: 'center' }), [loaded])
  const title = (d: number) => `${d === today ? `${w.today}, ` : d === today + 1 ? `${w.tomorrow}, ` : ''}${dayName.format(d * day)}`
  return (
    <section className="calendar" aria-label={w.panel}>
      <header className="side-head">
        <h1>{w.panel}</h1>
        {agenda.on && <button className="icon" aria-expanded={open} aria-label={w.settings} title={w.settings} onClick={() => setOpen(!open)}><Icon name="settings" size={16} /></button>}
      </header>
      {open && agenda.on && <Settings news={news} onChange={desk.setNews} />}
      {agenda.on && (
        <div className="choices">
          {symbol && <label><input type="checkbox" checked={news.own} onChange={(e) => desk.setNews({ own: e.target.checked })} />{w.own(symbol)}</label>}
          <label><input type="checkbox" checked={news.all} onChange={(e) => desk.setNews({ all: e.target.checked })} />{w.all}</label>
        </div>
      )}
      {agenda.failed && agenda.read !== null && <p className="hint warn note">{w.old(`${dayName.format(agenda.read + shift)}, ${clock(agenda.read + shift)}`)}</p>}
      {!agenda.on ? <Sources /> : releases.length === 0 ? (
        <div className="none-yet"><Icon name="calendar" size={28} width={1.5} /><p>{agenda.read !== null ? w.none : agenda.failed ? w.failed : w.loading}</p></div>
      ) : (
        <div className="scroll">
          {[...days].map(([d, all]) => (
            <section key={d}>
              <h2>{title(d)}</h2>
              <ul>
                {all.map((r) => (
                  <li key={`${r.at} ${r.currency} ${r.title}`} ref={r === next ? first : undefined} className={`${r.impact}${r.at < at ? ' over' : ''}${r === next ? ' next' : ''}`}>
                    <time>{r.impact === 'holiday' ? w.allDay : clock(r.at + shift)}</time>
                    <i title={w.impact[r.impact]} role="img" aria-label={w.impact[r.impact]} />
                    <b>{r.currency}</b>
                    <span>{r.title}
                      {(r.forecast || r.previous) && <small>{[r.forecast && `${w.forecast} ${r.forecast}`, r.previous && `${w.previous} ${r.previous}`].filter(Boolean).join(' · ')}</small>}
                    </span>
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}
      {agenda.on && <p className="hint foot"><Icon name="info" size={15} /><span>{state.clockOffset === null ? w.weekLocal : w.week}</span></p>}
    </section>
  )
}

function Settings({ news, onChange }: { news: News; onChange: (part: Partial<News>) => void }) {
  return (
    <div className="settings">
      <div className="from"><span>{w.source}<small>{sourceNames.forexFactory}</small></span><button type="button" onClick={() => void calendar.choose(null).catch(() => {})}>{w.turnOff}</button></div>
      <label>{w.lines}<select value={news.lines} onChange={(e) => onChange({ lines: e.target.value as News['lines'] })}>{lineChoices.map((x) => <option key={x} value={x}>{w.lineChoices[x]}</option>)}</select></label>
      <label>{w.warn}<select value={news.warn} onChange={(e) => onChange({ warn: Number(e.target.value) })}>{warnChoices.map((n) => <option key={n} value={n}>{w.warnChoice(n)}</option>)}</select></label>
    </div>
  )
}
