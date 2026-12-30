import { type CSSProperties, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { createPortal } from 'react-dom'
import { useAway } from '../away'
import { Icon } from '../icons'
import type { Idea } from '../trading/draft'
import type { AnalysisStore } from './store'
import { moment, number, ownWords as w, price } from './words'

interface Props {
  store: AnalysisStore
  pageOf: (chart: string) => HTMLElement
  /** Opens the ticket with a draft. Nothing is sent. null while no order is possible. */
  onPlan: ((idea: Idea) => void) | null
  onAlarm: (symbol: string, price: number, digits: number) => void
}

/** Only the clock if it all was on one day. */
function times(from: number, to: number): [string, string] {
  const [a, b] = [from, to].map((x) => new Date(x).toISOString()) as [string, string]
  return a.slice(0, 10) === b.slice(0, 10) ? [a.slice(11, 16), b.slice(11, 16)] : [moment(from), moment(to)]
}

/** What a click on the OTE zone shows. */
export function OteMenu(props: Props) {
  const { asked } = useSyncExternalStore(props.store.subscribe, props.store.snapshot)
  return asked && props.store.oteOf(asked.chart) ? createPortal(<Menu key={`${asked.x} ${asked.y}`} {...props} asked={asked} />, props.pageOf(asked.chart)) : null
}

function Menu({ store, asked, onPlan, onAlarm }: Props & { asked: { chart: string; x: number; y: number } }) {
  const [{ zone, symbol, digits }] = useState(() => store.oteOf(asked.chart)!)
  const close = () => store.inquire(null)
  const box = useAway(true, close)
  const menu = useRef<HTMLDivElement>(null)
  const [at, setAt] = useState<CSSProperties>({ left: asked.x, top: asked.y })
  useLayoutEffect(() => {
    const list = menu.current!
    list.showPopover?.()
    const page = list.ownerDocument.documentElement
    setAt({ left: Math.max(8, Math.min(asked.x + 8, page.clientWidth - list.offsetWidth - 8)), top: Math.max(8, Math.min(asked.y + 8, page.clientHeight - list.offsetHeight - 8)) })
    list.focus()
  }, [asked])
  const round = (value: number) => Number(value.toFixed(digits))
  const go = (run: () => void) => {
    close()
    run()
  }
  return (
    <div ref={box}>
      <div ref={menu} popover="manual" tabIndex={-1} className="ote-menu" role="group" aria-label={w.names.ote} style={at}>
        <header>
          <strong>{w.names.ote}</strong>
          <button type="button" className="icon" aria-label={w.oteSettings} title={w.oteSettings} onClick={() => go(() => store.edit({ chart: asked.chart, id: 'ote' }))}><Icon name="settings" size={14} /></button>
        </header>
        <p>{w.move(...times(zone.from, zone.to), zone.up)}</p>
        <dl>{zone.steps.map((s) => <div key={s.part}><dt>{number(s.part)} %</dt><dd>{price(s.price, digits)}</dd></div>)}</dl>
        <p className={zone.block ? 'met' : ''}><Icon name={zone.block ? 'check' : 'minus'} size={13} />{zone.block ? w.onBlock : w.noBlock}</p>
        <footer>
          <button type="button" disabled={!onPlan} onClick={() => go(() => onPlan!({
            symbol, digits, side: zone.up ? 'buy' : 'sell', kind: 'limit', price: round(zone.middle), sl: round(zone.start), tp: round(zone.end),
          }))}>{w.prepare}</button>
          <button type="button" className="bell" aria-label={w.alarm} title={w.alarm} onClick={() => go(() => onAlarm(symbol, round(zone.up ? zone.top : zone.bottom), digits))}><Icon name="bell" size={14} /></button>
        </footer>
      </div>
    </div>
  )
}
