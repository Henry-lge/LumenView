import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { Badge, Card, Loading } from '../analysis/Card'
import { calendar } from '../calendar'
import { canTell } from '../calendar/news'
import { locale } from '../lang'
import { live, now, useCell } from '../live'
import { venue } from '../practice/venue'
import { type Curve, curveOf, endOf } from './curve'
import { type Details, rulesApi } from './model'
import { type Known, Limits, Rows, Target, useRules } from './Status'
import { amountText, date, dayOf, eventText, isFriday, mood, rowsOf, sentence, signedWhole, whole } from './text'
import { w } from './words'

/** What was read last. Several cards show parts of the same. */
let latest: { key: string; is: Promise<Details> } | null = null
function read(key: string, account: string) {
  if (latest?.key !== key) {
    latest = { key, is: rulesApi.read(account) }
    // After a failure the next one asks again.
    latest.is.catch(() => { if (latest?.key === key) latest = null })
  }
  return latest.is
}

/** Reads the days and the log again whenever something of them has changed. */
function useDetails(known: Known | null): Details | null {
  const [details, setDetails] = useState<{ of: string; is: Details } | null>(null)
  const { noted } = useCell(live.rules)
  const s = known?.status
  const account = known?.accountId
  const key = JSON.stringify([account, noted, s?.dayBegin, s?.today, s?.balance, known?.profile])
  useEffect(() => {
    if (!account) return
    let current = true
    read(key, account).then((is) => current && setDetails({ of: account, is }), () => {})
    return () => void (current = false)
  }, [key])
  return details && details.of === account ? details.is : null
}

/** For cards that have nothing to say without rules. */
function Nothing() {
  const practising = useCell(venue.mode) !== 'broker'
  return <Card says={practising ? w.onlyBroker : w.noRules} />
}

export function RulesCard({ onRules }: { onRules: () => void }) {
  const known = useRules()
  const practising = useCell(venue.mode) !== 'broker'
  const at = useCell(now)
  const offset = useCell(live.state)?.clockOffset ?? null
  const positions = useCell(live.portfolio)?.positions.length ?? 0
  const agenda = useSyncExternalStore(calendar.subscribe, calendar.snapshot)
  if (practising) return <Nothing />
  if (!known) return <Card says={w.noRules}><p className="hint">{w.noRulesHint}</p><button className="second" onClick={onRules}>{w.create}</button></Card>
  const { profile: p, status: s, currency } = known
  const badge = p.name && <Badge>{p.name}</Badge>
  if (!s) return <Card says={w.reading} badge={badge} />
  const rows = rowsOf(p, s, currency, positions, isFriday(at, offset), canTell(agenda, at))
  const limits = s.daily || s.max || s.mismatch !== null
  const is = mood(s)
  return (
    <Card says={sentence(s)} light={is === 'broken' ? 'red' : is === 'warn' ? 'yellow' : ''} badge={badge}>
      <div className="standing">
        {limits && <Limits p={p} s={s} currency={currency} />}
        {limits && (s.target || rows.length > 0) && <hr />}
        {s.target && <Target s={s} currency={currency} />}
        {rows.length > 0 && <Rows rows={rows} />}
      </div>
    </Card>
  )
}

export function LogCard() {
  const known = useRules()
  const details = useDetails(known)
  if (!known) return <Nothing />
  if (!details) return <Card><Loading /></Card>
  const { log } = details
  const broken = log.filter((e) => e.kind === 'broken').length
  return (
    <Card says={broken ? w.breaks(broken) : w.noBreak}>
      <ul className="rules-log">
        {[...log].reverse().slice(0, 50).map((e, i) => (
          <li key={i} className={e.kind}><i /><span title={eventText(e, known.profile)}>{eventText(e, known.profile)}</span><time title={new Date(e.at).toLocaleString(locale)}>{date(e.at)}</time></li>
        ))}
      </ul>
    </Card>
  )
}

