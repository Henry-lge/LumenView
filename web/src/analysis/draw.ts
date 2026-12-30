import type { Box, Chart, Histogram, Hot, Label, LinePlot, Segment, Strip, StudyContent } from '../chart/api'
import { price } from '../format'
import { theme, themed } from '../chart/view'
import { stepOf as frameOf } from '../core/frames'
import { buyers, type DepthMoment, longest, perBar, sumOf, toneOf, type WallRule } from '../depth/book'
import { heatmapIn, type History, type Known, wallsIn } from '../depth/source'
import { rangeText, w as depthWords } from '../depth/words'
import { plot as pane } from '../markets/panes'
import { stepOf } from '../ladder/ladder'
import type { Timeframe } from '../core/feed'
import { anchors, filterOf, Free, framesOf, inputsOf, News, type Own, type OwnId, type StudiedId, zoneFrames } from './own'
import type { Absorption, AnchoredVwap, BarrierRule, Bubbles, CumulativeDelta, Divergence, Divergences, SetupTrade, Studied, Study, Sweeps, TripleBarrier } from './studies'
import type { Level, LevelKind, Overlays, Profile } from './types'
import { isBuiltIn, isUsual, type Ranged, ranges, type Span, spansOf, zoned } from './windows'
import { s as studyWords } from './studyWords'
import { levelShort, ownWords, sessionShort, spanNames, w } from './words'

export const violet = '#bf52cb'
/** Read while drawing: the user can change the colours. */
const inkOf = () => ({
  ema50: `${theme.accent}b3`, ema200: `${theme.mark}8c`, vwap: violet, up: theme.up, down: theme.down, level: theme.mark, asia: theme.mark,
  /** Behind names, so that lines and candles do not run through them. */
  plate: `${theme.background}d9`, equal: theme.warn, swing: theme.text, ote: theme.warn, strong: theme.bright,
  spans: { asia: theme.mark, london: theme.accent, newYork: violet, londonClose: theme.crosshair } as Record<string, string>,
})
let ink = inkOf()
themed.add(() => (ink = inkOf()))
const most = { swings: 30, breaks: 12 }

const plot = (title: string, values: LinePlot['values'], color: string, width = 1): LinePlot => ({
  kind: 'line', title, values, color, width, offset: 0, pane: true, priceScale: false, legend: true, overlay: true, bridged: false,
  colors: null, dash: 'solid', base: 0,
})
const box = (part: Pick<Box, 'left' | 'right' | 'top' | 'bottom'> & Partial<Box>): Box => ({
  bars: false, overlay: true, extend: 'none', background: null, border: null, borderWidth: 1, borderStyle: 'solid', text: '',
  textColor: null, textSize: '11', hAlign: 'right', vAlign: 'center', wrap: false, bold: false, ...part,
})
const line = (x1: number, x2: number, y: number, color: string, part: Partial<Segment> = {}): Segment => ({
  bars: false, overlay: true, x1, y1: y, x2, y2: y, extend: 'none', color, style: 'solid', width: 1, ...part,
})
const label = (x: number, y: number, text: string, color: string, part: Partial<Label> = {}): Label => ({
  bars: false, overlay: true, x, y, yloc: 'price', text, style: 'none', color: null, textColor: color, size: '11', align: 'center',
  tooltip: '', bold: false, ...part,
})

const wants = (kind: LevelKind, s: Wanted): boolean => {
  if (kind === 'previousDay') return s('levels', 'day')
  if (kind === 'previousWeek') return s('levels', 'week')
  if (kind === 'equal') return s('levels', 'equal')
  // Single swings have their own marks.
  return kind !== 'swing' && s('sessions', kind) && s('sessions', 'extend')
}
/** Whether an indicator is to be seen, and that part of it if one is named. */
type Wanted = (id: OwnId, part?: string) => boolean

/** The prices of about one screen, and the part of it one line of text takes. */
const textHeight = 0.025
function extent(bars: Chart['bars']): number {
  let [high, low] = [-Infinity, Infinity]
  for (let i = Math.max(0, bars.length - 120); i < bars.length; i++) [high, low] = [Math.max(high, bars.high(i)), Math.min(low, bars.low(i))]
  return high - low
}

/** Levels at nearly the same price share one name. */
export function merged<L extends Level & { name?: string }>(levels: L[], near: number): { price: number; level: L; names: string }[] {
  const out: { price: number; level: L; names: string[] }[] = []
  for (const level of [...levels].sort((a, b) => b.price - a.price)) {
    const last = out.at(-1)
    const name = level.name ?? levelShort(level.kind, level.high)
    if (last && last.price - level.price <= near) last.names.push(name)
    else out.push({ price: level.price, level, names: [name] })
  }
  return out.map((x) => ({ ...x, names: [...new Set(x.names)].join(' · ') }))
}

