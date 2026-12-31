import { locale } from '../lang'
import { useMemo, useState, useSyncExternalStore } from 'react'
import type { LevelKind } from '../analysis/types'
import type { State, SymbolInfo } from '../api'
import type { Timeframe } from '../core/feed'
import { type DeskStore, useDesk } from '../desk'
import { timeframes } from '../feed'
import { price, withPercent } from '../format'
import { Icon } from '../icons'
import { useCell } from '../live'
import { venue } from '../practice/venue'
import type { WatchlistStore } from '../watchlists/store'
import { averages, type Finding, isEarly, minutesLeft, noFilter, pathOf, resultsOf, type Scope, type Screen, scanned, signalOf, signals, type Sort, symbolsIn, trends } from './filter'
import { isOver, scans } from './store'
import { w } from './words'

interface Props {
  desk: DeskStore
  symbols: Map<string, SymbolInfo>
  watchlists: WatchlistStore
  active: string
  state: State
  onSelect: (symbol: string, timeframe: Timeframe) => void
}

/** More rows would only slow the window down. */
const mostRows = 300
const labelOf = (name: string | null) => timeframes.find((x) => x.name === name)?.label ?? ''
const clock = (ms: number) => new Date(ms).toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' })

export function Screener({ desk, symbols, watchlists, active, state, onSelect }: Props) {
  const past = useCell(venue.mode) === 'replay'
  const { screen } = useDesk(desk)
  const scan = useSyncExternalStore(scans.subscribe, scans.snapshot)
  const [open, setOpen] = useState(true)
  const [failed, setFailed] = useState(false)
  const paths = useMemo(() => {
    const count = new Map<string, number>()
    for (const { path } of symbols.values()) if (pathOf(path)) count.set(pathOf(path), (count.get(pathOf(path)) ?? 0) + 1)
    return [...count].sort(([a], [b]) => a.localeCompare(b))
  }, [symbols])
  const results = useMemo(() => resultsOf(scan, screen), [scan, screen])
  const running = !isOver(scan)
  const left = minutesLeft(scan, Date.now())
  const wanted = symbolsIn(screen.scope, symbols.values(), watchlists.active())
  const run = (what: Promise<void>) => what.then(() => setFailed(false), () => setFailed(true))
  const sort = (by: Sort) => desk.setScreen(screen.sort === by ? { down: !screen.down } : { sort: by, down: by !== 'symbol' })
  const head = (by: Sort, hint?: string) => (
    <span role="columnheader" aria-sort={screen.sort === by ? (screen.down ? 'descending' : 'ascending') : 'none'}>
      <button title={hint} onClick={() => sort(by)}>{w.columns[by]}{screen.sort === by && (screen.down ? ' ↓' : ' ↑')}</button>
    </span>
  )
  return (
    <section className="screener" aria-label={w.title}>
      <header className="side-head">
        <h1>{w.title}</h1>
        <button className="icon" aria-expanded={open} aria-label={w.filters} title={w.filters} onClick={() => setOpen(!open)}><Icon name={open ? 'chevron-up' : 'chevron-down'} size={16} /></button>
      </header>
      {open && <Form screen={screen} onChange={desk.setScreen} counts={{ all: symbols.size, watchlist: watchlists.active().length, paths }} />}
      <div className="go">
        {running
          ? <button onClick={() => run(scans.stop())}>{w.stop}</button>
          : <button className="primary" disabled={!wanted.length || state.phase !== 'online'} onClick={() => run(scans.start(wanted, screen.timeframe))}>{scan.state === 'idle' ? w.start : w.again}</button>}
        <span>
          {scan.state !== 'idle' && <b>{w.hits(results.length)}</b>}
          {running ? w.progress(scan) : scan.ended !== null && w.ended(clock(scan.ended), labelOf(scan.timeframe))}
        </span>
      </div>
      {running && <progress max={scan.total} value={scan.done} aria-label={w.title} />}
      {left !== null && <p className="left">{w.left(left, isEarly(scan))}</p>}
      {past && <p className="hint note">{w.past}</p>}
      {(failed || !wanted.length || w.states[scan.state] || (scan.timeframe && scan.timeframe !== screen.timeframe)) && (
        <p className={`hint note${failed || scan.state === 'failed' || scan.state === 'waiting' ? ' warn' : ''}`}>
          {failed ? w.failed : !wanted.length ? w.noSymbols : w.states[scan.state] || w.outdated(labelOf(scan.timeframe))}
        </p>
      )}
      {scan.state === 'idle' ? (
        <div className="none-yet"><Icon name="scan-search" size={28} width={1.5} /><strong>{w.intro}</strong><p>{w.introHint}</p></div>
      ) : results.length === 0 ? (
        <div className="none-yet"><p>{running ? w.noMatchYet : w.noMatch}</p></div>
      ) : (
        <div className="found" role="table">
          <div className="head" role="row">{head('symbol')}<span role="columnheader">{w.signalColumn}</span>{head('rsi')}{head('change', w.changeHint)}</div>
          {results.slice(0, mostRows).map((f) => (
            <Row key={f.symbol} finding={f} screen={screen} digits={symbols.get(f.symbol)?.digits ?? 5} description={symbols.get(f.symbol)?.description ?? ''} active={f.symbol === active} onSelect={() => onSelect(f.symbol, scan.timeframe!)} />
          ))}
          {results.length > mostRows && <p className="hint note">{`+ ${results.length - mostRows}`}</p>}
        </div>
      )}
    </section>
  )
}

