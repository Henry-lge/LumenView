import { type ReactNode, useState, useSyncExternalStore } from 'react'
import type { SymbolInfo } from '../api'
import { type DeskStore, shownOf, useDesk } from '../desk'
import { serverFrame } from '../core/frames'
import { labelOf } from '../feed'
import { Icon } from '../icons'
import { useCell } from '../live'
import { locale } from '../lang'
import { venue } from '../practice/venue'
import { type PineStore, usePine } from '../pine'
import { reports } from '../pine/library'
import { t } from '../strings'
import { allow, type Alarms } from '.'
import type { Ways } from '../notify/settings'
import { Add, TellWith } from './Add'
import { End } from './End'
import { type Alarm, longestNote } from './store'
import { endText, nameOf, troubleText, w } from './words'

interface Props { alarms: Alarms; desk: DeskStore; pine: PineStore; symbols: Map<string, SymbolInfo>; onPhone: () => void }

const clockHere = (at: number) => new Date(at).toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' })
const clock = (ms: number) => new Date(ms).toISOString().slice(11, 16)

/** The column with everything that can tell something, and what it told. */
export function AlarmsPanel({ alarms, desk, pine, symbols, onPhone }: Props) {
  const { alarms: list, scene, active, notify } = useDesk(desk)
  const { active: scripts, notices } = usePine(pine)
  const past = useCell(venue.mode) === 'replay'
  useSyncExternalStore(alarms.subscribe, alarms.snapshot)
  const [open, setAdding] = useState(false)
  const adding = open && !past
  const chart = scene.charts.find((c) => c.id === active)!
  const shown = shownOf(scene)
  const fromScripts = scripts.flatMap((a) => {
    const at = shown.find((c) => c.id === a.chart)
    return at && reports(pine.find(a.script)?.source) ? [{ a, at }] : []
  })
  const none = list.length + fromScripts.length === 0
  return (
    <section className="alarms" aria-label={t.alarms.title}>
      <header className="side-head">
        <h1>{t.alarms.title}</h1>
        <button className="icon" aria-expanded={adding} disabled={past} aria-label={t.alarms.add} title={past ? t.practice.replay.noAlarm : t.alarms.add} onClick={() => setAdding(!adding)}><Icon name="plus" size={18} /></button>
      </header>
      {adding && <Add key={chart.symbol} alarms={alarms} pine={pine} ways={notify.ways.alarms} chart={chart.id} info={symbols.get(chart.symbol)} timeframe={serverFrame(chart.timeframe)} onDone={() => setAdding(false)} />}
      {!adding && <div className="scroll">
        {past && <p className="hint full">{t.practice.replay.noAlarm}</p>}
        {!alarms.room() && <p className="hint warn full">{t.alarms.full}</p>}
        {none && (
          <div className="none-yet">
            <Icon name="bell" size={28} width={1.5} />
            <strong>{t.alarms.none}</strong>
            <p>{t.alarms.noneHint}</p>
          </div>
        )}
        <ul>
          {list.map((a) => {
            const name = nameOf(a)
            const trouble = alarms.trouble(a.id)
            const hints = [(a.kind === 'spread' || a.kind === 'trades' || a.kind === 'session' || a.kind === 'killzone') && !a.often && w.oftenSmall.every, !symbols.has(a.symbol) && t.alarms.unknown, a.often && w.oftenSmall[a.often], a.kind === 'trades' && w.estimate, a.mute !== undefined && a.mute > Date.now() && w.mutedUntil(clockHere(a.mute)), a.until !== undefined && (alarms.over(a) ? w.over : w.ends(endText(a.until)))].filter(Boolean)
            return (
              <Row
                key={a.id} name={name} note={a.note} symbol={a.kind === 'rule' ? w.account : a.kind === 'structure' ? `${a.symbol} ${labelOf(a.timeframe)}` : a.symbol} on={a.on} hint={hints.join(', ')} warn={trouble ? troubleText(a, trouble) : undefined}
                more={
                  <Change
                    alarm={a} ways={notify.ways.alarms} onEnd={(until) => alarms.setEnd(a.id, until)} onNote={(note) => alarms.adjust(a.id, { note })} onBy={(by) => alarms.adjust(a.id, { by })}
                    {...(a.mute !== undefined && a.mute > Date.now() && { onUnmute: () => alarms.adjust(a.id, { mute: undefined }) })}
                  />
                }
                onTurn={(on) => { if (on) allow(); alarms.turn(a.id, on) }} onRemove={() => alarms.remove(a.id)}
              />
            )
          })}
          {fromScripts.map(({ a, at }) => (
            <Row
              key={a.id} name={t.alarms.script(pine.nameOf(a), labelOf(at.timeframe))} symbol={at.symbol} on={a.alerts}
              onTurn={(on) => { if (on) allow(); pine.setAlerts(a.id, on) }}
            />
          ))}
        </ul>
        {notices.length > 0 && (
          <section className="told" aria-labelledby="alarms-told">
            <h2 id="alarms-told">{t.alarms.told}</h2>
            <ul>{notices.slice(0, 20).map((n) => <li key={n.id}><time>{clock(n.time)}</time><span>{n.text}<small>{[n.symbol, n.detail].filter(Boolean).join(', ')}</small></span></li>)}</ul>
          </section>
        )}
      </div>}
      <p className="hint foot"><Icon name="info" size={15} /><span>{t.alarms.onlyOpen} <button className="link" onClick={onPhone}>{w.phone.link}</button></span></p>
    </section>
  )
}