export interface Mark { index: number; high: boolean; text: string; swing: boolean }

/** Marks on the same side of neighbouring candles become one with several lines, at the swing if there is one. */
export function stacked(marks: Mark[]): Mark[] {
  const out: Mark[] = []
  for (const high of [true, false]) {
    let last: Mark | undefined
    for (const m of marks.filter((m) => m.high === high).sort((a, b) => a.index - b.index)) {
      if (!last || m.index - last.index > 2 || (m.swing && last.swing)) {
        last = { ...m }
        out.push(last)
        continue
      }
      // The name of the swing stays next to its candle.
      const [near, far] = m.swing ? [m.text, last.text] : [last.text, m.text]
      last.text = high ? `${far}\n${near}` : `${near}\n${far}`
      if (m.swing) { last.index = m.index; last.swing = true }
    }
  }
  return out
}

/** Volume by price at the right edge. Its value area is denser, and valleys lie behind it. */
function volumes(p: Profile, width: number, of: string, quiet = false): Histogram[] {
  const bars = p.rows.map((size, i) => {
    const bottom = p.bottom + i * p.step
    const middle = bottom + p.step / 2
    return { bottom, top: bottom + p.step, size, color: middle >= p.val && middle <= p.vah ? `${theme.accent}61` : `${theme.accent}29` }
  })
  const mark = (name: string, price: number, main: boolean) => ({
    price, label: main || !quiet ? name + of : '', color: main ? ink.equal : ink.level, dash: main ? 'solid' as const : 'dashed' as const, width: 1, across: false,
  })
  return [
    { overlay: true, width, max: 1, bars: p.low.map((x) => ({ ...x, size: 1, color: `${ink.level}1a` })) },
    { overlay: true, width, bars, marks: [mark('POC', p.poc, true), mark('VAH', p.vah, false), mark('VAL', p.val, false)] },
  ]
}

const spanName = (s: Span) => (isBuiltIn(s.name) ? spanNames[s.name] : s.name)
const colorOf = (s: Span) => s.color ?? ink.spans[s.name] ?? ink.ote
/** What a window shows without a colour of its own. */
export const usualColor = (name: string) => ink.spans[name] ?? ink.ote

/** High and low of the newest finished window of each kind, until the price goes through them. */
function extended(windows: Ranged[], bars: Chart['bars']) {
  const newest = new Map(windows.filter((x) => x.complete).map((x) => [x.span.name, x]))
  return [...newest.values()].flatMap((x) => [true, false].map((high) => {
    const price = high ? x.high : x.low
    let at = x.last + 1
    while (at < bars.length && (high ? bars.high(at) <= price : bars.low(at) >= price)) at++
    const taken = at < bars.length
    return { name: `${spanName(x.span)} ${high ? 'H' : 'L'}`, color: colorOf(x.span), high, price, from: bars.time(x.last), to: bars.time(Math.min(at, bars.length - 1)), taken }
  }))
}

export interface OteZone {
  up: boolean; from: number; to: number
  /** The prices where the move begins and ends. */
  start: number; end: number
  top: number; bottom: number; middle: number; half: number
  /** Percent and price of each line, from the shallowest. */
  steps: { part: number; price: number }[]
  /** An order block of the same direction that it meets. */
  block: boolean
}

/** The zone with the shares the user wants. */
export function oteOf(o: Overlays, inputs: Record<string, unknown>): OteZone | null {
  if (!o.ote) return null
  const { direction, from, to, high, low } = o.ote
  const up = direction === 'up'
  const at = (part: number) => (up ? high - ((high - low) * part) / 100 : low + ((high - low) * part) / 100)
  const [near, middle, far] = [inputs.from, inputs.middle, inputs.to].map(Number).sort((a, b) => a - b) as [number, number, number]
  const [top, bottom] = [Math.max(at(near), at(far)), Math.min(at(near), at(far))]
  return {
    up, from, to, start: up ? low : high, end: up ? high : low, top, bottom, middle: at(middle), half: at(50),
    steps: [...new Set([50, near, middle, far])].map((part) => ({ part, price: at(part) })),
    block: o.zones.some((z) => z.kind === 'orderBlock' && z.direction === direction && z.top >= bottom && z.bottom <= top),
  }
}

