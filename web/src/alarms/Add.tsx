import { type FormEvent, useEffect, useState } from 'react'
import type { SymbolInfo } from '../api'
import type { Timeframe } from '../core/feed'
import { timeframes } from '../feed'
import { price } from '../format'
import { Icon } from '../icons'
import type { Ways } from '../notify/settings'
import { w as notifyWords } from '../notify/words'
import { live } from '../live'
import { type PineStore, usePine } from '../pine'
import { isStrategy, library } from '../pine/library'
import type { Value } from '../pine/protocol'
import { t } from '../strings'
import { parse } from '../trading/numbers'
import { zoneName } from '../analysis/Sessions'
import { clockText } from '../analysis/windows'
import { allow, look, windowsFor } from '.'
import type { Probe } from './script'
import { SpreadPast } from './SpreadPast'
import { type Alarms, closing, type Crossing, crossings, type DepthSide, depthSides, frameOf, limits, longestNote, type NewAlarm, type newsImpacts, type Often, type SessionName, sessionNames } from './store'
import { w, windowName } from './words'

const groups = {
  market: ['price', 'zones', 'indicator', 'setup'], structure: ['sweep', 'break', 'killzone', 'session'], flow: ['spread', 'trades', 'divergence', 'imbalance'], rest: ['news', 'rule'],
} as const
type Kind = (typeof groups)[keyof typeof groups][number]
/** Those that look at one timeframe. */
const framed: readonly Kind[] = ['zones', 'indicator', 'setup', 'sweep', 'break', 'divergence']
const told = ['sound', 'voice', 'phone'] as const

interface Props { alarms: Alarms; pine: PineStore; ways: Ways; chart: string; info: SymbolInfo | undefined; timeframe: Timeframe; onDone: () => void }

const numberIn = (text: string, [least, most]: readonly [number, number]) => {
  const x = text.trim() === '' ? NaN : Number(text.trim().replace(',', '.'))
  return x >= least && x <= most ? x : null
}

