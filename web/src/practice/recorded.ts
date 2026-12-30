import { useEffect, useState } from 'react'
import type { Context } from '../chart/view'
import { type Area, crisp, fontOf, theme, type TimeView } from '../chart/view'
import { locale } from '../lang'
import { useCell } from '../live'
import { t } from '../strings'
import { replay } from './replay'
import type { DayTicks, Origin } from './ticks'

const w = t.practice.replay

export const clockOf = (at: number, seconds = false) =>
  new Date(at * 1000).toLocaleTimeString(locale, { timeZone: 'UTC', hour: '2-digit', minute: '2-digit', ...(seconds && { second: '2-digit' }) })
const dateOf = (at: number) => new Date(at * 1000).toLocaleDateString(locale, { timeZone: 'UTC', day: '2-digit', month: '2-digit' })
/** With the day, if it is not that of the replay. */
export const sinceOf = (since: number, now: number) => (Math.floor(since / 86_400) === Math.floor(now / 86_400) ? clockOf(since) : dateOf(since))

/** What was recorded on the day of the replay, null until it is known. */
export function useRecorded(symbol: string): DayTicks | null {
  const { phase, at } = useCell(replay.state)
  const on = phase === 'on'
  const [known, setKnown] = useState<{ symbol: string; ticks: DayTicks | null } | null>(null)
  useEffect(() => {
    if (!on || !symbol) return setKnown(null)
    let left = false
    // While it plays, the last answer stays until the next one is there.
    replay.recorded(symbol).then((ticks) => left || setKnown({ symbol, ticks }), () => left || setKnown(null))
    return () => void (left = true)
  }, [on, symbol, at])
  return known?.symbol === symbol ? known.ticks : null
}

/** Hatches the time that has only candles, and marks the moment of the replay. */
export const backdrop = (since: number | null, now: number, earlier: boolean, origin: Origin | null) => (ctx: Context, area: Area, view: TimeView) => {
  const bottom = area.top + area.height
  const left = since === null || view.bars.length === 0 ? 0 : Math.min(view.width, view.x(view.fineIndex(since * 1000)) - view.spacing / 2)
  ctx.save()
  ctx.lineWidth = 1
  if (left > 0) {
    ctx.save()
    ctx.beginPath()
    ctx.rect(0, area.top, left, area.height)
    ctx.clip()
    ctx.strokeStyle = theme.grid
    ctx.beginPath()
    for (let x = -area.height; x < left; x += 12) {
      ctx.moveTo(x, area.top)
      ctx.lineTo(x + area.height, bottom)
    }
    ctx.stroke()
    ctx.restore()
    ctx.strokeStyle = theme.text
    ctx.setLineDash([4, 4])
    ctx.beginPath()
    ctx.moveTo(crisp(left), area.top)
    ctx.lineTo(crisp(left), bottom)
    ctx.stroke()
    ctx.setLineDash([])
    if (left > 190) {
      const lines = [w.before(sinceOf(since!, now)), ...(earlier ? w.beforeGap : origin === 'import' ? w.beforeFile : w.beforeFirst)]
      const top = area.top + area.height / 2 - 20
      ctx.fillStyle = theme.background
      ctx.beginPath()
      ctx.roundRect(20, top, 150, 64, 6)
      ctx.fill()
      ctx.fillStyle = theme.text
      ctx.font = fontOf(12)
      ctx.textAlign = 'left'
      ctx.textBaseline = 'middle'
      lines.forEach((text, i) => ctx.fillText(text, 30, top + 16 + i * 16))
    }
  }
  const x = view.x(view.bars.length - 1) + view.spacing / 2
  if (view.bars.length > 0 && x < view.width) {
    ctx.strokeStyle = theme.buy
    ctx.lineWidth = 1.5
    ctx.beginPath()
    ctx.moveTo(x, area.top)
    ctx.lineTo(x, bottom)
    ctx.stroke()
  }
  ctx.restore()
}