/** Everything the user wants to see, for the candles the chart has. */
/** `offset`: how far the server is ahead of UTC, in seconds. null: not known, or candles that are longer than the windows. */
export function content(o: Overlays, chart: Pick<Chart, 'bars'>, list: readonly Own[], others: ReadonlyMap<string, Overlays> = new Map(), offset: number | null = null): StudyContent {
  const seen = new Map(list.filter((x) => !x.hidden).map((x) => [x.id, inputsOf(x)]))
  const s: Wanted = (id, part) => seen.has(id) && (part === undefined || seen.get(id)![part] === true)
  const { bars } = chart
  if (bars.length === 0) return { start: 0 }
  const first = bars.time(0)
  const newest = bars.time(bars.length - 1)
  // What still counts ends at the newest candle and moves on with it. Broken zones and filled gaps are no longer in the list.
  const plots: LinePlot[] = []
  const boxes: Box[] = []
  const lines: Segment[] = []
  const labels: Label[] = []
  const marks: Mark[] = []
  const near = textHeight * extent(bars)

  // The lists count backwards from a candle that both know.
  const end = bars.find(o.end)
  const aligned = (values: (number | null)[]) => {
    const from = end + 1 - values.length
    return from >= 0 ? [...new Array<null>(from).fill(null), ...values] : values.slice(-from)
  }
  if (end >= 0 && bars.time(end) === o.end) {
    if (s('ema', 'ema50')) plots.push(plot(`EMA ${o.averages[0]}`, aligned(o.ema50), ink.ema50))
    if (s('ema', 'ema200')) plots.push(plot(`EMA ${o.averages[1]}`, aligned(o.ema200), ink.ema200))
    if (s('vwap') && o.vwap.length) {
      const day = (i: number) => Math.floor(bars.time(i) / 86_400_000)
      // A gap where the next day begins, as the average begins anew.
      const values = aligned(o.vwap).map((v, i) => (i > 0 && day(i) !== day(i - 1) ? null : v))
      plots.push(plot('VWAP', values, ink.vwap, 1.5))
    }
  }

  if (s('structure', 'premium') && o.range && o.rangeFrom !== null) {
    const { high, low, mid } = o.range
    const part = { left: o.rangeFrom, right: newest, hAlign: 'left' }
    boxes.push(
      box({ ...part, top: high, bottom: mid, background: `${ink.down}14`, text: 'Premium', textColor: `${ink.down}aa`, vAlign: 'top' }),
      box({ ...part, top: mid, bottom: low, background: `${ink.up}14`, text: 'Discount', textColor: `${ink.up}aa`, vAlign: 'bottom' }),
    )
    lines.push(line(o.rangeFrom, newest, mid, ink.level, { style: 'dashed' }))
  }
  const spans = seen.has('sessions') ? spansOf(seen.get('sessions')!) : []
  /** The levels and the box of a whole session belong to the usual hours. */
  const usual = (kind: string) => spans.some((x) => x.name === kind && isUsual(x)) && seen.get('sessions')!.zone === 'America/New_York'
  const windows = offset === null || !spans.length ? [] : ranges(bars, spans, zoned(String(seen.get('sessions')!.zone), offset), s('sessions', 'recent'))
  const strips: Strip[] = windows.map((x) => ({ from: x.first, to: x.last, text: spanName(x.span), color: colorOf(x.span) }))
  for (const x of windows.filter((x) => x.span.draw === 'box')) {
    const color = colorOf(x.span)
    // From edge to edge of the candles, not from middle to middle.
    boxes.push(box({ bars: true, left: x.first - 0.5, right: x.last + 0.5, top: x.high, bottom: x.low, background: `${color}12`, border: `${color}80`, borderStyle: 'dashed' }))
  }
  if (s('sessions', 'asia') && usual('asia')) {
    for (const x of o.sessions.filter((x) => x.kind === 'asia' && x.to > first).slice(-3)) {
      boxes.push(box({ left: Math.max(first, x.from), right: Math.min(newest, x.to), top: x.high, bottom: x.low, background: `${ink.asia}16`, text: x.to <= newest ? 'Asia' : '', textColor: `${ink.asia}aa`, vAlign: 'top', hAlign: 'left' }))
    }
  }
  const histograms: Histogram[] = []
  const day = s('profile', 'day') ? o.profile : null
  const session = s('profile', 'session') ? o.sessionProfile : null
  if (day) histograms.push(...volumes(day, 0.28, ''))
  // In front of the day and half as wide, so that both can be read. Then only its POC has a name.
  if (session) histograms.push(...volumes(session.profile, 0.14, ` ${sessionShort[session.kind]}`, day !== null))
  const edge = histograms.flatMap((h) => h.marks ?? []).filter((m) => m.label).map((m) => m.price)

  const zones = { orderBlock: seen.get('orderBlocks'), fairValueGap: seen.get('gaps') }
  // Those of larger candles lie behind, as they are higher.
  const sources = [...zoneFrames].reverse().map((frame) => ({ frame: frame as string, from: frame === o.timeframe ? o : others.get(frame) }))
  const all = [{ frame: '', from: o }, ...sources].flatMap(({ frame, from }) => {
    const left = { orderBlock: Number(zones.orderBlock?.most ?? 0), fairValueGap: Number(zones.fairValueGap?.most ?? 0) }
    return (from?.zones ?? []).filter((z) => {
      const own = zones[z.kind]
      const frames: string[] = framesOf(own?.frames)
      if (!own || (frame ? !frames.includes(frame) : frames.length > 0)) return false
      return z.strength >= Number(own.strength) && !(own.untouched && z.touches > 0) && left[z.kind]-- > 0
    }).map((z) => ({ z, frame }))
  })
  const named: number[] = []
  for (const { z, frame } of all) {
    const own = zones[z.kind]!
    const color = z.direction === 'up' ? ink.up : ink.down
    const block = z.kind === 'orderBlock'
    // The stronger, the denser. FVGs have a dotted edge.
    const alpha = Math.round(18 + z.strength * 4).toString(16)
    boxes.push(box({
      left: Math.max(first, z.time), right: newest, top: z.top, bottom: z.bottom, background: `${color}${alpha}`,
      border: `${color}66`, borderStyle: block ? 'solid' : 'dotted',
    }))
    if (!own.labels) continue
    // Beside the newest candle, or at the end of the zone where the names of a profile need that place.
    const y = (z.top + z.bottom) / 2
    if (named.some((n) => Math.abs(n - y) < near)) continue
    named.push(y)
    const taken = edge.some((e) => Math.abs(e - y) < 3 * near)
    labels.push(label(taken ? bars.length - 1 : bars.length - 0.6, y, `${block ? 'OB' : 'FVG'} ${frame && `${frame} · `}${z.strength}`, color, { bars: true, style: taken ? 'label_right' : 'label_left', align: 'left', color: ink.plate }))
  }

  const shown = o.levels.filter((l) => wants(l.kind, s) && (!isBuiltIn(l.kind) || usual(l.kind)))
  const open = shown.filter((l) => l.state === 'open' || l.state === 'testing')
  const colored = (l: Level) => (l.kind === 'equal' ? ink.equal : l.kind === 'asia' ? ink.asia : ink.level)
  const later = s('sessions', 'extend') ? extended(windows.filter((x) => !usual(x.span.name)), bars) : []
  for (const l of later) {
    lines.push(line(l.from, l.to, l.price, `${l.color}${l.taken ? '55' : 'bb'}`, { style: l.taken ? 'dashed' : 'solid' }))
  }
  for (const l of open) lines.push(line(Math.max(first, l.time), newest, l.price, `${colored(l)}bb`, { style: l.kind === 'equal' ? 'dotted' : 'solid' }))
  for (const { price, level, names } of merged<Level & { name?: string; color?: string }>([...open, ...later.filter((l) => !l.taken).map((l) => ({ kind: 'asia' as const, high: l.high, price: l.price, time: l.from, state: 'open' as const, reached: null, broken: null, distance: null, name: l.name, color: l.color }))], near)) {
    labels.push(label(bars.length, price, names, level.color ?? colored(level), { bars: true, style: 'label_lower_right', align: 'left', color: ink.plate }))
  }
  // Reached ones end where the price took them.
  for (const l of shown.filter((l) => l.reached !== null && l.state !== 'testing' && l.reached >= first)) {
    lines.push(line(Math.max(first, l.time), l.reached!, l.price, `${ink.level}55`, { style: 'dashed' }))
    marks.push({ index: bars.find(l.reached!), high: l.high, text: `${levelShort(l.kind, l.high)}${l.broken !== l.reached ? ' Sweep' : ''}`, swing: false })
  }

  if (s('structure', 'swings')) {
    for (const x of o.swings.slice(-most.swings)) if (x.time >= first) marks.push({ index: bars.find(x.time), high: x.high, text: x.label?.toUpperCase() ?? (x.high ? 'H' : 'L'), swing: true })
  }
  for (const m of stacked(marks)) {
    labels.push(label(m.index, 0, m.text, m.swing ? ink.swing : `${ink.level}bb`, { bars: true, yloc: m.high ? 'abovebar' : 'belowbar' }))
  }
  if (s('structure', 'breaks')) {
    for (const b of o.breaks.slice(-most.breaks)) {
      if (b.from < first) continue
      const color = b.direction === 'up' ? ink.up : ink.down
      lines.push(line(b.from, b.time, b.price, `${color}cc`, { style: b.kind === 'choch' ? 'dashed' : 'solid' }))
      const middle = (bars.find(b.from) + bars.find(b.time)) / 2
      labels.push(label(middle, b.price, b.kind === 'bos' ? 'BOS' : 'CHoCH', color, { bars: true, style: b.direction === 'up' ? 'label_down' : 'label_up' }))
    }
  }

  if (s('atrBands') && o.dayFrom !== null) {
    for (const [y, name] of [[o.dayHigh, w.dayTop], [o.dayLow, w.dayBottom]] as const) {
      if (y === null) continue
      lines.push(line(Math.max(first, o.dayFrom), newest, y, `${ink.equal}99`, { style: 'dashed' }))
      labels.push(label(Math.max(first, o.dayFrom), y, name, ink.equal, { style: 'label_lower_right', align: 'left' }))
    }
  }
  const areas: Hot[] = []
  const zone = s('ote') ? oteOf(o, seen.get('ote')!) : null
  if (zone) {
    const [left, right] = [Math.max(first, zone.to), newest]
    if (s('ote', 'move') && zone.from >= first) lines.push({ ...line(zone.from, zone.to, zone.start, ink.ote, { style: 'dashed' }), y2: zone.end })
    boxes.push(box({ left, right, top: zone.top, bottom: zone.bottom, background: `${ink.ote}33`, border: ink.ote, text: 'OTE', textColor: ink.ote, textSize: '11', bold: true, hAlign: 'left', vAlign: 'bottom' }))
    lines.push(line(left, right, zone.middle, ink.ote, { style: 'dashed' }))
    if (s('ote', 'half')) lines.push(line(left, right, zone.half, ink.ote, { style: 'dashed' }))
    areas.push({ id: 'ote', left: bars.find(left), right: bars.length - 1, top: zone.top, bottom: zone.bottom })
  }
  return { start: first, plots, boxes, lines, labels, histograms, strips, areas }
}

