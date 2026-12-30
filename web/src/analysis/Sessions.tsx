import { useState } from 'react'
import { useModal } from '../away'
import { zones } from '../chart/zone'
import { Icon } from '../icons'
import { useCell, live } from '../live'
import { t } from '../strings'
import { usualColor } from './draw'
import { inputsOf, type Own } from './own'
import type { AnalysisStore } from './store'
import { cleanSpan, clockText, type Drawn, inputsFor, isBuiltIn, minutesOf, mostSpans, moved, shiftOf, type Span, spansOf, usual, zoned } from './windows'
import { number, ownWords as w, spanNames } from './words'

/** While typing: the times are text. */
interface Line extends Omit<Span, 'from' | 'to'> { key: number; from: string; to: string }

const lineOf = (s: Span, key: number): Line => ({ ...s, key, from: clockText(s.from), to: clockText(s.to) })
const drawn: Drawn[] = ['strip', 'box', 'off']
/** For windows of the user, one after the other. */
const palette = ['#ff9800', '#089981', '#f77c80', '#26c6da', '#ffd54f', '#9575cd']
export const zoneName = (zone: string) => (zone === 'UTC' ? zone : zone.split('/').at(-1)!.replace(/_/g, ' '))
const nameOf = (x: Line) => (isBuiltIn(x.name) ? spanNames[x.name] : x.name)

/** What is wrong with one of them, null if nothing is. */
function problem(x: Line, all: Line[]): string | null {
  const [from, to] = [minutesOf(x.from), minutesOf(x.to)]
  if (from === null || to === null) return w.badTime
  if (from === to) return w.sameTimes
  const name = cleanSpan(x.name)
  return !name || all.some((y) => y !== x && cleanSpan(y.name) === name) ? w.doubleName : null
}
const spansFrom = (lines: Line[]) => lines.map(({ key: _, ...x }): Span => ({ ...x, name: cleanSpan(x.name), from: minutesOf(x.from)!, to: minutesOf(x.to)! }))

/** The settings of the indicator Sessions. */
export function SessionsDialog({ store, chart, own }: { store: AnalysisStore; chart: string; own: Own }) {
  const box = useModal('.spans input')
  const [inputs, setInputs] = useState(inputsOf(own))
  const [lines, setLines] = useState(() => spansOf(inputs).map(lineOf))
  const [next, setNext] = useState(lines.length)
  const close = () => store.edit(null)
  const offset = useCell(live.state)?.clockOffset ?? null
  const zone = String(inputs.zone)
  const wrong = lines.map((x) => problem(x, lines)).find(Boolean) ?? null
  const set = (key: number, part: Partial<Line>) => setLines(lines.map((x) => (x.key === key ? { ...x, ...part } : x)))
  const now = Date.now()
  const shift = offset === null ? null : shiftOf(zoned(zone, offset, now), now + offset * 1000)
  const hours = shift && `${shift.minutes < 0 ? '−' : '+'}${number(Math.abs(shift.minutes) / 60, 2)}`
  return (
    <dialog ref={box} className="settings sessions" aria-labelledby="own-settings" onCancel={close}>
      <form onSubmit={(e) => {
        e.preventDefault()
        if (wrong) return
        store.configure(chart, own.id, { ...inputs, ...inputsFor(spansFrom(lines)) })
        close()
      }}>
        <header>
          <h1 id="own-settings">{w.windowsTitle}</h1>
          <button type="button" className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={close}><Icon name="x" size={17} /></button>
        </header>
        <section>
          <label>
            <span>{w.zone}</span>
            <select value={zone} disabled={wrong !== null} onChange={(e) => {
              // The windows stay where they are, only their times are told in another zone.
              setLines(moved(spansFrom(lines), zone, e.target.value).map((s, i) => lineOf(s, lines[i]!.key)))
              setInputs({ ...inputs, zone: e.target.value })
            }}>
              {zones.filter((z) => z !== 'server' && z !== 'local').map((z) => <option key={z} value={z}>{zoneName(z)}</option>)}
            </select>
          </label>
          <div className="now"><span>{w.inChart}</span><p>{shift ? (shift.minutes === 0 && shift.follows ? w.sameTime : w.shift(hours!, shift.follows)) : w.noClock}</p></div>
        </section>
        <div className="spans" role="group" aria-label={w.windows}>
          <p className="head"><span>{w.windows}</span><span>{w.fromTo}</span><span>{w.draw}</span></p>
          {lines.map((x) => (
            <div key={x.key} className={x.draw === 'off' ? 'off' : ''}>
              <input type="color" value={x.color ?? usualColor(x.name)} aria-label={w.colorOf(nameOf(x))} title={w.colorOf(nameOf(x))} onChange={(e) => set(x.key, { color: e.target.value })} />
              {isBuiltIn(x.name) ? <span className="name">{spanNames[x.name]}</span> : (
                <span className="name">
                  <input value={x.name} maxLength={24} aria-label={w.nameOf} onChange={(e) => set(x.key, { name: e.target.value.replace(/;/g, '') })} />
                  <button type="button" className="icon" aria-label={w.removeWindow(x.name)} title={w.removeWindow(x.name)} onClick={() => setLines(lines.filter((y) => y !== x))}><Icon name="x" size={13} /></button>
                </span>
              )}
              <input value={x.from} inputMode="numeric" maxLength={5} aria-label={w.begins(nameOf(x))} aria-invalid={minutesOf(x.from) === null} onChange={(e) => set(x.key, { from: e.target.value })} />
              <input value={x.to} inputMode="numeric" maxLength={5} aria-label={w.ends(nameOf(x))} aria-invalid={minutesOf(x.to) === null} onChange={(e) => set(x.key, { to: e.target.value })} />
              <select value={x.draw} aria-label={w.drawOf(nameOf(x))} onChange={(e) => set(x.key, { draw: e.target.value as Drawn })}>
                {drawn.map((d) => <option key={d} value={d}>{w.drawn[d]}</option>)}
              </select>
            </div>
          ))}
          <button type="button" className="more" disabled={lines.length >= mostSpans} onClick={() => {
            let n = 1
            while (lines.some((x) => x.name === w.ownName(n))) n++
            setLines([...lines, { key: next, name: w.ownName(n), from: '08:00', to: '09:00', draw: 'box', color: palette[(lines.length - usual.length) % palette.length]! }])
            setNext(next + 1)
          }}><Icon name="plus" size={15} />{w.ownWindow}</button>
        </div>
        {(['extend', 'recent', 'notify'] as const).map((key) => (
          <label key={key} className="switch"><span>{w[key]}</span><input type="checkbox" role="switch" checked={inputs[key] === true} onChange={(e) => setInputs({ ...inputs, [key]: e.target.checked })} /></label>
        ))}
        {wrong && <p className="error" role="alert">{wrong}</p>}
        <footer>
          <button type="button" className="quiet reset" onClick={() => {
            setInputs(inputsOf({ id: own.id }))
            setLines(usual.map(lineOf))
          }}>{t.pine.reset}</button>
          <button type="button" className="quiet" onClick={close}>{t.pine.cancel}</button>
          <button className="primary" disabled={wrong !== null}>{w.take}</button>
        </footer>
      </form>
    </dialog>
  )
}
