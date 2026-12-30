import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { AnalysisStore, Detail } from './analysis'
import type { CandleChart } from './chart/engine'
import { isOwn } from './core/frames'
import { price, withPercent } from './format'
import { locale } from './lang'
import { t } from './strings'

interface Candle { time: number; open: number; high: number; low: number; close: number; volume: number }

const whole = (n: number) => Math.round(n).toLocaleString(locale)
const parts = ({ volume }: Candle, delta: number) => {
  // An estimate from candles can be more than there was.
  const buyers = Math.min(volume, Math.max(0, (volume + delta) / 2))
  return { buyers, sellers: volume - buyers, share: volume > 0 ? Math.round((100 * buyers) / volume) : 0 }
}

/** What there is to know about the candle under the pointer, left of it. Only what is known. */
export function Tip({ id, chart, canvas, analysis }: { id: string; chart: RefObject<CandleChart | null>; canvas: RefObject<HTMLDivElement | null>; analysis: AnalysisStore }) {
  const [candle, setCandle] = useState<Candle | null>(null)
  const [detail, setDetail] = useState<Detail | null>(null)
  const box = useRef<HTMLDivElement>(null)
  const at = useRef({ x: 0, y: 0 })

  const place = () => {
    const [tip, area] = [box.current, canvas.current]
    if (!tip || !area) return
    const { x, y } = at.current
    const left = x - tip.offsetWidth - 12
    tip.style.left = `${area.offsetLeft + (left < 8 ? x + 12 : left)}px`
    tip.style.top = `${area.offsetTop + Math.max(4, Math.min(y - tip.offsetHeight / 2, area.offsetHeight - tip.offsetHeight - 34))}px`
  }
  useLayoutEffect(place)

  useEffect(() => {
    const [own, area] = [chart.current, canvas.current]
    if (!own || !area) return
    let held = false
    const show = (index: number | null) => {
      if (index === null || held) return setCandle(null)
      const { bars } = own
      setCandle({ time: bars.time(index), open: bars.open(index), high: bars.high(index), low: bars.low(index), close: bars.close(index), volume: bars.volume(index) })
      setDetail(isOwn(own.market.timeframe) ? null : analysis.detailAt(id, bars.time(index)))
    }
    const move = (e: PointerEvent) => {
      // A finger covers it, and who drags looks elsewhere.
      held = e.pointerType === 'touch' || e.buttons !== 0
      const rect = area.getBoundingClientRect()
      at.current = { x: e.clientX - rect.left, y: e.clientY - rect.top }
      if (held) setCandle(null)
      place()
    }
    const off = own.on('hover', (h) => show(h && !Number.isNaN(h.price) ? h.index : null))
    area.addEventListener('pointermove', move, true)
    area.addEventListener('pointerdown', move, true)
    return () => {
      off()
      area.removeEventListener('pointermove', move, true)
      area.removeEventListener('pointerdown', move, true)
      setCandle(null)
    }
  }, [chart, canvas, analysis, id])

  if (!candle) return null
  const n = (v: number) => price(v, chart.current?.market.digits ?? 5)
  const date = new Date(candle.time).toISOString()
  const long = ['D1', 'W1', 'MN1'].includes(chart.current?.market.timeframe ?? '')
  const delta = detail?.delta ?? null
  const p = delta === null ? null : parts(candle, delta)
  return (
    <div ref={box} className="tip" aria-hidden="true">
      <header><strong>{long ? date.slice(0, 10).split('-').reverse().join('.') : chart.current?.clockText(candle.time)}</strong><span>{chart.current?.market.timeframe}</span></header>
      <dl>
        <div><dt>{t.open} / {t.high}</dt><dd>{n(candle.open)} / {n(candle.high)}</dd></div>
        <div><dt>{t.low} / {t.close}</dt><dd>{n(candle.low)} / {n(candle.close)}</dd></div>
        {candle.volume > 0 && <div><dt>Tick Volume</dt><dd>{whole(candle.volume)}</dd></div>}
        {p && <div><dt>{t.tip.buyers}</dt><dd className="up">{whole(p.buyers)} · {withPercent(String(p.share))}</dd></div>}
        {p && <div><dt>{t.tip.sellers}</dt><dd className="down">{whole(p.sellers)} · {withPercent(String(100 - p.share))}</dd></div>}
        {delta !== null && <div><dt>Delta</dt><dd className={delta > 0 ? 'up' : delta < 0 ? 'down' : ''}>{delta > 0 ? '+' : ''}{whole(delta).replace('-', '−')}</dd></div>}
        {detail?.dot && <div><dt>{t.tip.dot}</dt><dd>{t.tip.ticks(whole(detail.dot.ticks), detail.dot.up >= 50)}</dd></div>}
      </dl>
      {p && <p>{t.tip.guessed}</p>}
    </div>
  )
}