const percent = new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2, signDisplay: 'exceptZero' })
const arrows = { bullish: ['▲', 'up'], bearish: ['▼', 'down'], ranging: ['▬', ''] } as const

interface RowProps { finding: Finding; screen: Screen; digits: number; description: string; active: boolean; onSelect: () => void }

function Row({ finding: f, screen, digits, description, active, onSelect }: RowProps) {
  const found = signalOf(f, screen.signal)
  const name = found && (found.sweep ? w.sweep(found.signal.kind as LevelKind, found.signal.up) : w.breaks[found.signal.kind as 'bos' | 'choch'])
  const facts = [
    description, price(f.price, digits), f.trend && `${w.trend} ${w.trends[f.trend]}`, f.above !== null && `${w.average}: ${w.averages[f.above ? 'above' : 'below']}`,
    f.volume !== null && `${w.columns.volume} ${w.times(f.volume)}`, f.atr !== null && `${w.columns.atr} ${withPercent(percent.format(f.atr).replace('+', ''))}`,
  ]
  return (
    <button className={`hit${active ? ' active' : ''}`} role="row" title={facts.filter(Boolean).join('\n')} onClick={onSelect}>
      <span role="cell">{f.trend && <i className={arrows[f.trend][1]} aria-label={w.trends[f.trend]}>{arrows[f.trend][0]}</i>}{f.symbol}</span>
      <span role="cell" className={found ? (found.signal.up ? 'up' : 'down') : ''}>{found && <>{name}<small>{w.ago(found.signal.ago)}</small></>}</span>
      <span role="cell">{f.rsi === null ? '–' : f.rsi.toFixed(0)}</span>
      <span role="cell" className={f.change === null ? '' : f.change > 0 ? 'up' : f.change < 0 ? 'down' : ''}>{f.change === null ? '–' : withPercent(percent.format(f.change))}</span>
    </button>
  )
}

interface FormProps { screen: Screen; onChange: (part: Partial<Screen>) => void; counts: { all: number; watchlist: number; paths: [string, number][] } }

function Form({ screen, onChange, counts }: FormProps) {
  const choice = <K extends 'signal' | 'trend' | 'average'>(key: K, label: string, all: readonly Screen[K][], names: Record<Screen[K], string>) => (
    <label>{label}
      <select value={screen[key]} onChange={(e) => onChange({ [key]: e.target.value } as Partial<Screen>)}>{all.map((x) => <option key={x} value={x}>{names[x]}</option>)}</select>
    </label>
  )
  const number = (key: 'rsiFrom' | 'rsiTo' | 'volumeFrom', high: number, hint?: string) => (
    <label title={hint}>{w[key]}
      <input
        type="number" min={0} max={high} step="any" value={screen[key] ?? ''} placeholder="–"
        onChange={(e) => { const v = e.target.valueAsNumber; onChange({ [key]: v >= 0 && v <= high ? v : null }) }}
      />
    </label>
  )
  const scopes: [string, Scope][] = [
    [w.all(counts.all), 'all'], [w.watchlist(counts.watchlist), 'watchlist'], ...counts.paths.map(([path, n]): [string, Scope] => [w.path(path, n), { path }]),
  ]
  const now = JSON.stringify(screen.scope)
  const filtered = Object.entries(noFilter).some(([k, v]) => screen[k as keyof Screen] !== v)
  return (
    <form className="filters" onSubmit={(e) => e.preventDefault()}>
      <label className="full">{w.scope}
        <select value={now} onChange={(e) => onChange({ scope: JSON.parse(e.target.value) as Scope })}>
          {scopes.map(([name, scope]) => <option key={name} value={JSON.stringify(scope)}>{name}</option>)}
        </select>
      </label>
      <div className="segments full" role="group" aria-label={w.timeframe}>
        {scanned.map((x) => <button type="button" key={x} aria-pressed={screen.timeframe === x} onClick={() => onChange({ timeframe: x })}>{labelOf(x)}</button>)}
      </div>
      {choice('signal', w.signal, signals, w.signals)}
      <label>{w.within}
        <select disabled={screen.signal === 'any'} value={screen.signal === 'any' ? '' : screen.within} onChange={(e) => onChange({ within: Number(e.target.value) })}>
          {screen.signal === 'any' && <option value="">{w.signals.any}</option>}
          {[...new Set([0, 1, 3, 5, 10, 20, screen.within])].sort((a, b) => a - b).map((n) => <option key={n} value={n}>{w.candles(n)}</option>)}
        </select>
      </label>
      {choice('trend', w.trend, trends, w.trends)}
      {choice('average', w.average, averages, w.averages)}
      {number('rsiFrom', 100)}
      {number('rsiTo', 100)}
      {number('volumeFrom', 1000, w.volumeHint)}
      <label className="check"><input type="checkbox" checked={screen.quiet} onChange={(e) => onChange({ quiet: e.target.checked })} />{w.quiet}</label>
      {filtered && <button type="button" className="link full" onClick={() => onChange(noFilter)}>{w.reset}</button>}
    </form>
  )
}