interface RowProps { name: string; symbol: string; on: boolean; note?: string | undefined; hint?: string; warn?: string | undefined; more?: ReactNode; onTurn: (on: boolean) => void; onRemove?: () => void }

function Row({ name, symbol, on, note, hint, warn, more, onTurn, onRemove }: RowProps) {
  const [open, setOpen] = useState(false)
  return (
    <li className={on ? '' : 'off'}>
      <span>
        <strong>{name}</strong><small>{symbol}{hint && `, ${hint}`}</small>
        {note && <small className="note-of"><Icon name="sticky-note" size={13} />{note}</small>}
        {warn && <small className="error">{warn}</small>}
      </span>
      {more && <button className="icon remove" aria-expanded={open} aria-label={w.settingsOf(name)} title={w.settingsOf(name)} onClick={() => setOpen(!open)}><Icon name="settings" size={14} /></button>}
      {onRemove && <button className="icon remove" aria-label={t.alarms.remove(name)} title={t.alarms.remove(name)} onClick={onRemove}><Icon name="x" size={14} /></button>}
      <input type="checkbox" role="switch" checked={on} aria-label={`${name}, ${symbol}`} onChange={(e) => onTurn(e.target.checked)} />
      {open && more}
    </li>
  )
}

interface ChangeProps { alarm: Alarm; ways: Ways; onEnd: (until: number | null) => void; onNote: (note: string) => void; onBy: (by: Partial<Ways> | undefined) => void; onUnmute?: () => void }

/** What can be changed later: the note, the ways and the end. */
function Change({ alarm, ways, onEnd, onNote, onBy, onUnmute }: ChangeProps) {
  return (
    <div className="add">
      <label><span>{w.noteLabel}</span><textarea rows={2} maxLength={longestNote} defaultValue={alarm.note ?? ''} onBlur={(e) => e.target.value.trim() !== (alarm.note ?? '') && onNote(e.target.value)} /></label>
      <TellWith value={{ ...ways, ...alarm.by }} onChange={(next) => {
        const own = Object.fromEntries(Object.entries(next).filter(([k, v]) => v !== ways[k as keyof Ways]))
        onBy(Object.keys(own).length ? own : undefined)
      }} />
      <End value={alarm.until ?? null} onChange={onEnd} />
      {onUnmute && <button className="second small" onClick={onUnmute}>{w.unmute}</button>}
    </div>
  )
}
