import type { ReactNode } from 'react'
import type { CardId } from '../analysis/views'
import { cardOf } from './shelf'

// A small drawing of what an indicator looks like. The candles are made up and
// always the same: they stand for no market.

const [width, height, count] = [272, 148, 34]
interface Candle { o: number; h: number; l: number; c: number }

const candles: Candle[] = (() => {
  let seed = 9
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647
  const way = [0.5, 0.2, -0.3, 0.1, 0.9, 1, 0.8, -0.2, -0.6, -0.7, 0.3, 0.6]
  let o = 50
  return Array.from({ length: count }, (_, i) => {
    const c = o + (way[Math.floor((i / count) * way.length)]! + (random() - 0.5) * 2.4) * 2
    const candle = { o, c, h: Math.max(o, c) + random() * 2.2, l: Math.min(o, c) - random() * 2.2 }
    o = c
    return candle
  })
})()
const closes = candles.map((k) => k.c)
const [top, bottom] = [Math.max(...candles.map((k) => k.h)), Math.min(...candles.map((k) => k.l))]
const x = (i: number) => 12 + i * 6.4
const right = x(count - 1) + 5

/** The candles between these heights. */
const scale = (from: number, to: number) => (v: number) => from + ((top - v) / (top - bottom)) * (to - from)
const line = (values: number[], y: (v: number) => number, from = 0) => values.map((v, i) => `${i ? 'L' : 'M'}${x(i + from).toFixed(1)} ${y(v).toFixed(1)}`).join('')
const average = (n: number) => closes.map((_, i) => {
  const part = closes.slice(Math.max(0, i - n + 1), i + 1)
  return part.reduce((a, b) => a + b, 0) / part.length
})
const Stroke = ({ d, color = 'var(--blue)', dash }: { d: string; color?: string; dash?: string }) => <path d={d} stroke={color} strokeWidth="1.5" strokeDasharray={dash} fill="none" />
const Zone = ({ from, to = right, y, h, color }: { from: number; to?: number; y: number; h: number; color: string }) => <rect x={x(from)} y={y} width={to - x(from)} height={h} fill={color} fillOpacity="0.16" stroke={color} strokeOpacity="0.5" />

const at = (find: (a: number, b: number) => boolean, from: number, to: number) => {
  let best = from
  for (let i = from; i <= to; i++) if (find(closes[i]!, closes[best]!)) best = i
  return best
}
const high = at((a, b) => a > b, 12, 26)
const low = at((a, b) => a < b, 3, 14)
const last = at((a, b) => a < b, high, count - 1)
const full = scale(16, 130)
const lifted = scale(14, 84)

/** A line in its own field below the candles. */
const Field = ({ values, second, bars }: { values: number[]; second?: number[]; bars?: boolean }) => {
  const [most, least] = [Math.max(...values, ...(second ?? [])), Math.min(...values, ...(second ?? []))]
  const y = (v: number) => 102 + ((most - v) / (most - least || 1)) * 36
  return (
    <>
      <path d={`M0 94.5H${width}`} stroke="var(--line)" />
      {bars && values.map((v, i) => <rect key={i} x={x(i) - 2} y={Math.min(y(v), y(0))} width="4" height={Math.max(1, Math.abs(y(v) - y(0)))} fill={v >= 0 ? 'var(--up)' : 'var(--down)'} fillOpacity="0.5" />)}
      <Stroke d={line(values, y)} />
      {second && <Stroke d={line(second, y)} color="var(--warn)" />}
    </>
  )
}
const rises = closes.map((_, i) => {
  const part = closes.slice(Math.max(0, i - 6), i + 1)
  const [up, down] = [0, 0].map((_, side) => part.slice(1).reduce((sum, v, k) => sum + Math.max(0, side ? part[k]! - v : v - part[k]!), 0))
  return i ? (100 * up!) / (up! + down! || 1) : 50
})
const smooth = (values: number[]) => values.map((_, i) => { const p = values.slice(Math.max(0, i - 3), i + 1); return p.reduce((a, b) => a + b, 0) / p.length })
const gap = average(5).map((v, i) => v - average(12)[i]!)
const ranges = smooth(candles.map((k) => k.h - k.l))

