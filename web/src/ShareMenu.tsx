import { useEffect, useState } from 'react'
import { useAway } from './away'
import type { CandleChart } from './chart/engine'
import { csvOf, fileName, headOf, pngOf, save } from './share'
import { Icon } from './icons'
import { t } from './strings'

/** The active chart as a picture, and its candles as a table. */
export function ShareMenu({ chart }: { chart: () => CandleChart | null }) {
  const [open, setOpen] = useState(false)
  const [said, setSaid] = useState('')
  const box = useAway(open, () => setOpen(false))
  useEffect(() => {
    if (!said) return
    const timer = setTimeout(() => setSaid(''), 3000)
    return () => clearTimeout(timer)
  }, [said])
  const run = (what: (chart: CandleChart) => Promise<string>) => () => {
    const own = chart()
    setOpen(false)
    if (!own || own.bars.length === 0) return setSaid(t.share.failed)
    what(own).then(setSaid, () => setSaid(t.share.failed))
  }
  return (
    <div className="drop share-menu" ref={box}>
      <button type="button" className="square" aria-expanded={open} title={t.share.title} aria-label={t.share.title} onClick={() => setOpen(!open)}><Icon name="camera" /></button>
      {said && <p className="menu said" role="status">{said}</p>}
      {open && (
        <div className="menu">
          <button type="button" onClick={run(async (c) => {
            // A promise inside, as WebKit only copies during the click.
            await navigator.clipboard.write([new ClipboardItem({ 'image/png': pngOf(c.picture(headOf(c))) })])
            return t.share.copied
          })}>{t.share.copy}</button>
          <button type="button" onClick={run(async (c) => {
            save(await pngOf(c.picture(headOf(c))), fileName(c, 'png'))
            return t.share.saved
          })}>{t.share.save}</button>
          <button type="button" onClick={run(async (c) => {
            save(new Blob([csvOf(c.bars)], { type: 'text/csv' }), fileName(c, 'csv'))
            return t.share.saved
          })}>{t.share.csv}</button>
        </div>
      )}
    </div>
  )
}