/** What those ask for that have a study of their own. */
/** null: there is nothing to ask for yet. `news` tells when the last important release was. */
export const questions: Record<StudiedId, (symbol: string, timeframe: Timeframe, x: Own, rule: BarrierRule, news: number | null) => Study | null> = {
  delta: (symbol, timeframe) => ({ tool: 'cumulativeDelta', symbol, timeframe, count: 500 }),
  dots: (symbol, timeframe, x) => {
    const seconds = Number(inputsOf(x).seconds)
    return { tool: 'bubbles', symbol, timeframe, count: 300, ...(seconds > 0 && { seconds }) }
  },
  absorption: (symbol, timeframe) => ({ tool: 'absorption', symbol, timeframe }),
  sweeps: (symbol, timeframe) => ({ tool: 'sweeps', symbol, timeframe }),
  divergences: (symbol, timeframe) => ({ tool: 'divergences', symbol, timeframe }),
  barriers: (symbol, timeframe, _, rule) => ({ tool: 'tripleBarrier', symbol, timeframe, ...rule }),
  anchored: (symbol, timeframe, x, _, news) => {
    const { anchor: name, time } = inputsOf(x)
    const at = name === News ? news : name === Free ? Number(time) || null : null
    const anchor = anchors[String(name)] ?? (at !== null && { at: 'time' as const, time: at })
    return anchor ? { tool: 'anchoredVwap', symbol, timeframe, anchor } : null
  },
}

