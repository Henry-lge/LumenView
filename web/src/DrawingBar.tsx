import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import { isLine, isNote, isZone } from './alarms/shape'
import { w } from './alarms/texts'
import { useAway } from './away'
import type { Dash } from './chart/api'
import { visible } from './chart/view'
import { colors, type Drawing, hasText, type Kind } from './chart/drawings'
import type { Tools } from './chart/tools'
import { price } from './format'
import { Icon } from './icons'
import { isByAi } from './remote/commands'
import { t } from './strings'

const icon = (paths: ReactNode) => (
  <svg viewBox="0 0 20 20" width="20" height="20" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{paths}</svg>
)
const dot = (x: number, y: number) => <circle cx={x} cy={y} r="1.7" />

const icons: Record<Kind, ReactNode> = {
  trend: icon(<>{dot(4, 15)}{dot(16, 5)}<path d="M5.4 13.8 14.6 6.2" /></>),
  ray: icon(<>{dot(4, 15)}{dot(10, 10)}<path d="M5.3 13.9 8.7 11.1M11.3 8.9 18 3.3" /></>),
  extended: icon(<>{dot(7, 12.5)}{dot(13, 7.5)}<path d="M2 16.7 5.7 13.6M8.3 11.4 11.7 8.6M14.3 6.4 18 3.3" /></>),
  arrow: icon(<path d="M4 16 16 4M9 4h7v7" />),
  horizontal: icon(<>{dot(10, 10)}<path d="M2 10h6M12 10h6" /></>),
  vertical: icon(<>{dot(10, 10)}<path d="M10 2v6M10 12v6" /></>),
  channel: icon(<path d="M2 12 14 3M6 17 18 8" />),
  rectangle: icon(<><path d="M4 5h12v10H4z" /></>),
  fibonacci: icon(<path d="M3 4h14M3 8h14M3 11h14M3 16h14" />),
  position: icon(<><path d="M4 3h12v8H4zM4 11h12v6H4z" /><path d="M10 9V5.5M8.5 7 10 5.5 11.5 7" /></>),
  horizontalRay: icon(<>{dot(5, 10)}<path d="M7 10h11" /></>),
  pitchfork: icon(<path d="M2 17 8 11M5 8l6 6M5 8l8-6M8 11l9-7M11 14l7-6" />),
  fibExtension: icon(<><path d="M3 4h14M3 9h14M3 16h14" /><path d="M4 16 9 9l2 4 5-9" strokeDasharray="2 2" /></>),
  gannFan: icon(<path d="M3 17 17 14M3 17 17 8M3 17 14 4M3 17 7 3" />),
  gannBox: icon(<path d="M3 3h14v14H3zM3 10h14M10 3v14M3 17 17 3" />),
  elliottImpulse: icon(<path d="M2 17 6 9l2 4 5-10 2 5 3-6" />),
  elliottCorrection: icon(<path d="M3 4l5 9 4-6 5 10" />),
  headShoulders: icon(<><path d="M1.5 16 5 9l2.5 4L10 4l2.5 9L15 9l3.5 7" /><path d="M2 13h16" strokeDasharray="1.5 2" /></>),
  abcd: icon(<path d="M3 16 7 6l5 6 5-9" />),
  xabcd: icon(<path d="M3 16V5l7 6 0 0 7-7v12l-7-5z" />),
  ellipse: icon(<ellipse cx="10" cy="10" rx="8" ry="5.5" />),
  triangle: icon(<path d="M10 4 17.5 16h-15z" />),
  path: icon(<>{dot(3.5, 15)}{dot(8, 6)}{dot(12.5, 12)}{dot(16.5, 4)}<path d="m4.3 13.4 3-5.8M9.1 7.4l2.4 3.2M13.2 10.4l2.5-4.7" /></>),
  brush: icon(<path d="M3 14c2-6 4-8 5.5-7s-2 6 0 7 3.5-6 5.5-6 1 4 3 3.5" />),
  callout: icon(<path d="M3 4h14v9H9l-4 4v-4H3z" />),
  text: icon(<path d="M4 5V4h12v1M10 4v12M8 16h4" />),
  ruler: icon(<path d="M2.5 13.5 13.5 2.5l4 4-11 11zM6 10l1.5 1.5M8.5 7.5 11 10M11 5l1.5 1.5" />),
}

const other = {
  pointer: icon(<path d="M5 3l10 7-4.5 1L8 16z" />),
  magnet: icon(<path d="M5 3v7a5 5 0 0 0 10 0V3h-3v7a2 2 0 0 1-4 0V3zM5 6h3M12 6h3" />),
  stay: icon(<><path d="M3 17l1-4 9-9 3 3-9 9z" /><path d="M13 17h4" /></>),
  remove: icon(<path d="M4 6h12M8 6V4h4v2M5.5 6l.7 11h7.6l.7-11" />),
}

function useTools(tools: Tools) {
  useSyncExternalStore(tools.subscribe, tools.snapshot)
  useSyncExternalStore(tools.store.subscribe, tools.store.snapshot)
}