/** Behind or over the candles, by the id of the library. `low`: with a field below. */
const drawings: Record<string, { low?: true; draw: (y: (v: number) => number) => ReactNode }> = {
  'lumen:structure': { draw: (y) => <><Stroke color="var(--muted)" d={`M${x(0)} ${y(closes[0]!)}L${x(low)} ${y(candles[low]!.l)}L${x(high)} ${y(candles[high]!.h)}L${x(last)} ${y(candles[last]!.l)}`} /><Stroke color="var(--up)" dash="4 3" d={`M${x(1)} ${y(candles[4]!.h) - 4}H${x(high)}`} /></> },
  'lumen:levels': { draw: (y) => <><Stroke color="var(--muted)" dash="4 3" d={`M0 ${y(top)}H${width}`} /><Stroke color="var(--muted)" dash="4 3" d={`M0 ${y(bottom)}H${width}`} /><Stroke color="var(--muted)" dash="1 3" d={`M${x(last)} ${y(candles[last]!.l)}H${width}`} /></> },
  'lumen:sessions': { draw: (y) => [[1, 9], [11, 20], [22, 31]].map(([a, b]) => { const part = candles.slice(a, b! + 1); const from = y(Math.max(...part.map((k) => k.h))); return <Zone key={a} from={a!} to={x(b!)} y={from} h={y(Math.min(...part.map((k) => k.l))) - from} color="var(--muted)" /> }) },
  'lumen:orderBlocks': { draw: (y) => <><Zone from={low} y={y(candles[low]!.h)} h={Math.max(10, y(candles[low]!.l) - y(candles[low]!.h))} color="var(--up)" /><Zone from={high} y={y(candles[high]!.h)} h={12} color="var(--down)" /></> },
  'lumen:gaps': { draw: (y) => <><Zone from={14} y={y(closes[15]!)} h={11} color="var(--up)" /><Zone from={high + 1} y={y(closes[high + 2]!) - 6} h={9} color="var(--down)" /></> },
  'lumen:ote': { draw: (y) => { const [a, b] = [y(candles[high]!.h), y(candles[low]!.l)]; return <><Stroke color="var(--warn)" dash="4 3" d={`M${x(low)} ${b}L${x(high)} ${a}`} /><Zone from={high} y={a + (b - a) * 0.62} h={(b - a) * 0.17} color="var(--warn)" /></> } },
  'lumen:divergences': { low: true, draw: (y) => <><Stroke color="var(--down)" d={`M${x(high - 8)} ${y(candles[high - 8]!.h) - 4}L${x(high)} ${y(candles[high]!.h) - 4}`} /><Field values={closes.map((c, i) => c - closes[0]! - Math.max(0, i - high + 6) * 2)} /></> },
  'lumen:barriers': { draw: (y) => <><Zone from={low} to={x(low + 9)} y={y(candles[low]!.l) - 52} h={76} color="var(--up)" /><Stroke color="var(--up)" d={`M${x(low)} ${y(candles[low]!.l) - 52}H${x(low + 9)}`} /><Stroke color="var(--down)" d={`M${x(low)} ${y(candles[low]!.l) + 24}H${x(low + 9)}`} /><Stroke color="var(--warn)" dash="4 3" d={`M${x(low + 9)} ${y(candles[low]!.l) - 52}v76`} /></> },
  'lumen:ema': { draw: (y) => <><Stroke d={line(average(6), y)} /><Stroke color="var(--muted)" d={line(average(20), y)} /></> },
  'builtin:ema': { draw: (y) => <Stroke color="var(--warn)" d={line(average(6), y)} /> },
  'builtin:sma': { draw: (y) => <Stroke d={line(average(9), y)} /> },
  'lumen:vwap': { draw: (y) => <Stroke color="var(--violet)" d={line(average(count), y)} /> },
  'builtin:vwap': { draw: (y) => <Stroke color="var(--violet)" d={line(average(count), y)} /> },
  'lumen:profile': {
    draw: () => Array.from({ length: 22 }, (_, i) => {
      const w = (Math.exp(-(((i - 12) / 4) ** 2)) * 0.9 + Math.exp(-(((i - 4) / 2) ** 2)) * 0.4 + 0.06) * 70
      return <rect key={i} x={width - w} y={14 + i * 5.4} width={w} height="4" fill="var(--blue)" fillOpacity={i > 7 && i < 17 ? 0.6 : 0.25} />
    }),
  },
  'lumen:atrBands': { draw: (y) => <><Stroke color="var(--muted)" d={`M${x(8)} ${y(closes[8]!) - 34}H${width}`} /><Stroke color="var(--muted)" d={`M${x(8)} ${Math.min(140, y(closes[8]!) + 34)}H${width}`} /></> },
  'lumen:volume': { low: true, draw: () => candles.map((k, i) => { const h = 8 + (k.h - k.l) * 4; return <rect key={i} x={x(i) - 2} y={height - h} width="4" height={h} fill={k.c >= k.o ? 'var(--up)' : 'var(--down)'} fillOpacity="0.4" /> }) },
  'lumen:anchored': { draw: (y) => <>{[-9, 0, 9].map((far) => <Stroke key={far} color="var(--warn)" dash={far ? '4 3' : undefined} d={line(average(count).slice(low).map((v, i) => v + (far * i) / count), y, low)} />)}</> },
  'lumen:delta': { low: true, draw: () => <Field values={closes.map((c) => c - closes[0]!)} /> },
  'lumen:dots': { draw: (y) => <>{closes.map((c, i) => i % 3 === 1 && <circle key={i} cx={x(i)} cy={y(c)} r={3 + ((i * 7) % 9)} fill={c >= candles[i]!.o ? 'var(--up)' : 'var(--down)'} fillOpacity="0.5" />)}</> },
  'lumen:absorption': { draw: (y) => <rect x={x(low) - 14} y={y(candles[low]!.h)} width="34" height={y(candles[low]!.l) - y(candles[low]!.h)} fill="var(--warn)" fillOpacity="0.12" stroke="var(--warn)" /> },
  'lumen:sweeps': { draw: (y) => { const at = y(candles[high]!.h); return <><Stroke color="var(--text)" dash="3 3" d={`M${x(6)} ${at + 9}H${x(high)}`} /><Stroke color="var(--text)" d={`M${x(high)} ${at + 9}V${at - 6}l-4 5m4 -5l4 5`} /></> } },
  'builtin:bb': { draw: (y) => <><Stroke color="var(--muted)" d={line(average(9), y)} />{[-1, 1].map((s) => <Stroke key={s} d={line(average(9).map((v, i) => v + s * ranges[i]! * 1.6), y)} />)}</> },
  'builtin:supertrend': { draw: (y) => <><Stroke color="var(--up)" d={line(average(7).slice(low, high + 3).map((v) => v - 4), y, low)} /><Stroke color="var(--down)" d={line(average(7).slice(high + 3).map((v) => v + 4), y, high + 3)} /></> },
  'builtin:rsi': { low: true, draw: () => <Field values={rises} /> },
  'builtin:stoch': { low: true, draw: () => <Field values={rises} second={smooth(rises)} /> },
  'builtin:macd': { low: true, draw: () => <Field values={gap} second={smooth(gap)} bars /> },
  'lumen:heatmap': { draw: (y) => <>{Array.from({ length: 13 }, (_, row) => candles.map((k, i) => { const at = 14 + row * 9.6; const v = (row * 7 + i * 3 + row * i) % 5; const wall = row === 2; return i % 2 === 0 && i > 5 && (at + 9 < y(k.h) - 5 || at > y(k.l) + 5) && <rect key={`${row} ${i}`} x={x(i) - 3} y={at} width="12.8" height="9" fill={wall ? 'var(--heat-wall)' : `var(--heat-${v + 1})`} fillOpacity={wall ? 0.9 : 0.6} /> }))}</> },
  'lumen:tracker': { low: true, draw: () => <Field values={average(3).map((v, i) => v + Math.sin(i / 2) * 2)} second={average(9)} /> },
  'lumen:imbalance': { low: true, draw: () => <Field values={average(4)} /> },
  'lumen:us10y': { low: true, draw: () => <Field values={average(5)} /> },
  'lumen:cot': { low: true, draw: () => <>{candles.map((_, i) => { const h = Math.max(1, Math.abs(i - 13)); return <rect key={i} x={x(i) - 3} y={i < 13 ? 118 : 118 - h} width="6" height={h} fill={i < 13 ? 'var(--down)' : 'var(--up)'} />; })}</> },
  'builtin:atr': { low: true, draw: () => <Field values={ranges} /> },
}
const trades = (y: (v: number) => number) => [[low, true], [high, false], [last, true]].map(([i, buy]) => {
  const k = candles[i as number]!
  const [px, py, s] = [x(i as number), buy ? y(k.l) + 5 : y(k.h) - 5, buy ? 1 : -1]
  return <path key={i as number} d={`M${px} ${py}l4 ${7 * s}h-8z`} fill={buy ? 'var(--blue)' : 'var(--down)'} />
})