/** What one of them draws, from the last answer to its question. */
export function studiedContent(x: Own, { tool, result }: Studied, { bars, market }: Pick<Chart, 'bars' | 'market'>): StudyContent {
  const named = (value: number) => price(value, market.digits)
  const start = bars.length ? bars.time(0) : 0
  if (!result || bars.length === 0) return { start }
  const inputs = inputsOf(x)
  if (tool === 'divergences') return diverged((result as Divergences).divergences, inputs, bars)
  if (tool === 'tripleBarrier') return barriers((result as TripleBarrier).trades, inputs, bars)
  if (tool === 'anchoredVwap') return anchored(result as AnchoredVwap, inputs, bars)
  if (tool === 'cumulativeDelta') return delta(result as CumulativeDelta, bars)
  if (tool === 'bubbles') return dots(result as Bubbles, inputs, start)
  if (tool === 'absorption') return absorbed((result as Absorption).places.slice(0, Number(inputs.most)), inputs.labels === true, bars, named)
  if (tool === 'sweeps') return swept((result as Sweeps).sweeps.slice(0, Number(inputs.most)), inputs.labels === true, start, named, bars)
  return { start }
}

/** The average since a moment, with bands as wide as its deviation. */
function anchored(a: AnchoredVwap, inputs: ReturnType<typeof inputsOf>, bars: Chart['bars']): StudyContent {
  const line = (times: number) => {
    const values = new Array<number | null>(bars.length).fill(null)
    a.times.forEach((t, i) => {
      const at = bars.find(t)
      if (at >= 0) values[at] = a.vwap[i]! + times * a.deviation[i]!
    })
    return values
  }
  const plots = [{ ...plot('Anchored VWAP', line(0), ink.equal, 2), bridged: true }]
  const fills: NonNullable<StudyContent['fills']> = []
  for (const [n, on] of [[1, inputs.one], [2, inputs.two]] as const) {
    if (!on) continue
    const from = plots.length
    for (const side of [1, -1]) plots.push({ ...plot('', line(side * n), `${ink.equal}99`), legend: false, bridged: true, dash: n === 2 ? 'dashed' : 'solid' })
    fills.push({ from, to: from + 1, levels: false, color: `${ink.equal}14`, colors: null, gradient: null })
  }
  const free = inputs.anchor === Free && Number(inputs.time) > 0
  return { start: bars.time(0), plots, fills, ring: { time: free ? Number(inputs.time) : a.from, below: inputs.anchor !== 'Swing High', color: ink.equal } }
}