export function HistoryCard() {
  const known = useRules()
  const details = useDetails(known)
  const offset = useCell(live.state)?.clockOffset ?? null
  if (!known) return <Nothing />
  const { profile: p, status: s, currency } = known
  const days = details?.status?.days
  if (!s || !days?.length) return <Card><Loading /></Card>
  const curve = curveOf(p, s, days)
  const says = days.length < 2 ? w.firstDay : curve.gap === null ? w.sinceBegin(signedWhole(s.balance - p.startBalance, currency))
    : Math.abs(curve.gap) < 1 ? w.sameGap : curve.gap > 0 ? w.grows : w.shrinks
  const { equity, target, daily, max, trailing } = w.legend
  return (
    <Card says={says}>
      <Drawing curve={curve} names={curve.days.map((d) => dayOf(endOf(days, d, s), p.reset.zone, offset))} />
      <ul className="legend">
        <li className="equity">{equity}</li>
        {s.target && <li className="target">{target}</li>}
        {s.daily && <li className="daily">{daily}</li>}
        {s.max && <li className="max">{p.max?.follows === 'nothing' ? max : trailing}</li>}
      </ul>
    </Card>
  )
}

/** Balance at the end of each day, equity now, and the limits. The numbers stand in the column at the right. */
function Drawing({ curve: c, names }: { curve: Curve; names: string[] }) {
  const box = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(328)
  useEffect(() => {
    const watch = new ResizeObserver(([e]) => setWidth(Math.max(200, Math.round(e!.contentRect.width))))
    watch.observe(box.current!)
    return () => watch.disconnect()
  }, [])
  const [height, right] = [190, width - 54]
  const x = (v: number) => (v / c.days.length) * right
  const y = (v: number) => 10 + ((c.high - v) / (c.high - c.low)) * (height - 34)
  const path = (points: [number, number][]) => points.map(([a, b], i) => `${i ? 'L' : 'M'}${x(a).toFixed(1)} ${y(b).toFixed(1)}`).join('')
  // Numbers that would lie on each other move apart, from the top down.
  const marks = [...c.marks].sort((a, b) => b.value - a.value).map((m) => ({ ...m, at: y(m.value) }))
  marks.forEach((m, i) => { if (i > 0) m.at = Math.max(m.at, marks[i - 1]!.at + 14) })
  return (
    <div className="curve" ref={box}>
      <svg width={width} height={height} role="img" aria-label={w.history}>
        {c.target !== null && <path className="target" d={`M0 ${y(c.target)}H${right}`} />}
        <path className="start" d={`M0 ${y(c.start)}H${right}`} />
        {c.max.length > 1 && <path className="max" d={path(c.max)} />}
        {c.daily !== null && <path className="daily" d={`M${x(c.days.length - 1)} ${y(c.daily)}H${right}`} />}
        <path className="equity" d={path(c.equity)} />
        {marks.map((m) => <text key={m.is} className={m.is} x={right + 6} y={m.at + 4}>{whole(m.value, '')}</text>)}
        {names.map((n, i) => <text key={i} x={x(i) + 8} y={height - 4}>{n}</text>)}
      </svg>
    </div>
  )
}

export function DaysCard() {
  const known = useRules()
  const details = useDetails(known)
  const offset = useCell(live.state)?.clockOffset ?? null
  if (!known) return <Nothing />
  const { profile: p, status: s, currency } = known
  const days = details?.status?.days
  if (!s || !days?.length) return <Card><Loading /></Card>
  const g = s.gainDays
  const done = g ? g.done + (g.today ? 1 : 0) : 0
  const gain = p.gainDays ? amountText(p.gainDays.gain, currency) : ''
  const says = g ? (done >= g.needed ? w.daysDone(gain) : w.daysMissing(g.needed - done, gain)) : w.daysTraded(days.filter((d) => d.opened > 0).length)
  // Days without a trade say nothing, except for today.
  const shown = days.filter((d, i) => d.opened > 0 || d.result !== 0 || i === days.length - 1).slice(-7)
  return (
    <Card says={says}>
      <ul className="day-boxes">
        {shown.map((d) => (
          <li key={d.begin} className={`${d.gained ? 'gained' : ''} ${d === days.at(-1) ? 'today' : ''} ${d.result < 0 ? 'lost' : ''}`}>
            <small>{dayOf(endOf(days, d, s), p.reset.zone, offset)}</small><span>{signedWhole(d.result, '')}</span>
          </li>
        ))}
      </ul>
      {g && g.gain !== null && <p className="pair"><small>{w.green(whole(g.gain, currency))}</small><span>{w.of(String(done), String(g.needed))}</span></p>}
    </Card>
  )
}