const Bars = ({ of, base = 124, color = 'var(--blue)', wide = 14, faint = () => false }: { of: number[]; base?: number; color?: string; wide?: number; faint?: (i: number) => boolean }) =>
  <>{of.map((h, i) => <rect key={i} x={20 + i * (232 / of.length)} y={base - h} width={wide} height={h} fill={color} fillOpacity={faint(i) ? 0.4 : 1} />)}</>
const Sides = ({ of }: { of: number[] }) => <><path d="M136 6V142" stroke="var(--muted)" />{of.map((v, i) => <rect key={i} x={v < 0 ? 136 + v : 136} y={12 + i * (128 / of.length)} width={Math.abs(v)} height="9" fill="var(--blue)" fillOpacity={v < 0 ? 0.45 : 1} />)}</>
const Arc = ({ at: cx, share, warn }: { at: number; share: number; warn?: boolean }) => (
  <>{[1, share].map((s, i) => { const a = Math.PI * (1 - s); return <path key={i} d={`M${cx - 30} 86A30 30 0 0 1 ${cx + 30 * Math.cos(a)} ${86 - 30 * Math.sin(a)}`} fill="none" strokeWidth="7" stroke={i ? (warn ? 'var(--warn)' : 'var(--blue)') : 'var(--widget)'} /> })}</>
)
const Fan = ({ from }: { from: number }) => <><path d={`M${from} 74L256 18V130z`} fill="var(--blue)" fillOpacity="0.15" /><path d={`M${from} 74L256 44V104z`} fill="var(--blue)" fillOpacity="0.25" /></>
const Rows = ({ of }: { of: [string, number][] }) => <>{of.map(([color, wide], i) => <g key={i}><circle cx="26" cy={30 + i * 24} r="4" fill={color} /><rect x="42" y={26 + i * 24} width={wide} height="7" rx="3" fill="var(--widget)" /><rect x="218" y={26 + i * 24} width="34" height="7" rx="3" fill="var(--widget)" /></g>)}</>
const wave = (of: number[], shift: number) => of.slice(0, count).map((v, i) => `${i ? 'L' : 'M'}${x(i)} ${full(v) * 0.5 + shift}`).join('')
const [up, down, warn] = ['var(--up)', 'var(--down)', 'var(--warn)']
/** What the cards on the right look like. */
const cardDrawings: Record<CardId, ReactNode> = {
  setup: <>{[0, 1, 2, 3, 4].map((i) => <rect key={i} x={20 + i * 47} y="30" width="43" height="6" rx="3" fill={i === 3 ? 'var(--widget)' : up} />)}{[0, 1, 2].map((i) => <rect key={i} x={20 + i * 79} y="54" width="74" height="40" rx="6" fill="var(--raised)" />)}<rect x="20" y="108" width="232" height="22" rx="6" fill="var(--accent)" /></>,
  bias: <Rows of={[[up, 90], [up, 70], ['var(--muted)', 100], [up, 80]]} />,
  liquidity: <><path d="M20 74H252" stroke="var(--blue)" strokeDasharray="4 3" />{[24, 46, 102, 124].map((v) => <path key={v} d={`M20 ${v}H${v === 46 ? 252 : 190}`} stroke={v < 74 ? down : up} strokeWidth="2" />)}</>,
  pulse: <><Arc at={52} share={0.82} warn /><Arc at={136} share={0.6} /><Arc at={220} share={0.35} /></>,
  spots: <Rows of={[[down, 110], [warn, 130], [down, 90], [up, 120]]} />,
  depth: <><rect x="20" y="16" width="132" height="8" rx="4" fill={up} /><rect x="154" y="16" width="98" height="8" rx="4" fill={down} />{[70, 92, 34, 48, 60, 84, 74, 130].map((v, i) => <g key={i} fill={i < 4 ? down : up}><rect x="20" y={36 + i * 13} width="34" height="7" rx="3" fillOpacity="0.8" /><rect x="66" y={36 + i * 13} width={v} height="8" rx="2" fillOpacity="0.45" /></g>)}</>,
  walls: <Rows of={[[down, 90], [up, 90]]} />,
  execution: <><Bars of={[30, 38, 26, 44, 34, 40, 28, 36, 42, 32, 38, 30]} color="var(--muted)" wide={12} faint={() => true} /><rect x="117" y="44" width="12" height="80" fill={warn} /></>,
  volume: <><Bars of={[30, 36, 28, 40, 70, 92, 80, 60]} wide={22} faint={(i) => i < 7} /><Stroke color="var(--text)" d="M31 100L60 92L89 98L118 86L147 66L176 48L205 56L234 72" /></>,
  sentiment: <>{[27, 41, 63, 35].map((v, i) => <g key={v}><rect x="20" y={22 + i * 28} width={2.3 * v} height="12" rx="4" fill={up} /><rect x={24 + 2.3 * v} y={22 + i * 28} width={228 - 2.3 * v} height="12" rx="4" fill={down} /></g>)}</>,
  rates: <><Stroke d={wave(closes, -8)} /><Stroke color="var(--muted)" d={wave(average(6), 32)} /><Stroke color="var(--muted)" d={wave(average(12), 70)} /></>,
  cot: <>{[-52, -44, -36, -24, -12, 10, 22, 34, 46, 54].map((v, i) => <rect key={i} x={20 + i * 23.2} y={v < 0 ? 74 : 74 - v} width="16" height={Math.abs(v)} fill={v < 0 ? down : up} />)}</>,
  strength: <Sides of={[82, 42, 24, 10, -8, -26, -56, -70]} />,
  correlation: <>{Array.from({ length: 25 }, (_, n) => { const [i, j] = [Math.floor(n / 5), n % 5]; return <rect key={n} x={50 + j * 35} y={11 + i * 26} width="32" height="23" rx="3" fill={i === j ? 'var(--raised)' : (i + j) % 3 === 0 ? warn : 'var(--blue)'} fillOpacity={i === j ? 1 : 0.25 + ((i * j + i + j) % 4) * 0.17} /> })}</>,
  leadLag: <><Stroke color={warn} d={wave([...closes.slice(4), ...closes.slice(-1), ...closes.slice(-1), ...closes.slice(-1), ...closes.slice(-1)], 6)} /><Stroke d={wave(closes, 6)} /><Bars of={[6, 12, 22, 34, 48, 30, 18, 8]} base={138} color="var(--blue)" wide={20} faint={(i) => i !== 4} /></>,
  smt: <><Stroke color="var(--muted)" d="M16 60L60 34L100 48L170 22L250 50" /><Stroke color="var(--muted)" d="M16 128L60 92L100 116L170 102L250 126" /><Stroke color={warn} d="M60 34L170 22M60 92L170 102" /></>,
  sessions: <><Bars of={[10, 34, 74, 100, 84, 56, 34, 20, 10, 5]} wide={20} faint={(i) => i !== 4} /><path d="M120 12V124" stroke="var(--text)" strokeDasharray="4 3" /></>,
  regime: <><rect x="20" y="50" width="170" height="34" rx="6" fill="var(--blue)" fillOpacity="0.35" /><rect x="194" y="50" width="58" height="34" rx="6" fill="var(--accent)" /></>,
  expected: <><Fan from={100} /><Stroke color="var(--text)" d="M16 100L34 84L52 92L70 62L84 70L100 74" /></>,
  volatility: <><Stroke color="var(--muted)" d="M20 20L78 34L136 44L194 50L252 54" /><Stroke color="var(--muted)" d="M20 126L78 120L136 114L194 108L252 104" /><Stroke d="M20 60L78 62L136 70L194 76L252 78" /></>,
  rules: <>{[[40, 150, up], [88, 90, warn]].map(([v, wide, color]) => <g key={v}><rect x="20" y={v} width="232" height="8" rx="4" fill="var(--widget)" /><rect x="20" y={v} width={wide} height="8" rx="4" fill={color as string} /></g>)}</>,
  rulesLog: <Rows of={[[warn, 130], ['var(--text)', 150], ['var(--muted)', 90]]} />,
  rulesHistory: <><Stroke color="var(--blue)" dash="5 4" d="M20 24H252" /><Stroke color="var(--text)" d="M20 74L66 66L112 70L158 56L204 60L252 46" /><Stroke color={down} d="M20 126L66 120L112 120L158 112L204 112L252 104" /></>,
  rulesDays: <>{[up, 'none', 'none', up, 'none', 'none', 'var(--muted)'].map((color, i) => <rect key={i} x={21 + i * 34} y="50" width="28" height="46" rx="5" fill="var(--raised)" stroke={color} strokeWidth="2" />)}</>,
  monteCarlo: <><Fan from={20} /><Stroke d="M20 74L256 52" /><path d="M20 136H256" stroke={down} /></>,
  excursions: <><path d="M30 12V130H256" stroke="var(--muted)" fill="none" />{Array.from({ length: 30 }, (_, i) => <circle key={i} r="2.8" cx={i % 2 ? 40 + ((i * 37) % 80) : 110 + ((i * 53) % 130)} cy={i % 2 ? 24 + ((i * 29) % 80) : 84 + ((i * 17) % 40)} fill={i % 2 ? up : down} />)}<path d="M126 12V130" stroke={warn} strokeDasharray="4 3" /></>,
  exposure: <Sides of={[90, 34, -28, -74]} />,
  divergences: <><Stroke color="var(--muted)" d="M16 70L70 30L120 52L190 18L250 60" /><Stroke color={down} d="M70 24L190 12" /><Stroke d="M16 130L70 90L120 112L190 106L250 136" /><Stroke color={down} d="M70 84L190 100" /></>,
  barrier: <>{([[20, 74, up], [97, 116, down], [216, 36, warn]] as const).map(([at, wide, color]) => <rect key={at} x={at} y="60" width={wide} height="26" rx="4" fill={color} />)}</>,
  triggers: <Rows of={[[up, 120], [up, 90], [down, 60]]} />,
  equity: <><path d="M120 62L150 78L180 58V56H120z" fill={down} fillOpacity="0.4" /><Stroke color="var(--text)" d="M16 126L50 112L84 116L120 60L150 78L190 52L220 40L252 22" /><Stroke color="var(--muted)" dash="4 3" d="M16 126H252" /></>,
  sources: <>{([[150, up], [100, up], [24, down]] as const).map(([wide, color], i) => <g key={wide}><rect x="20" y={38 + i * 30} width="44" height="7" rx="3" fill="var(--widget)" /><rect x="80" y={36 + i * 30} width={wide} height="11" rx="3" fill={color} /></g>)}</>,
}

export function Preview({ id, strategy }: { id: string; strategy: boolean }) {
  const card = cardOf(id)
  if (card) return <svg className="preview" viewBox={`0 0 ${width} ${height}`} fill="none" aria-hidden="true">{cardDrawings[card]}</svg>
  const found = drawings[id]
  const y = found?.low ? lifted : full
  return (
    <svg className="preview" viewBox={`0 0 ${width} ${height}`} aria-hidden="true">
      {candles.map((k, i) => {
        const color = k.c >= k.o ? 'var(--chart-up)' : 'var(--chart-down)'
        return <g key={i} fill={color} stroke={color}><path d={`M${x(i)} ${y(k.h)}V${y(k.l)}`} /><rect x={x(i) - 2} y={y(Math.max(k.o, k.c))} width="4" height={Math.max(1, Math.abs(y(k.o) - y(k.c)))} stroke="none" /></g>
      })}
      {found?.draw(y)}
      {strategy && trades(y)}
    </svg>
  )
}