/** Dashed where it was guessed from candles. */
function delta({ bars: list, recordedSince }: CumulativeDelta, bars: Chart['bars']): StudyContent {
  const guessed = new Array<number | null>(bars.length).fill(null)
  const counted = [...guessed]
  let last: number | null = null
  for (const b of list) {
    const at = bars.find(b.time)
    if (at < 0) continue
    const sure = recordedSince !== null && b.time >= recordedSince
    // Several of them can lie in one candle, then the newest counts.
    ;(sure ? counted : guessed)[at] = b.cumulative
    // Both parts meet, except where a new day begins at nothing.
    if (sure && last !== null && counted[last] === null && Math.floor(bars.time(last) / 86_400_000) === Math.floor(b.time / 86_400_000)) counted[last] = guessed[last]!
    last = at
  }
  const part = (values: (number | null)[], title: string, dash: 'solid' | 'dashed'): LinePlot => ({ ...plot(title, values, theme.accent, 1.5), overlay: false, priceScale: true, dash })
  return {
    start: bars.time(0),
    note: { text: recordedSince === null ? '' : ownWords.since(recordedSince), badge: studyWords.near, hint: studyWords.reasons.tickRule },
    plots: [part(guessed, ownWords.estimated, 'dashed'), part(counted, '', 'solid')].filter((p) => (p.values as (number | null)[]).some((v) => v !== null))
      // Only the newest value has a place on the axis.
      .map((p, i, all) => ({ ...p, priceScale: i === all.length - 1 })),
    levels: [{ title: '', price: 0, color: `${theme.mark}66`, dash: 'dashed', width: 1, visible: true }],
  }
}

function dots({ bubbles }: Bubbles, inputs: ReturnType<typeof inputsOf>, start: number): StudyContent {
  let shown = bubbles.filter((b) => b.ticks >= Number(inputs.from))
  if (inputs.largest) shown = [...shown].sort((a, b) => b.ticks - a.ticks).slice(0, Math.ceil(shown.length / 10))
  return {
    start,
    // The large ones first, so that none covers a small one.
    dots: [...shown].sort((a, b) => b.size - a.size).map((b) => ({
      time: b.time, price: b.price, radius: ((4 + 15 * b.size) * Number(inputs.size)) / 100, text: inputs.numbers ? String(b.ticks) : '',
      color: inputs.split || b.up < 50 ? ink.down : ink.up, part: inputs.split ? { share: b.up / 100, color: ink.up } : null,
    })),
  }
}

function absorbed(places: Absorption['places'], names: boolean, bars: Chart['bars'], named: (value: number) => string): StudyContent {
  const shown = places.filter((p) => p.to > bars.time(0))
  return {
    start: bars.time(0),
    boxes: shown.map((p) => box({ left: p.from, right: p.to, top: p.high, bottom: p.low, background: `${ink.equal}1f`, border: ink.equal, borderWidth: 1.5 })),
    labels: names ? shown.map((p) => {
      const top = p.direction !== 'up'
      return label((p.from + p.to) / 2, top ? p.high : p.low, ownWords.held[p.direction ?? 'flat'](named(top ? p.high : p.low)), ink.equal, { style: top ? 'label_down' : 'label_up', color: ink.plate, size: 'small' })
    }) : [],
  }
}

/** Candles between two texts. */
const apart = 8

/** An arrow beyond the level, and the level itself up to there. */
function swept(list: Sweeps['sweeps'], names: boolean, start: number, named: (value: number) => string, bars: Chart['bars']): StudyContent {
  const shown = list.filter((e) => e.time >= start)
  // Texts of neighbours would cover each other. The newest keeps its own, the others still have arrow and line.
  const told: typeof shown = []
  for (const e of [...shown].sort((a, b) => b.time - a.time)) if (!told.some((o) => o.direction === e.direction && bars.find(o.time) - bars.find(e.time) < apart)) told.push(e)
  return {
    start,
    lines: shown.flatMap((e) => [
      line(Math.max(start, e.since), e.time, e.price, `${ink.strong}99`, { style: 'dashed' }),
      line(e.time, e.time, e.price, ink.strong, { y2: e.extreme, style: 'arrow_right', width: 2 }),
    ]),
    labels: names ? told.map((e) => label(e.time, e.extreme, ownWords.swept(e.direction === 'down', named(e.price)), ink.strong, { style: e.direction === 'down' ? 'label_down' : 'label_up', color: ink.plate, size: 'small' })) : [],
  }
}

