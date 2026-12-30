import { useEffect, useRef, useState } from 'react'
import { t } from '../strings'
import { money, number, percent, ratio, when } from './numbers'
import type { Trade } from './protocol'
import { SearchPage } from './SearchPage'
import { WalkPage, WalkTools } from './WalkPage'
import { usePine, type PineStore, type Test } from './store'

const names = t.pine.tested
/** Beyond this a table only makes the page slow. */
const mostRows = 500

/** The results of one strategy, under the chart. */
export function Tester({ store, chart }: { store: PineStore; chart: string }) {
  const { active, tests, tester, status, prepared, searches, walks } = usePine(store)
  const [page, setPage] = useState<'summary' | 'trades' | 'search' | 'walk'>('summary')
  const own = active.filter((a) => a.chart === chart && tests[a.id])
  const strategy = own.find((a) => a.id === tester) ?? own[0]
  const script = strategy && prepared[strategy.id]
  if (!strategy) return <p className="hint">{t.pine.noStrategy}</p>
  const test = tests[strategy.id]
  const now = status[strategy.id]
  return (
    <section className="pine tester" aria-label={t.pine.tester}>
      <header>
        {own.length > 1 ? (
          <select value={strategy.id} aria-label={t.pine.strategy} onChange={(e) => store.openTester(e.target.value)}>
            {own.map((a) => <option key={a.id} value={a.id}>{store.nameOf(a)}</option>)}
          </select>
        ) : <strong>{store.nameOf(strategy)}</strong>}
        <nav className="segments">
          {(['summary', 'trades', 'search', 'walk'] as const).map((p) => (
            <button key={p} aria-pressed={page === p} onClick={() => setPage(p)}>{names[p]}</button>
          ))}
        </nav>
        <span className="state" role="status">
          {now?.kind === 'error' ? <span className="error">{now.message}</span>
            : now?.kind === 'computing' ? t.pine.computing
              : test && (page === 'walk' ? t.pine.since(test.symbol, test.timeframe, when(test.times[0]!).slice(0, 10)) : t.pine.range(test.symbol, test.timeframe, test.times.length, when(test.times[0]!)))}
        </span>
        {page === 'walk' && script ? <WalkTools key={strategy.id} store={store} active={strategy} script={script} walk={walks[strategy.id]} before={searches[strategy.id]?.state.setup} />
          : <button className="second" onClick={() => store.openSettings(strategy.id)}>{t.pine.settings}</button>}
      </header>
      {test && (page === 'summary' ? <Summary test={test} /> : page === 'trades' ? <Trades trades={test.tested.trades} lot={test.lot} />
        : page === 'walk' ? <WalkPage walk={walks[strategy.id]} />
          : script && <SearchPage key={strategy.id} store={store} active={strategy} script={script} search={searches[strategy.id]} />)}
      {(page === 'summary' || page === 'trades') && test && <p className="hint">{t.pine.testHint(test.spread)}</p>}
    </section>
  )
}

const signed = (x: number) => `${x > 0 ? '+' : ''}${money(x)}`
const signedPercent = (x: number) => `${x > 0 ? '+' : ''}${percent(x)}`
const tone = (x: number) => (x > 0 ? 'up' : x < 0 ? 'down' : '')

function Summary({ test }: { test: Test }) {
  const s = test.tested.summary
  const big: [string, string, string, string][] = [
    [names.netProfit, signed(s.netProfit), tone(s.netProfit), signedPercent(s.netProfitPct)],
    [names.maxDrawdown, money(0 - s.maxDrawdown), '', percent(s.maxDrawdownPct)],
    [names.trades, number(s.trades), '', s.trades ? names.won(percent(s.winPct)) : ''],
    [names.profitFactor, ratio(s.profitFactor), '', names.average(money(s.avgTrade))],
  ]
  const rows: [string, string, string?][] = [
    [names.openProfit, money(s.openProfit), tone(s.openProfit)],
    [names.avgWin, money(s.avgWin)],
    [names.avgLoss, money(s.avgLoss)],
    [names.commission, money(s.commission)],
    [names.sharpe, ratio(s.sharpe)],
    [names.sortino, ratio(s.sortino)],
    [names.buyHold, `${money(s.buyHold)} (${percent(s.buyHoldPct)})`],
  ]
  if (s.marginCalls) rows.push([names.marginCalls, number(s.marginCalls)])
  return (
    <>
      <dl className="big">
        {big.map(([name, value, color, more]) => <div key={name}><dt>{name}</dt><dd className={color}>{value}</dd><dd>{more}</dd></div>)}
      </dl>
      <div className="summary">
        <Equity test={test} />
        <dl>
          {rows.map(([name, value, color]) => <div key={name}><dt>{name}</dt><dd className={color}>{value}</dd></div>)}
        </dl>
      </div>
    </>
  )
}