/** Each group is one button, that of the tool used last. */
const groups: { name: keyof typeof t.draw.groups; kinds: Kind[] }[] = [
  { name: 'lines', kinds: ['trend', 'ray', 'extended', 'arrow', 'horizontal', 'horizontalRay', 'vertical', 'channel', 'pitchfork'] },
  { name: 'levels', kinds: ['fibonacci', 'fibExtension', 'gannFan', 'gannBox'] },
  { name: 'patterns', kinds: ['elliottImpulse', 'elliottCorrection', 'headShoulders', 'abcd', 'xabcd'] },
  { name: 'shapes', kinds: ['rectangle', 'ellipse', 'triangle', 'path', 'brush'] },
  { name: 'texts', kinds: ['text', 'callout'] },
]

/** Opens beside its button. The bar itself scrolls, so the menu cannot be a part of its flow. */
function Flyout({ label, className = '', button, children }: { label: string; className?: string; button: (open: () => void, isOpen: boolean) => ReactNode; children: (close: () => void) => ReactNode }) {
  const [at, setAt] = useState<number | null>(null)
  const close = () => setAt(null)
  const box = useAway(at !== null, close)
  const menu = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (at === null) return
    // Low buttons have no room below them.
    const { height } = menu.current!.getBoundingClientRect()
    menu.current!.style.top = `${Math.max(8, Math.min(at, innerHeight - height - 8))}px`
  })
  return (
    <div className="tool-group" ref={box}>
      {button(() => setAt(at === null ? box.current!.getBoundingClientRect().top : null), at !== null)}
      {at !== null && <div className={`flyout ${className}`} role="group" aria-label={label} ref={menu} style={{ top: at }}>{children(close)}</div>}
    </div>
  )
}

/** The tools along the left edge. */
export function DrawingBar({ tools, symbol }: { tools: Tools; symbol: string }) {
  useTools(tools)
  const [used, setUsed] = useState<Record<string, Kind>>({})
  const button = (label: string, image: ReactNode, run: () => void, more: { pressed?: boolean; disabled?: boolean } = {}) => (
    <button type="button" key={label} title={label} aria-label={label} aria-pressed={more.pressed} disabled={more.disabled} onClick={run}>{image}</button>
  )
  const { store } = tools
  const take = (kind: Kind) => tools.set({ kind: tools.kind === kind ? null : kind, selected: null })
  const tool = (kind: Kind) => button(t.draw.kinds[kind], icons[kind], () => take(kind), { pressed: tools.kind === kind })
  return (
    <div className="drawing-bar" role="toolbar" aria-orientation="vertical" aria-label={t.draw.tools}>
      {button(t.draw.pointer, other.pointer, () => tools.set({ kind: null }), { pressed: tools.kind === null })}
      {groups.map(({ name, kinds }) => {
        const shown = kinds.find((k) => k === tools.kind) ?? used[name] ?? kinds[0]!
        return (
          <Flyout
            key={name} label={t.draw.groups[name]}
            button={(open, isOpen) => (
              <>
                {tool(shown)}
                <button type="button" className="more" title={t.draw.more(t.draw.groups[name])} aria-label={t.draw.more(t.draw.groups[name])} aria-expanded={isOpen} onClick={open} />
              </>
            )}
          >
            {(close) => (
              <>
                <h2>{t.draw.groups[name]}</h2>
                {kinds.map((kind) => (
                  <button
                    type="button" key={kind} aria-pressed={tools.kind === kind}
                    onClick={() => { setUsed({ ...used, [name]: kind }); tools.set({ kind, selected: null }); close() }}
                  >{icons[kind]}{t.draw.kinds[kind]}</button>
                ))}
              </>
            )}
          </Flyout>
        )
      })}
      {tool('position')}
      {tool('ruler')}
      <hr />
      {button(t.draw.magnet, other.magnet, () => tools.set({ magnet: !tools.magnet }), { pressed: tools.magnet })}
      {button(t.draw.stay, other.stay, () => tools.set({ stay: !tools.stay }), { pressed: tools.stay })}
      {button(tools.frozen ? t.draw.unfreeze : t.draw.freeze, <Icon name={tools.frozen ? 'lock' : 'lock-open'} size={18} />, () => tools.set({ frozen: !tools.frozen }), { pressed: tools.frozen })}
      {button(tools.hidden ? t.draw.showAll : t.draw.hideAll, <Icon name={tools.hidden ? 'eye-off' : 'eye'} size={18} />, () => tools.set({ hidden: !tools.hidden, selected: null, kind: null }), { pressed: tools.hidden })}
      <hr />
      <Flyout
        label={t.draw.list} className="objects"
        button={(open, isOpen) => <button type="button" title={t.draw.list} aria-label={t.draw.list} aria-expanded={isOpen} onClick={open}><Icon name="layers" size={18} /></button>}
      >
        {() => <Objects tools={tools} symbol={symbol} />}
      </Flyout>
      {button(t.draw.clear(symbol), other.remove, () => store.clear(symbol), { disabled: store.of(symbol).length === 0 })}
    </div>
  )
}