/** The kinds that are to be seen, the newest pairs of highs or lows first. */
function pairsOf(all: Divergence[], inputs: ReturnType<typeof inputsOf>): Divergence[][] {
  const pairs = new Map<string, Divergence[]>()
  for (const d of all) {
    if (inputs[d.of] !== true) continue
    const key = `${d.direction} ${d.times.join(' ')}`
    pairs.set(key, [...(pairs.get(key) ?? []), d])
  }
  return [...pairs.values()].slice(0, Number(inputs.most))
}

function diverged(all: Divergence[], inputs: ReturnType<typeof inputsOf>, bars: Chart['bars']): StudyContent {
  const start = bars.time(0)
  const lines: Segment[] = []
  const labels: Label[] = []
  const apart = extent(bars) * 0.012
  // Beside the newest candles there is no room for a long name. There it lies to the left, clear of them.
  const last = bars.length > 24 ? bars.time(bars.length - 24) : Infinity
  for (const same of pairsOf(all, inputs)) {
    const { direction, times: [from, to], prices } = same[0]!
    if (from < start) continue
    const side = direction === 'down' ? 'down' : 'up'
    const color = side === 'down' ? ink.down : ink.up
    const [a, b] = prices.map((p) => p + (side === 'down' ? apart : -apart)) as [number, number]
    lines.push({ ...line(from, to, a, color, { width: 2.5 }), y2: b })
    // The usual one needs no name.
    const of = same.map((d) => ownWords.kinds[d.of]).join(', ')
    if (inputs.labels) labels.push(label(to, b, ownWords.diverges[side](same.length === 1 && same[0]!.of === 'delta' ? '' : ` (${of})`), color, { style: to < last ? 'label_left' : side === 'down' ? 'label_lower_right' : 'label_upper_right', align: 'left', color: ink.plate }))
  }
  return { start, lines, labels }
}

/** The same lines in the field of the cumulative delta. */
export function divergedDelta(x: Own, { divergences }: Divergences, bars: Chart['bars']): Pick<StudyContent, 'lines' | 'labels'> {
  const inputs = inputsOf(x)
  const shown = pairsOf(divergences, inputs).flatMap((same) => same.filter((d) => d.of === 'delta' && d.times[0] >= bars.time(0)))
  const colorOf = (d: Divergence) => (d.direction === 'down' ? ink.down : ink.up)
  return {
    lines: shown.map((d) => ({ ...line(d.times[0], d.times[1], d.values[0], colorOf(d), { width: 2.5, overlay: false }), y2: d.values[1] })),
    labels: inputs.labels ? shown.map((d) => label(d.times[1], d.values[1], ownWords.follows[d.direction === 'down' ? 'down' : 'up'], colorOf(d), { style: 'label_left', align: 'left', color: ink.plate, overlay: false })) : [],
  }
}

function barriers(trades: SetupTrade[], inputs: ReturnType<typeof inputsOf>, bars: Chart['bars']): StudyContent {
  const start = bars.time(0)
  const content = { start, boxes: [] as Box[], lines: [] as Segment[], labels: [] as Label[], dots: [] as NonNullable<StudyContent['dots']> }
  let left = Number(inputs.most)
  let before = Infinity
  for (const t of trades) {
    if (left === 0 || t.time < start) break
    // Its last candle, and not the one after it.
    const step = bars.length > 1 ? bars.time(1) - bars.time(0) : 0
    const until = t.until - step
    if (inputs.apart && until >= before) continue
    before = t.time
    left--
    const kind = t.barrier ?? 'runs'
    const color = { profit: ink.up, stop: ink.down, unclear: ink.down, time: ink.equal, runs: ink.level }[kind]
    const top = Math.max(t.target, t.stop)
    content.boxes.push(box({ left: t.time, right: t.decided ?? bars.time(bars.length - 1), top, bottom: Math.min(t.target, t.stop), background: `${color}21` }))
    content.lines.push(
      line(t.time, until, t.target, ink.up, { width: 1.5 }), line(t.time, until, t.stop, ink.down, { width: 1.5 }),
      { ...line(until, until, t.target, ink.equal, { style: 'dashed', width: 1.5 }), y2: t.stop },
    )
    content.dots.push({ time: t.time, price: t.entry, radius: 4, color: ink.strong, part: null, text: '', solid: true })
    if (inputs.labels) content.labels.push(label(t.time, top, ownWords.outcomes[kind], color, { style: 'label_lower_left', align: 'left', color: ink.plate }))
  }
  return content
}

