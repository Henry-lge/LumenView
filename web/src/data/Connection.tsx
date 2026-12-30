import { useCallback, useEffect, useRef, useState } from 'react'
import { api, type Pulse, type RecordChecks, type RecordedDay, type State } from '../api'
import { useAway } from '../away'
import { price } from '../format'
import { Cell, live, now as clock, useCell } from '../live'
import { DAY, gapsOf } from './days'
import { age, clockOf, here, rate, w } from './words'

/** From here on it is slow, in milliseconds. */
const SLOW = 100
/** Heartbeats come every three seconds. */
const EVERY = 3000

export const connectionOpen = new Cell(false)
/** What the bar at the bottom asked for last, also for the menu. */
const pulse = new Cell<{ symbol: string; now: Pulse | null } | null>(null)

const latencyOf = (ms: number | null | undefined) => (ms == null ? w.unknown : w.ms(ms))

/** In the bar at the bottom. It opens the rest. */
export function Latency({ symbol, state }: { symbol: string; state: State }) {
  const link = useCell(live.link)
  const online = state.phase === 'online' && link === 'ok'
  const known = useCell(pulse)
  const open = useCell(connectionOpen)
  useEffect(() => {
    if (!online) return pulse.set(null)
    let left = false
    const ask = () => api.connection(symbol).then((now) => left || pulse.set({ symbol, now }), () => left || pulse.set(null))
    void ask()
    const timer = setInterval(() => void ask(), EVERY)
    return () => {
      left = true
      clearInterval(timer)
    }
  }, [online, symbol])
  const ms = known?.now?.answerMs ?? null
  return <button type="button" className={`latency ${ms !== null && ms > SLOW ? 'slow' : ''}`} title={w.latencyHint} aria-expanded={open} aria-haspopup="dialog" onClick={() => connectionOpen.set(!open)}>{w.latencyIs(latencyOf(ms))}</button>
}

interface Props { state: State; symbol: string; digits: number; onArchive: () => void }

/** How the connection is, under the account. */
export function Connection(props: Props) {
  return useCell(connectionOpen) ? <Details {...props} /> : null
}

function Details({ state, symbol, digits, onArchive }: Props) {
  const close = useCallback(() => connectionOpen.set(false), [])
  const box = useAway(true, () => {
    // The button at the bottom closes it itself.
    if (!document.activeElement?.closest('.latency')) setTimeout(close)
  })
  const first = useRef<HTMLButtonElement>(null)
  const known = useCell(pulse)
  const link = useCell(live.link)
  const quote = useCell(live.quote(symbol))
  const at = useCell(clock)
  const [checks, setChecks] = useState<RecordChecks | null>(null)
  const [days, setDays] = useState<RecordedDay[] | null>(null)
  const today = Math.floor((at + (state.clockOffset ?? 0) * 1000) / DAY) * DAY
  useEffect(() => {
    first.current?.focus()
    let left = false
    const ask = () => {
      api.recordChecks().then((c) => left || setChecks(c), () => left || setChecks(null))
      if (state.clockOffset !== null) api.recordedDays(symbol, today, today + DAY).then((d) => left || setDays(d), () => left || setDays(null))
    }
    ask()
    const timer = setInterval(ask, EVERY)
    return () => {
      left = true
      clearInterval(timer)
    }
  }, [symbol, today, state.clockOffset])

  const p = known?.symbol === symbol ? known.now : null
  const ms = p?.answerMs ?? null
  const phase = link !== 'ok' ? 'failed' : state.phase
  const title = phase !== 'online' ? w.states[phase] : ms === null ? w.states.online : ms > SLOW ? w.states.slow : w.states.good
  const day = days?.find((d) => d.day === today)
  const gaps = day ? gapsOf([day]).filter((g) => g.from >= day.first).length : 0
  const ticks = !days ? w.unknown : !day ? w.notToday : gaps ? w.gapsSince(gaps, clockOf(day.first)) : w.gaplessSince(clockOf(day.first))
  const candles = !checks ? w.unknown : w.candlesNow[checks.running ? 'running' : checks.last === null ? 'never' : checks.failed ? 'missing' : 'complete']
  const row = (name: string, value: string, off = false) => <div><dt>{name}</dt><dd className={off ? 'off' : undefined}>{value}</dd></div>
  return (
    <div className="connection" ref={box} role="dialog" aria-label={w.connection}>
      <header><h2>{title}</h2><span>{w.sinceTime(here(state.since))}</span></header>
      <dl className="now">
        <div><dt>{w.latency}</dt><dd className={ms !== null && ms > SLOW ? 'slow' : undefined}>{latencyOf(ms)}</dd></div>
        <div><dt>{w.lastTick}</dt><dd>{quote?.received ? age(at - quote.received) : '–'}</dd></div>
        <div><dt>{w.perSecond}</dt><dd>{p?.ticksPerSecond == null ? '–' : rate(p.ticksPerSecond)}</dd></div>
      </dl>
      <LastHour answers={p?.answers ?? []} now={at} />
      <dl className="rows">
        {row(w.bidAsk, quote?.bid && quote.ask ? `${price(quote.bid, digits)} / ${price(quote.ask, digits)}` : '–')}
        {row(w.lastPrice, w.unknown, true)}
        {row(w.candles, candles, candles === w.unknown)}
        {row(w.ticksToday, ticks, !day)}
      </dl>
      <footer>
        <button type="button" className="link" ref={first} onClick={() => { close(); onArchive() }}>{w.toArchive}</button>
        <button type="button" className="second" disabled={!checks || checks.running || phase !== 'online'} onClick={() => void api.recordCheck().then(setChecks, () => {})}>{w.checkNow}</button>
      </footer>
    </div>
  )
}

const [WIDTH, HEIGHT, HOUR] = [308, 60, 3_600_000]

function LastHour({ answers, now }: { answers: Pulse['answers']; now: number }) {
  const known = answers.filter((a) => a.ms !== null).map((a) => a.ms!)
  const most = known.reduce((a, b) => Math.max(a, b), 0)
  const scale = Math.min(0.32, 52 / Math.max(most, 1))
  // Time without a value stays empty.
  let path = ''
  let open = false
  for (const { at, ms } of answers) {
    const x = WIDTH - ((now - at) / HOUR) * WIDTH
    if (ms === null || x < 0) open = false
    else {
      path += `${open ? 'L' : 'M'}${x.toFixed(1)} ${(56 - ms * scale).toFixed(1)}`
      open = true
    }
  }
  const line = 56 - SLOW * scale
  return (
    <figure>
      <figcaption><span>{w.lastHour}</span><span>{known.length ? w.atMost(w.ms(most)) : w.noAnswers}</span></figcaption>
      <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} height={HEIGHT} role="img" aria-label={known.length ? `${w.lastHour}: ${w.atMost(w.ms(most))}` : w.noAnswers}>
        <path className="slow" d={`M0 ${line}H${WIDTH}`} />
        <path d={path} />
        <text y={Math.max(9, line - 8)}>{w.ms(SLOW)}</text>
      </svg>
    </figure>
  )
}
