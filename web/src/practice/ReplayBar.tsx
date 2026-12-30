import { locale } from '../lang'
import { type FormEvent, useEffect, useState } from 'react'
import { Drop } from '../analysis/Drop'
import { timeframes } from '../feed'
import { Icon } from '../icons'
import { useCell } from '../live'
import { t } from '../strings'
import { planner } from '../trading/ask'
import { clockOf, sinceOf, useRecorded } from './recorded'
import { type Pace, replay, speeds } from './replay'
import { venue } from './venue'

const w = t.practice.replay

export const replayTime = (at: number) =>
  new Date(at * 1000).toLocaleString(locale, { timeZone: 'UTC', weekday: 'short', day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' })

/** As short as it can be. Servers tell whole seconds only. */
const shortTime = (at: number) => {
  const old = new Date(at * 1000).getUTCFullYear() !== new Date().getUTCFullYear()
  return `${new Date(at * 1000).toLocaleDateString(locale, { timeZone: 'UTC', day: '2-digit', month: '2-digit', ...(old && { year: 'numeric' }) })}, ${clockOf(at, true)}`
}

/** The day of the replay: what of it has ticks, and how far it is. */
function Timeline({ at, symbol }: { at: number; symbol: string }) {
  const r = useRecorded(symbol)
  const [drag, setDrag] = useState<number | null>(null)
  const day = Math.floor(at / 86_400) * 86_400
  const now = drag ?? (at - day) / 60
  const jump = () => {
    if (drag !== null) void replay.start(day + drag * 60)
    setDrag(null)
  }
  const share = (time: number) => `${((time - day) / 864).toFixed(3)}%`
  return (
    <>
      <span className="timeline">
        {r?.day === day && r.parts.map((p) => <i key={p.from} className={`ticks ${p.origin}`} title={p.origin === 'import' ? w.fromFile : undefined} style={{ left: share(p.from), right: `${(100 - (p.to - day) / 864).toFixed(3)}%` }} />)}
        <i className="passed" style={{ width: `${now / 14.4}%` }} />
        <input
          type="range" min={0} max={1439} step={1} aria-label={w.timeline} title={clockOf(day + now * 60)} aria-valuetext={clockOf(day + now * 60)} value={Math.floor(now)}
          onChange={(e) => setDrag(Number(e.target.value))} onPointerUp={jump} onKeyUp={jump} onBlur={jump}
        />
      </span>
      {r && <small>{r.since === null ? w.noTicks : (r.origin === 'import' ? w.fileSince : w.ticksSince)(sinceOf(r.since, at))}</small>}
    </>
  )
}

/** For the bar at the bottom: which tick of the day it is. */
export function ReplayStatus({ symbol }: { symbol: string }) {
  const { at, used } = useCell(replay.state)
  const r = useRecorded(symbol)
  return <span>{used === 'tick' && r && r.since !== null ? w.tickOf(r.passed.toLocaleString(locale), r.count.toLocaleString(locale)) + (r.origin === 'import' ? ` (${w.fromFile})` : '') : w.time(replayTime(at))}</span>
}

function leave() {
  if (!replay.leave()) planner.notice(t.practice.notNow)
}

/** Everything about the replay, below the top bar as long as it is open. */
export function ReplayBar({ symbol }: { symbol: string }) {
  const s = useCell(replay.state)
  // An empty field looks filled in in the desktop window, so it begins with a week ago.
  const [date, setDate] = useState(() => new Date(Date.now() - 7 * 86_400_000).toISOString().slice(0, 11) + '09:00')
  const on = s.phase === 'on'
  useEffect(() => void (replay.active = symbol), [symbol])
  if (s.phase === 'off') return null
  const jump = (e: FormEvent) => {
    e.preventDefault()
    // The clock of the broker, like everything in the charts.
    const at = Date.parse(`${date}Z`) / 1000
    if (at > 0) void replay.start(at)
  }
  const back = venue.returnsTo()
  return (
    <div className="replay-bar" role="toolbar" aria-label={w.title}>
      {on ? (
        <>
          <span className="steps">
            <button className="square" title={w.back} aria-label={w.back} onClick={() => void replay.back()}><Icon name="step-back" size={16} /></button>
            <button className="square play" title={s.playing ? w.pause : w.play} aria-label={s.playing ? w.pause : w.play} onClick={() => (s.playing ? replay.pause() : replay.play())}><Icon name={s.playing ? 'pause' : 'play'} size={16} /></button>
            <button className="square" title={w.forward} aria-label={w.forward} disabled={s.playing} onClick={() => void replay.forward()}><Icon name="step-forward" size={16} /></button>
          </span>
          <select aria-label={w.speed} title={w.perSecond(s.speed)} value={s.speed} onChange={(e) => replay.setSpeed(Number(e.target.value))}>
            {speeds.map((x) => <option key={x} value={x}>{w.pace(x)}</option>)}
          </select>
          <select className="pace" aria-label={w.step} title={w.step} value={s.step ?? ''} onChange={(e) => replay.setStep((e.target.value || null) as Pace | null)}>
            <option value="tick">{w.everyTick}</option>
            <option value="">{s.used === 'tick' ? w.everyCandle : w.everyCandleOf(s.used)}</option>
            {timeframes.map((x) => <option key={x.name} value={x.name}>{w.stepOf(x.label)}</option>)}
          </select>
          <strong title={replayTime(s.at)}>{shortTime(s.at)}</strong>
          <Timeline at={s.at} symbol={symbol} />
        </>
      ) : <span>{s.phase === 'loading' ? w.loading : w.choose}</span>}
      {s.note && <em role="status">{w.notes[s.note]}</em>}
      {s.note === 'unsure' && <button className="square" title={t.dismiss} aria-label={t.dismiss} onClick={replay.seen}><Icon name="x" size={14} /></button>}
      <span className="space" />
      <Drop label={w.pickDate} title={w.date} width={290} side="right" button={() => <><Icon name="calendar" size={15} />{w.pickDate}</>}>
        {(close) => (
          <form onSubmit={(e) => { jump(e); close() }}>
            <input type="datetime-local" aria-label={w.date} title={w.date} value={date} onChange={(e) => setDate(e.target.value)} />
            <button className="second" disabled={!date}>{w.go}</button>
          </form>
        )}
      </Drop>
      <button title={w.randomHint} onClick={() => void replay.random()}><Icon name="shuffle" size={15} />{w.random}</button>
      <button className="second" title={on ? w.leave(t.practice.names[back]) : undefined} onClick={leave}>{on ? w.end : t.cancel}</button>
    </div>
  )
}

/** In the top bar. */
export function ReplayButton() {
  const { phase } = useCell(replay.state)
  return (
    <button aria-pressed={phase !== 'off'} title={w.title} aria-label={w.title} onClick={() => (phase === 'off' ? replay.choose() : leave())}>
      <Icon name="history" /><span className="label">{w.title}</span>
    </button>
  )
}
