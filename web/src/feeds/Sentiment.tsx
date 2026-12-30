import { useContext, useEffect, useState, useSyncExternalStore } from 'react'
import { Badge, Card } from '../analysis/Card'
import type { CardProps } from '../analysis/cards'
import { type AnalysisStore, isOneSided } from '../analysis/store'
import { Asking } from '../analysis/study'
import { Icon } from '../icons'
import { now, useCell } from '../live'
import './feeds.css'
import { feeds, stale, useFeeds } from './store'
import { clock, sentence, shares, w } from './words'

/** Rows of the card. All of them would be longer than the column. */
const most = 6

/** What the clients of a source hold. Never mixed with another source. */
export function Sentiment({ a, state, watched, onSources }: CardProps) {
  const { view, mood } = useFeeds()
  const at = useCell(now)
  const store = useContext(Asking)!
  const { sentiment: look } = useSyncExternalStore(store.subscribe, store.snapshot)
  const symbols = look.only ? [a.symbol] : [...new Set([a.symbol, ...watched])]
  const all = symbols.join()
  useEffect(() => feeds.follow(all.split(',')), [all])
  const capital = view?.capital
  if (!capital || view.waiting) return <Card says={w.loading} />
  if (capital.state === 'off' || !capital.sentiment) {
    const off = capital.state === 'off'
    return (
      <Card badge={<Badge>{off ? w.noSource : w.paused}</Badge>}>
        <div className="no-source"><Icon name="plug" /><div><p>{off ? w.needs : w.turnedOff}</p><button className="link" onClick={onSources}>{off ? w.connectSource : w.manageSources}</button></div></div>
      </Card>
    )
  }
  const { reading, problem } = mood
  const badge = <Badge>Capital.com</Badge>
  if (!reading) return <Card badge={badge} says={problem ? w.problems[problem] : w.loading} light={problem ? 'yellow' : ''}>{problem && <button className="link" onClick={onSources}>{w.manageSources}</button>}</Card>
  // Another chart may have been asked about before.
  const known = reading.shares.some((s) => s.symbol === a.symbol) || reading.missing.includes(a.symbol) || reading.unknown.includes(a.symbol)
  const old = stale(reading.at, at)
  const time = clock(reading.at, state.clockOffset ?? 0)
  const oneSided = (long: number) => Math.max(long, 100 - long) >= look.from
  const rows = symbols.flatMap((x) => reading.shares.find((s) => s.symbol === x) ?? []).slice(0, most)
  return (
    <Card badge={badge} says={known ? sentence(reading, a.symbol) : w.loading} light={!old && rows.some((s) => s.symbol === a.symbol && oneSided(s.long)) ? 'yellow' : ''}>
      <ul className={`sentiment ${old ? 'old' : ''}`}>
        {rows.map((s) => {
          const [long, short] = shares(s.long)
          return (
            <li key={s.symbol} className={oneSided(s.long) ? 'one-sided' : undefined}>
              <b>{s.symbol}</b><span>{long}</span>
              <div role="img" aria-label={w.bar(long, short)}><i style={{ flexGrow: s.long }} /><i style={{ flexGrow: s.short }} /></div>
              <span>{short}</span>
            </li>
          )
        })}
      </ul>
      <p className="when"><span>{w.sides}</span><span className={old ? 'old' : undefined}>{old ? w.outdated(time) : w.asOf(time)}</span></p>
      {problem && <p className="hint warn">{w.problems[problem]}</p>}
      <p className="hint">{w.clients}</p>
    </Card>
  )
}

/** What the menu of the card offers for it. */
export function SentimentSettings({ store, onSources, onClose }: { store: AnalysisStore; onSources: () => void; onClose: () => void }) {
  const { sentiment: look } = useSyncExternalStore(store.subscribe, store.snapshot)
  const [from, setFrom] = useState(String(look.from))
  const bad = !isOneSided(Number(from))
  return (
    <div className="sentiment-settings">
      <header><h3>{w.configure}</h3><button type="button" className="icon" aria-label={w.close} title={w.close} onClick={onClose}><Icon name="x" size={16} /></button></header>
      <div className="field">
        <span>{w.symbols}</span>
        <div className="segments" role="group" aria-label={w.symbols}>
          {[false, true].map((only) => <button type="button" key={String(only)} aria-pressed={look.only === only} onClick={() => void store.change({ sentiment: { ...look, only } })}>{only ? w.only : w.watchlist}</button>)}
        </div>
      </div>
      <label className="from">
        <span>{w.stand}<small className={bad ? 'error' : undefined}>{bad ? w.standBad : w.standHint}</small></span>
        <span className="unit"><input inputMode="numeric" maxLength={3} value={from} aria-invalid={bad} onChange={(e) => {
          setFrom(e.target.value)
          const value = Number(e.target.value)
          if (isOneSided(value)) void store.change({ sentiment: { ...look, from: value } })
        }} /><span>%</span></span>
      </label>
      <button type="button" className="link" onClick={onSources}><Icon name="settings" size={14} />{w.manageSources}</button>
    </div>
  )
}
