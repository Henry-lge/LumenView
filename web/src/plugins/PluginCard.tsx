import { useEffect, useSyncExternalStore } from 'react'
import { Badge, Card, Loading } from '../analysis/Card'
import { path, Plot, W } from '../analysis/plots'
import { number } from '../pine/numbers'
import { colors } from './run'
import type { PluginStore } from './store'
import type { CardContent } from './types'
import { w } from './words'

export const titleOf = (store: PluginStore, plugin: string) => store.find(plugin)?.manifest?.title ?? plugin

/** The card of a plugin for the chart that is analysed. What it says is only ever shown as text. */
export function PluginCard({ store, plugin, chart, symbol }: { store: PluginStore; plugin: string; chart: string; symbol: string }) {
  const { cards, states, sandbox } = useSyncExternalStore(store.subscribe, store.snapshot)
  // In no chart yet, so nobody has read the list.
  useEffect(() => { if (sandbox === null) void store.load() }, [store, sandbox])
  const badge = <Badge hint={w.cardHint}>{w.cardBadge}</Badge>
  const here = store.placed.find((p) => p.plugin === plugin && p.chart === chart && !p.hidden)
  if (sandbox && store.find(plugin)?.state !== 'on') return <Card badge={badge}><p className="hint">{w.cardOff}</p></Card>
  if (!here) return <Card badge={badge}><p className="hint">{w.cardElsewhere} <button className="link" onClick={() => store.show(plugin, chart)}>{w.cardHere}</button></p></Card>
  const [state, card] = [states[here.id], cards[here.id]]
  if (state?.kind === 'error') return <Card badge={badge}><p className="failed">{state.line > 0 ? `${w.failed(state.line)}: ` : ''}{state.message}</p></Card>
  if (state?.kind !== 'ready') return <Card badge={badge}><Loading text={w.waiting} /></Card>
  if (!card || card.symbol !== symbol) return <Card badge={badge}><p className="hint">{w.cardNothing}</p></Card>
  return <Card badge={badge} says={card.content.says || undefined}><Content {...card.content} /></Card>
}

const height = 72

/** Where the pen goes for one line. A gap lifts it. All lines share the scale. */
export function drawnLines(lines: CardContent['lines']): string[] {
  const all = lines.flatMap((l) => l.values).filter((v) => v !== null)
  const [low, high] = [all.reduce((a, b) => Math.min(a, b), Infinity), all.reduce((a, b) => Math.max(a, b), -Infinity)]
  const y = (v: number) => (high === low ? height / 2 : 4 + ((high - v) / (high - low)) * (height - 8))
  return lines.map(({ values }) => {
    const parts: [number, number][][] = [[]]
    values.forEach((v, i) => (v === null ? parts.push([]) : parts.at(-1)!.push([(i / Math.max(1, values.length - 1)) * W, y(v)])))
    return parts.map(path).join('')
  })
}

function Content({ rows, lines }: CardContent) {
  const color = (i: number) => lines[i]!.color ?? colors[i % colors.length]!
  return (
    <>
      {rows.length > 0 && <dl>{rows.map((r, i) => <div key={i}><dt>{r.label}</dt><dd className={r.tone ? `tone-${r.tone}` : ''}>{typeof r.value === 'number' ? number(r.value) : r.value}</dd></div>)}</dl>}
      {lines.length > 0 && (
        <>
          <Plot height={height} label={lines.map((l) => l.title).join(', ')}>{drawnLines(lines).map((d, i) => <path key={i} d={d} style={{ stroke: color(i), strokeWidth: 1.5 }} />)}</Plot>
          <p className="key">{lines.map((l, i) => <span key={i}><i className="line" style={{ background: color(i) }} />{l.title}</span>)}</p>
        </>
      )}
    </>
  )
}