/** Several contents as one. They all begin at the same candle. */
export function together(all: StudyContent[]): StudyContent {
  const of = <K extends 'plots' | 'boxes' | 'lines' | 'labels' | 'histograms' | 'dots' | 'strips' | 'areas'>(key: K) => all.flatMap((c) => (c[key] ?? []) as unknown[]) as unknown as NonNullable<StudyContent[K]>
  let before = 0
  const fills = all.flatMap((c) => {
    const moved = (c.fills ?? []).map((f) => ({ ...f, from: f.from + before, to: f.to + before }))
    before += c.plots?.length ?? 0
    return moved
  })
  return { start: all[0]?.start ?? 0, fills, plots: of('plots'), boxes: of('boxes'), lines: of('lines'), labels: of('labels'), histograms: of('histograms'), dots: of('dots'), strips: of('strips'), areas: of('areas'), ring: all.find((c) => c.ring)?.ring, heat: all.find((c) => c.heat)?.heat }
}

const heatAlpha = ['4d', '8c', 'b3', 'cc', 'd9']
/** The market depth over time. Without a history it only says why there is none. */
export function heatContent(x: Own, history: History | null, state: Known, chart: Pick<Chart, 'bars' | 'market'>, rule?: WallRule): StudyContent {
  const { digits, timeframe } = chart.market
  const start = chart.bars.length > 0 ? chart.bars.time(0) : 0
  const map = history && heatmapIn(history, stepOf(null, digits), rule, filterOf(inputsOf(x)))
  if (!map) return { start, heat: { state, cells: [], since: null, hatched: false, names: [], note: () => (state === 'live' ? depthWords.begins : depthWords.states[state]).says } }
  const tones = [theme.heat1, theme.heat2, theme.heat3, theme.heat4, theme.heat5].map((c, i) => c + heatAlpha[i]!)
  const walls = inputsOf(x).walls === true
  return {
    start,
    heat: {
      state,
      since: map.since,
      // An hour is no wider than a few candles there, so nearly all would be hatched.
      hatched: frameOf(timeframe) <= 15 * 60_000,
      // What was recorded stays, but nobody should take it for the book of now.
      note: state === 'live' ? (map.full ? depthWords.lastHour : depthWords.since) : () => depthWords.states[state].says,
      cells: map.cells.map((c) => ({ from: c.from, to: c.to, top: (c.row + 0.5) * map.step, bottom: (c.row - 0.5) * map.step, color: c.wall && walls ? `${theme.heatWall}f2` : tones[toneOf(c.size, map.strong, tones.length)]! })),
      // Whether a wall still stands is known only while the book comes.
      names: walls && state === 'live' ? wallsIn(history, rule).filter((v) => v.stands).map((v) => ({ price: v.price, at: map.until, text: depthWords.walls.name(price(v.price, digits)), color: theme.warn })) : [],
    },
  }
}

/** The two that show the book below the candles. Every candle has the average over its time. */
export function bookPane(x: Own, history: History | null, state: Known, bars: Chart['bars']): StudyContent {
  const start = bars.length > 0 ? bars.time(0) : 0
  const heat = (since: number | null) => ({ state, cells: [], since, hatched: false, names: null, note: () => '' })
  if (bars.length === 0 || !history) return { start, heat: heat(null) }
  const inputs = inputsOf(x)
  const line = (title: string, of: (m: DepthMoment) => number | null, color: string) => pane(title, perBar(history.moments, history.until, bars, of), color, { priceScale: true })
  const since = history.moments.find((m) => m.known)?.time
  const content = { start, heat: heat(since === undefined ? null : Math.max(since, history.until - longest)) }
  if (x.id === 'imbalance') {
    const steps = Number(inputs.steps)
    // A broker with five steps should not read of ten.
    const last = history.moments.findLast((m) => m.known)
    const there = Math.min(steps, Math.max(last?.bids.length ?? steps, last?.asks.length ?? steps))
    return {
      ...content, plots: [line(depthWords.imbalance.share, (m) => buyers(m, steps), theme.accent)],
      levels: [{ title: '', price: 50, color: theme.crosshair, dash: 'dashed', width: 1, visible: true }],
      remarks: [{ text: depthWords.imbalance.share, color: theme.accent, names: true }, { text: depthWords.imbalance.perSide(there), color: null }],
    }
  }
  const [from, to] = [Number(inputs.from), Number(inputs.to)]
  return {
    ...content,
    plots: [line(depthWords.tracker.buy, (m) => sumOf(m.bids, from, to), theme.up), line(depthWords.tracker.sell, (m) => sumOf(m.asks, from, to), theme.down)],
    remarks: [{ text: depthWords.tracker.buy, color: theme.up, names: true }, { text: depthWords.tracker.sell, color: theme.down, names: true }, { text: rangeText(from, to), color: null, opens: depthWords.tracker.hint }],
  }
}