/** The account's value over time. */
function Equity({ test: { tested, times } }: { test: Test }) {
  const box = useRef<HTMLDivElement>(null)
  const [{ width, height }, setSize] = useState({ width: 0, height: 0 })
  const [at, setAt] = useState<number | null>(null)
  useEffect(() => {
    const watch = new ResizeObserver(([e]) => setSize({ width: e!.contentRect.width, height: e!.contentRect.height }))
    watch.observe(box.current!)
    return () => watch.disconnect()
  }, [])
  const { equity, summary: { initialCapital } } = tested
  const last = equity.length - 1
  const [left, right, top, bottom] = [4, 84, 10, 22]
  const [plotWidth, plotHeight] = [width - left - right, height - top - bottom]
  let body = null
  if (last > 0 && plotWidth > 40 && plotHeight > 30) {
    let [low, high] = [initialCapital, initialCapital]
    for (const v of equity) [low, high] = [Math.min(low, v), Math.max(high, v)]
    const pad = (high - low || Math.abs(high) * 0.01 || 1) * 0.05
    ;[low, high] = [low - pad, high + pad]
    const x = (i: number) => left + (i / last) * plotWidth
    const y = (v: number) => top + (1 - (v - low) / (high - low)) * plotHeight
    // The lowest and highest value of each pixel, so that no drop gets lost.
    const points: string[] = []
    const per = Math.max(1, equity.length / plotWidth)
    for (let from = 0; from <= last; from += per) {
      const [a, b] = [Math.floor(from), Math.min(last, Math.max(Math.floor(from), Math.ceil(from + per) - 1))]
      let [least, most] = [a, a]
      for (let i = a; i <= b; i++) {
        if (equity[i]! < equity[least]!) least = i
        if (equity[i]! > equity[most]!) most = i
      }
      for (const i of [...new Set([a, Math.min(least, most), Math.max(least, most), b])]) points.push(`${x(i).toFixed(1)},${y(equity[i]!).toFixed(1)}`)
    }
    const labels = [high - pad, (high + low) / 2, low + pad]
    const over = at === null ? null : Math.min(last, Math.max(0, at))
    body = (
      <>
        <svg width={width} height={height} aria-hidden
          onPointerMove={(e) => setAt(Math.round(((e.clientX - e.currentTarget.getBoundingClientRect().left - left) / plotWidth) * last))}
          onPointerLeave={() => setAt(null)}>
          {labels.map((v) => (
            <g key={v}>
              <line className="grid" x1={left} x2={left + plotWidth} y1={y(v)} y2={y(v)} />
              <text x={left + plotWidth + 8} y={y(v) + 4}>{money(v)}</text>
            </g>
          ))}
          <line className="base" x1={left} x2={left + plotWidth} y1={y(initialCapital)} y2={y(initialCapital)} />
          <polygon points={`${x(0)},${top + plotHeight} ${points.join(' ')} ${x(last)},${top + plotHeight}`} />
          <polyline points={points.join(' ')} />
          <text x={left} y={height - 5}>{when(times[0]!).slice(0, 10)}</text>
          <text x={left + plotWidth} y={height - 5} textAnchor="end">{when(times[last]!).slice(0, 10)}</text>
          {over !== null && (
            <>
              <line className="cross" x1={x(over)} x2={x(over)} y1={top} y2={top + plotHeight} />
              <circle cx={x(over)} cy={y(equity[over]!)} r={4} />
            </>
          )}
        </svg>
        {over !== null && (
          <p className="tip" style={x(over) > width / 2 ? { right: width - x(over) + 10 } : { left: x(over) + 10 }}>
            <b>{money(equity[over]!)}</b>{when(times[over]!)}
          </p>
        )}
      </>
    )
  }
  return (
    <figure>
      <figcaption>{names.equity} <span>{names.equityHint}</span></figcaption>
      <div ref={box} role="img" aria-label={names.equityLabel(money(initialCapital), money(equity[last] ?? initialCapital))}>{body}</div>
    </figure>
  )
}

function Trades({ trades, lot }: { trades: Trade[]; lot: number | null }) {
  if (trades.length === 0) return <p className="none">{names.none}</p>
  const newest = trades.map((trade, i) => ({ trade, nth: i + 1 })).toReversed()
  return (
    <div className="trades">
      <table>
        <thead>
          <tr>{names.columns.map((c, i) => <th key={c}>{i === 2 && lot ? t.trade.volume : c}</th>)}</tr>
        </thead>
        <tbody>
          {newest.slice(0, mostRows).map(({ trade: x, nth }) => (
            <tr key={nth}>
              <td>{nth}</td>
              <td className={x.long ? 'blue' : 'down'}>{x.long ? names.long : names.short}</td>
              <td>{number(lot ? x.qty / lot : x.qty)}</td>
              <td>{when(x.entryTime)}</td>
              <td>{number(x.entryPrice)}</td>
              <td>{x.exit ? when(x.exit.time) : names.stillOpen}</td>
              <td>{x.exit ? number(x.exit.price) : '–'}</td>
              <td className={tone(x.profit)}>{money(x.profit)}</td>
              <td className={tone(x.profit)}>{percent(x.profitPct)}</td>
              <td>{x.exit ? `${x.entryId} → ${x.exit.id}` : x.entryId}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {trades.length > mostRows && <p className="none">{names.more(mostRows, trades.length)}</p>}
    </div>
  )
}