/** The form for a new alarm. Those on drawings begin at the drawing. */
export function Add({ alarms, pine, ways, chart, info, timeframe, onDone }: Props) {
  const [kind, setKind] = useState<Kind>('price')
  const [text, setText] = useState(() => {
    const bid = info && live.quote(info.name).value?.bid
    return bid ? price(bid, info.digits) : ''
  })
  const [frame, setFrame] = useState(timeframe)
  const [indicator, setIndicator] = useState<Indicator | null>(null)
  const [what, setWhat] = useState<'choch' | 'bos'>('choch')
  const [way, setWay] = useState<'' | 'up' | 'down'>('')
  const [session, setSession] = useState<SessionName>('london')
  const [opening, setOpening] = useState('london')
  const [times, setTimes] = useState('3')
  const [seconds, setSeconds] = useState('5')
  const [ticks, setTicks] = useState('50')
  const [minutes, setMinutes] = useState(15)
  const [impact, setImpact] = useState<(typeof newsImpacts)[number]>('high')
  const [percent, setPercent] = useState('80')
  const [side, setSide] = useState<DepthSide>('both')
  const [share, setShare] = useState('70')
  const [held, setHeld] = useState('10')
  const [note, setNote] = useState('')
  const [by, setBy] = useState(ways)
  const [often, setOften] = useState<Often | 'every'>('every')
  if (!info) return <p className="hint add">{t.trade.chooseSymbol}</p>
  const { name: symbol, digits } = info
  const at = parse(text, digits)
  const [timesNow, secondsNow, ticksNow, percentNow] = [numberIn(times, limits.times), numberIn(seconds || '0', limits.seconds), numberIn(ticks, limits.ticks), numberIn(percent, limits.used)]
  const [shareNow, heldNow] = [numberIn(share, limits.percent), numberIn(held || '0', limits.seconds)]
  const { spans, zone } = windowsFor(symbol)
  const span = spans.find((s) => s.name === opening) ?? spans[0]
  const wanted = (): NewAlarm | null => {
    const own = way ? { way } : {}
    switch (kind) {
      case 'price': return at ? { kind, symbol, digits, price: at, rises: null } : null
      case 'setup': return { kind, symbol, timeframe: frame }
      case 'zones': return { kind, symbol, digits, timeframe: frame }
      case 'indicator': return indicator && { kind, symbol, digits, timeframe: frame, ...indicator }
      case 'sweep': return { kind: 'structure', symbol, timeframe: frame, what: 'sweep', ...own }
      case 'break': return { kind: 'structure', symbol, timeframe: frame, what, ...own }
      case 'session': return { kind, symbol, session }
      case 'killzone': return { kind, symbol, window: span?.name ?? 'london' }
      case 'spread': return timesNow !== null && secondsNow !== null ? { kind, symbol, times: timesNow, ...(secondsNow > 0 && { seconds: secondsNow }) } : null
      case 'trades': return ticksNow !== null ? { kind, symbol, ticks: Math.round(ticksNow) } : null
      case 'divergence': return { kind, symbol, timeframe: frame }
      case 'news': return { kind, symbol, minutes, impact }
      case 'rule': return percentNow !== null ? { kind, symbol, percent: percentNow } : null
      case 'imbalance': return shareNow !== null && heldNow !== null ? { kind, symbol, side, percent: shareNow, ...(heldNow > 0 && { seconds: heldNow }) } : null
    }
  }
  const alarm = wanted()
  const room = alarms.room(symbol, alarm ? frameOf(alarm) : framed.includes(kind) ? frame : undefined)
  const add = (e: FormEvent) => {
    e.preventDefault()
    if (!alarm) return
    allow()
    const own = Object.fromEntries(told.filter((x) => by[x] !== ways[x]).map((x) => [x, by[x]]))
    const extras = {
      ...(note.trim() && { note: note.trim().slice(0, longestNote) }),
      ...(Object.keys(own).length > 0 && { by: own }), ...(kind !== 'price' && often !== 'every' && { often }),
    }
    if (alarms.add({ ...alarm, ...extras })) onDone()
  }
  const choice = <T extends string>(label: string, value: T, set: (x: T) => void, all: readonly (readonly [T, string])[]) => (
    <label><span>{label}</span><select value={value} onChange={(e) => set(e.target.value as T)}>{all.map(([v, name]) => <option key={v} value={v}>{name}</option>)}</select></label>
  )
  const amount = (label: string, value: string, set: (x: string) => void, unit: string, wrong: boolean, before = '') => (
    <label><span>{label}</span><span className="unit"><input inputMode="decimal" value={value + before} aria-invalid={wrong} onChange={(e) => set(e.target.value.replace('×', ''))} onFocus={(e) => e.target.select()} /><i>{unit}</i></span></label>
  )
  const inFrame = choice(w.timeframe, frame, setFrame, timeframes.map((x) => [x.name, x.label] as const))
  const inWay = choice(w.direction, way, setWay, [['', w.anyWay], ['up', w.ways.up], ['down', w.ways.down]])
  return (
    <form className="new" onSubmit={add} onKeyDown={(e) => e.key === 'Escape' && onDone()}>
      <section>
        <header><h2>{w.newFor(symbol)}</h2><button type="button" className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onDone}><Icon name="x" size={15} /></button></header>
        {(Object.keys(groups) as (keyof typeof groups)[]).map((g) => (
          <div key={g} role="group" aria-label={w.groups[g]}>
            <h3>{w.groups[g]}</h3>
            <div className="kinds">
              {groups[g].map((k) => (
                <button type="button" key={k} aria-pressed={kind === k} onClick={() => setKind(k)}>
                  {w.chips[k]}
                </button>
              ))}
            </div>
          </div>
        ))}
      </section>
      <section>
        {kind === 'price' && <label><span>{t.alarms.at(symbol)}</span><input autoFocus inputMode="decimal" value={text} aria-invalid={text !== '' && !at} onChange={(e) => setText(e.target.value)} onFocus={(e) => e.target.select()} /></label>}
        {kind === 'setup' && choice(t.alarms.setupIn(symbol), frame, setFrame, timeframes.map((x) => [x.name, x.label] as const))}
        {kind === 'zones' && choice(w.zonesIn(symbol), frame, setFrame, timeframes.map((x) => [x.name, x.label] as const))}
        {(kind === 'indicator' || kind === 'divergence') && inFrame}
        {kind === 'indicator' && <IndicatorFields pine={pine} chart={chart} symbol={symbol} digits={digits} timeframe={frame} onChange={setIndicator} />}
        {kind === 'divergence' && <p className="hint">{w.divergenceHint}</p>}
        {kind === 'break' && choice(w.what, what, setWhat, [['choch', w.structures.choch], ['bos', w.structures.bos]])}
        {(kind === 'sweep' || kind === 'break') && <div className="pair">{inFrame}{inWay}</div>}
        {kind === 'session' && choice(w.session, session, setSession, sessionNames.map((s) => [s, w.sessions[s]] as const))}
        {kind === 'killzone' && span && (
          <>
            {choice(w.killzone, span.name, setOpening, spans.map((s) => [s.name, windowName(s.name)] as const))}
            <p className="hint">{w.killzoneHint(clockText(span.from), clockText(span.to), zoneName(zone))}</p>
          </>
        )}
        {kind === 'spread' && (
          <>
            <div className="pair">{amount(w.spreadOver, times, setTimes, w.usual, timesNow === null, '×')}{amount(w.atLeast, seconds, setSeconds, w.seconds, secondsNow === null)}</div>
            <SpreadPast symbol={symbol} times={timesNow} />
          </>
        )}
        {kind === 'trades' && <>{amount(w.ticksFrom, ticks, setTicks, w.ticks, ticksNow === null)}<p className="hint">{w.tradesHint}</p></>}
        {kind === 'news' && (
          <div className="pair">
            {choice(w.minutesBefore, String(minutes), (x) => setMinutes(Number(x)), [5, 15, 30, 60].map((m) => [String(m), w.minutes(m)] as const))}
            {choice(w.impact, impact, setImpact, [['high', w.impacts.high], ['medium', w.impacts.medium]])}
          </div>
        )}
        {kind === 'imbalance' && <>{choice(w.whichSide, side, setSide, depthSides.map((s) => [s, w.sidesOf[s]] as const))}<div className="pair">{amount(w.sideFrom, share, setShare, '%', shareNow === null)}{amount(w.atLeast, held, setHeld, w.seconds, heldNow === null)}</div><p className="hint">{w.imbalanceHint}</p></>}
        {kind === 'rule' && amount(w.ruleFrom, percent, setPercent, '%', percentNow === null)}
      </section>
      <section>
        <label><span>{w.noteLabel}</span><textarea rows={2} maxLength={longestNote} placeholder={w.noteHint} value={note} onChange={(e) => setNote(e.target.value)} /></label>
        <div role="group" aria-label={w.tellWith}>
          <span className="name">{w.tellWith}</span>
          <TellWith value={by} onChange={setBy} />
        </div>
        <div role="group" aria-label={w.howOften}>
          <span className="name">{w.howOften}</span>
          <div className="segments">
            {(['once', 'every', 'candle'] as const).map((o) => <button type="button" key={o} disabled={kind === 'price' && o !== 'once'} aria-pressed={(kind === 'price' ? 'once' : often) === o} onClick={() => setOften(o)}>{w.often[o]}</button>)}
          </div>
        </div>
        {!room && <p className="hint warn">{t.alarms.full}</p>}
        <button className="primary" disabled={!room || !alarm}>{t.alarms.create}</button>
      </section>
    </form>
  )
}

