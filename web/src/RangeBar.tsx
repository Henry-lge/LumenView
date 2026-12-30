import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react'
import type { State } from './api'
import { useAway } from './away'
import type { CandleChart } from './chart/engine'
import { clockFor, serverTime, zones } from './chart/zone'
import { addMonths, type Frame, stepOf } from './core/frames'
import { type DeskStore, useDesk } from './desk'
import { serverClock } from './format'
import { Icon } from './icons'
import { now, useCell } from './live'
import { t } from './strings'

type Name = keyof typeof t.range.names
const day = 86_400_000
const monthsBack = (n: number) => (time: number) => addMonths(time, -n) + (new Date(time).getUTCDate() - 1) * day

/** Each period with a timeframe that fills a window. */
const spans: { name: Name; frame: Frame; from: (newest: number) => number; count?: number }[] = [
  // A day of trading. Counted in candles, as there can be a weekend before it.
  { name: 'day', frame: 'M5', from: (n) => n - 4 * day, count: 288 },
  { name: 'week', frame: 'M15', from: (n) => n - 7 * day },
  { name: 'month', frame: 'H1', from: monthsBack(1) },
  { name: 'quarter', frame: 'H4', from: monthsBack(3) },
  { name: 'half', frame: 'D1', from: monthsBack(6) },
  { name: 'ytd', frame: 'D1', from: (n) => Date.UTC(new Date(n).getUTCFullYear(), 0, 1) },
  { name: 'year', frame: 'D1', from: monthsBack(12) },
  { name: 'five', frame: 'W1', from: monthsBack(60) },
  { name: 'all', frame: 'MN1', from: () => 0 },
]

interface Props { desk: DeskStore; chart: () => CandleChart | null; state: State }

/** Below the charts: how much of the past they show, and on which clock. */
export function RangeBar({ desk, chart, state }: Props) {
  const { times, scene, active } = useDesk(desk)
  const spec = scene.charts.find((c) => c.id === active)!
  const call = useRef(0)
  const offset = state.clockOffset === null ? null : Math.round(state.clockOffset / 900) * 900
  const clock = useMemo(() => clockFor(times.zone, offset), [times.zone, offset])
  const [wanted, setWanted] = useState<{ span: (typeof spans)[number]; call: number } | null>(null)

  // The chart has the new timeframe only after this page was drawn.
  useEffect(() => {
    if (!wanted) return
    const own = chart()
    if (own?.market.timeframe === wanted.span.frame) void own.showSince(wanted.span.from, wanted.span.count)
  }, [wanted, chart])

  return (
    <div className="range-bar">
      <nav aria-label={t.range.spans}>
        {spans.map((span) => {
          const title = t.range.title(t.range.titles[span.name], span.frame)
          return (
            <button
              key={span.name} type="button" title={title} aria-label={title} disabled={!spec.symbol}
              onClick={() => {
                desk.show({ timeframe: span.frame })
                setWanted({ span, call: ++call.current })
              }}
            >{t.range.names[span.name]}</button>
          )
        })}
      </nav>
      <Jump chart={chart} clock={stepOf(spec.timeframe) < day ? clock : (time) => time} days={stepOf(spec.timeframe) >= day} />
      <span className="space" />
      <ZoneMenu desk={desk} clock={clock} offset={state.clockOffset} />
    </div>
  )
}

function Jump({ chart, clock, days }: { chart: () => CandleChart | null; clock: (time: number) => number; days: boolean }) {
  const [open, setOpen] = useState(false)
  const [text, setText] = useState('')
  const [failed, setFailed] = useState(false)
  const [busy, setBusy] = useState(false)
  const box = useAway(open, () => setOpen(false))
  const go = async (e: FormEvent) => {
    e.preventDefault()
    const shown = Date.parse(text.length > 10 ? `${text}Z` : `${text}T00:00Z`)
    const own = chart()
    if (!own || !Number.isFinite(shown)) return
    setBusy(true)
    setFailed(false)
    const there = await own.showTime(serverTime(clock, shown))
    setBusy(false)
    if (there) setOpen(false)
    else setFailed(true)
  }
  return (
    <div className="drop above" ref={box}>
      <button type="button" className="square" aria-expanded={open} title={t.range.jump} aria-label={t.range.jump} onClick={() => { setOpen(!open); setFailed(false) }}><Icon name="calendar" size={15} /></button>
      {open && (
        <form className="menu" onSubmit={go}>
          <label>{t.range.jump}<input autoFocus required type={days ? 'date' : 'datetime-local'} value={days ? text.slice(0, 10) : text.length === 10 ? `${text}T00:00` : text} onChange={(e) => setText(e.target.value)} /></label>
          <button className="second" disabled={busy}>{t.range.go}</button>
          {failed && <p role="alert">{t.range.tooOld}</p>}
        </form>
      )}
    </div>
  )
}

function ZoneMenu({ desk, clock, offset }: { desk: DeskStore; clock: (time: number) => number; offset: number | null }) {
  const { times } = useDesk(desk)
  const at = useCell(now)
  const [open, setOpen] = useState(false)
  const box = useAway(open, () => setOpen(false))
  const nameOf = (zone: string) => t.range.zones[zone] ?? zone
  const time = offset === null ? '–' : serverClock(Math.floor(clock(at + offset * 1000) / 1000))
  return (
    <div className="drop above right" ref={box}>
      <button type="button" aria-expanded={open} title={t.range.zone} onClick={() => setOpen(!open)}>{time} {nameOf(times.zone)}</button>
      {open && (
        <div className="menu">
          <h2>{t.range.zone}</h2>
          {[...new Set([...zones, times.zone])].map((zone) => <button type="button" key={zone} aria-pressed={zone === times.zone} onClick={() => { desk.time({ zone }); setOpen(false) }}>{nameOf(zone)}</button>)}
          <label><input type="checkbox" checked={times.countdown} onChange={(e) => desk.time({ countdown: e.target.checked })} />{t.range.countdown}</label>
        </div>
      )}
    </div>
  )
}