/** All drawings of a symbol, the topmost first. */
function Objects({ tools, symbol }: { tools: Tools; symbol: string }) {
  const { store, selected } = tools
  const list = [...store.of(symbol)].reverse()
  const what = (d: Drawing) => (hasText(d.kind) ? d.text : price(d.points[0]!.price, Math.min(5, String(d.points[0]!.price).split('.')[1]?.length ?? 0)))
  return (
    <>
      <h2>{t.draw.listOf(symbol)}</h2>
      {list.length === 0 && <p>{t.draw.none}</p>}
      <ul>
        {list.map((d) => (
          <li key={d.id} className={`${d.hidden ? 'off' : ''} ${selected?.id === d.id ? 'selected' : ''}`}>
            <button type="button" className="name" onClick={() => tools.set({ selected: { symbol, id: d.id }, kind: null })}>
              <span style={{ color: visible(d.color) }}>{icons[d.kind]}</span><span>{t.draw.kinds[d.kind]}</span><small>{what(d)}</small>
            </button>
            {isByAi(d) && <em className="tag">{t.ai.drawn}</em>}
            <button type="button" title={d.hidden ? t.draw.show : t.draw.hide} aria-label={d.hidden ? t.draw.show : t.draw.hide} onClick={() => store.change(symbol, d.id, { hidden: !d.hidden })}><Icon name={d.hidden ? 'eye-off' : 'eye'} size={15} /></button>
            <button type="button" title={d.locked ? t.draw.unlock : t.draw.lock} aria-label={d.locked ? t.draw.unlock : t.draw.lock} onClick={() => store.change(symbol, d.id, { locked: !d.locked })}><Icon name={d.locked ? 'lock' : 'lock-open'} size={15} /></button>
            <button
              type="button" title={t.draw.remove} aria-label={t.draw.remove}
              onClick={() => { store.remove(symbol, d.id); if (selected?.id === d.id) tools.set({ selected: null }) }}
            ><Icon name="trash-2" size={15} /></button>
          </li>
        ))}
      </ul>
    </>
  )
}

const dashes: Dash[] = ['solid', 'dashed', 'dotted']

/** Settings of the selected drawing. */
export function DrawingSettings({ tools, onAlarm }: { tools: Tools; onAlarm: ((symbol: string, drawing: Drawing) => void) | null }) {
  useTools(tools)
  const { selected, store } = tools
  const d = selected && store.of(selected.symbol).find((x) => x.id === selected.id)
  if (!selected || !d) return null
  const { symbol } = selected
  const alarm = d.kind === 'horizontal' ? t.alarms.onLine : isLine(d.kind) ? w.onLine : isZone(d.kind) ? w.onZone : isNote(d.kind) ? w.onNote : null
  return (
    <div className="drawing-settings" role="toolbar" aria-label={t.draw.kinds[d.kind]}>
      {isByAi(d) && <em className="tag">{t.ai.drawn}</em>}
      {hasText(d.kind) && <TextField key={d.id} d={d} onChange={(text) => store.change(symbol, d.id, { text })} />}
      <span className="swatches">
        {colors.map((color, i) => (
          <button type="button" key={color} style={{ background: visible(color) }} aria-label={t.draw.color(i + 1)} aria-pressed={d.color === color} onClick={() => tools.restyle(symbol, d, { color })} />
        ))}
      </span>
      <hr />
      <select aria-label={hasText(d.kind) ? t.draw.size : t.draw.width} value={d.width} onChange={(e) => tools.restyle(symbol, d, { width: Number(e.target.value) })}>
        {[1, 2, 3, 4, 6].map((w) => <option key={w} value={w}>{hasText(d.kind) ? 10 + w * 2 : w} px</option>)}
      </select>
      {!hasText(d.kind) && (
        <select aria-label={t.draw.dash} value={d.dash} onChange={(e) => tools.restyle(symbol, d, { dash: e.target.value as Dash })}>
          {dashes.map((x) => <option key={x} value={x}>{t.draw.dashes[x]}</option>)}
        </select>
      )}
      <hr />
      {alarm && onAlarm && <button type="button" title={alarm} aria-label={alarm} onClick={() => onAlarm(symbol, d)}><Icon name="bell" /></button>}
      <button type="button" title={d.locked ? t.draw.unlock : t.draw.lock} aria-label={d.locked ? t.draw.unlock : t.draw.lock} onClick={() => store.change(symbol, d.id, { locked: !d.locked })}>
        <Icon name={d.locked ? 'lock' : 'lock-open'} />
      </button>
      <button
        type="button" title={t.draw.remove} aria-label={t.draw.remove}
        onClick={() => {
          store.remove(symbol, d.id)
          tools.set({ selected: null })
        }}
      >
        <Icon name="trash-2" />
      </button>
    </div>
  )
}

function TextField({ d, onChange }: { d: Drawing; onChange: (text: string) => void }) {
  const field = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (d.text === t.chart.textDefault) field.current?.select()
  }, [])
  const done = () => {
    const text = field.current!.value.trim()
    if (text && text !== d.text) onChange(text)
  }
  return <input ref={field} defaultValue={d.text} maxLength={300} aria-label={t.draw.text} onBlur={done} onKeyDown={(e) => e.key === 'Enter' && done()} />
}