/** The ways of one alarm. */
export function TellWith({ value, onChange }: { value: Ways; onChange: (by: Ways) => void }) {
  return (
    <div className="tell">
      {told.map((x) => <label key={x}><input type="checkbox" checked={value[x]} onChange={(e) => onChange({ ...value, [x]: e.target.checked })} />{notifyWords.ways[x]}</label>)}
    </div>
  )
}

interface Indicator { script: string; name: string; inputs: Record<string, Value>; plot: string; when: Crossing; than: number | string }
interface FieldsProps { pine: PineStore; chart: string; symbol: string; digits: number; timeframe: Timeframe; onChange: (indicator: Indicator | null) => void }

const byNumber = '$number'

function IndicatorFields({ pine, chart, symbol, digits, timeframe, onChange }: FieldsProps) {
  const { active, scripts } = usePine(pine)
  const usable = (id: string) => { const s = pine.find(id); return s !== undefined && !isStrategy(s.source) }
  const shown = active.filter((a) => a.chart === chart && usable(a.script))
  const all = [...library, ...scripts].filter((s) => usable(s.id))
  // Those of the chart by the id they have there, with the inputs of the user.
  const [chosen, setChosen] = useState(() => shown[0]?.id ?? 'builtin:rsi')
  const own = shown.find((a) => a.id === chosen)
  const script = pine.find(own?.script ?? chosen)
  const inputs = own?.inputs ?? {}
  const [found, setFound] = useState<Probe | string | null>(null)
  const [plot, setPlot] = useState('')
  const [when, setWhen] = useState<Crossing>('above')
  const [than, setThan] = useState(byNumber)
  const [text, setText] = useState('')

  const key = JSON.stringify([script?.id, inputs])
  useEffect(() => {
    setFound(null)
    if (!script) return
    const stop = new AbortController()
    look(pine, { symbol, timeframe, digits, source: script.source, inputs }, stop.signal).then(
      (probe) => {
        if (stop.signal.aborted) return
        setFound(probe)
        setPlot((before) => (probe.lines.includes(before) ? before : (probe.lines[0] ?? '')))
        setThan((before) => (before === byNumber || before === closing || probe.lines.includes(before) ? before : byNumber))
      },
      (err: Error) => stop.signal.aborted || setFound(err.message),
    )
    return () => stop.abort()
  }, [pine, key, script?.source, symbol, timeframe, digits])

  const value = text.trim() === '' ? NaN : Number(text.trim().replace(',', '.'))
  const ready = script && found && typeof found !== 'string' && plot !== '' && plot !== than && (than !== byNumber || Number.isFinite(value))
  const result = ready ? JSON.stringify({ script: script.id, name: script.name, inputs, plot, when, than: than === byNumber ? value : than } satisfies Indicator) : null
  useEffect(() => onChange(result === null ? null : (JSON.parse(result) as Indicator)), [result])

  const lines = found && typeof found !== 'string' ? found.lines : []
  const option = (name: string) => <option key={name} value={name}>{name}</option>
  return (
    <>
      <label><span>{w.script}</span>
        <select value={chosen} onChange={(e) => setChosen(e.target.value)}>
          {shown.length > 0 && <optgroup label={w.onChart}>{shown.map((a) => <option key={a.id} value={a.id}>{[pine.nameOf(a), ...Object.values(a.inputs)].join(' ')}</option>)}</optgroup>}
          <optgroup label={w.others}>{all.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}</optgroup>
        </select>
      </label>
      {found === null && <p className="hint">{w.computing}</p>}
      {typeof found === 'string' && <p className="hint warn" role="alert">{found}</p>}
      {found && typeof found !== 'string' && lines.length === 0 && <p className="hint warn">{w.noLines}</p>}
      {lines.length > 0 && (
        <>
          <div className="pair">
            <label><span>{w.whichLine}</span><select value={plot} onChange={(e) => setPlot(e.target.value)}>{lines.map(option)}</select></label>
            <label><span>{w.when}</span><select value={when} onChange={(e) => setWhen(e.target.value as Crossing)}>{crossings.map((c) => <option key={c} value={c}>{w.crossings[c]}</option>)}</select></label>
          </div>
          <div className="pair">
            <label><span>{w.than}</span>
              <select value={than} onChange={(e) => setThan(e.target.value)}>
                <option value={byNumber}>{w.aNumber}</option>
                <option value={closing}>{w.close}</option>
                {lines.filter((l) => l !== plot).map(option)}
              </select>
            </label>
            {than === byNumber && <label><span>{w.number}</span><input inputMode="decimal" value={text} aria-invalid={text !== '' && !Number.isFinite(value)} onChange={(e) => setText(e.target.value)} /></label>}
          </div>
          <p className="hint">{w.onClose}</p>
        </>
      )}
    </>
  )
}
