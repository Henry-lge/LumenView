import { useState } from 'react'
import { numbersOf, textsOf } from '../analysis/SetupDialog'
import type { AnalysisStore } from '../analysis/store'
import { useModal } from '../away'
import { Icon } from '../icons'
import { t } from '../strings'
import { goodLimit, goodLimits, limitNames, tagFrames, type TagLimits, usualLimits } from './limits'
import { words } from './words'

const w = words.limits

/** From when on a trade gets an automatic tag. */
export function LimitsDialog({ store, onClose }: { store: AnalysisStore; onClose: () => void }) {
  const box = useModal('section input')
  const [text, setText] = useState(() => textsOf(limitNames, store.snapshot().tags))
  const [frames, setFrames] = useState(() => { const { trend, market } = store.snapshot().tags; return { trend, market } })
  const read: TagLimits = { ...numbersOf(limitNames, text), ...frames }
  const good = goodLimits(read)
  return (
    <dialog ref={box} className="settings" aria-labelledby="tag-limits" onCancel={onClose}>
      <form onSubmit={(e) => {
        e.preventDefault()
        if (!good) return
        void store.change({ tags: read })
        onClose()
      }}>
        <header>
          <h1 id="tag-limits">{w.title}</h1>
          <button type="button" className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={17} /></button>
        </header>
        <section>
          {limitNames.map((k) => (
            <label key={k}>{w.fields[k][0]}
              <span className="unit wide"><input inputMode="decimal" autoComplete="off" value={text[k]} aria-invalid={!goodLimit(k, read[k])} onChange={(e) => setText({ ...text, [k]: e.target.value })} /><span>{w.fields[k][1]}</span></span>
            </label>
          ))}
          {(['trend', 'market'] as const).map((k) => (
            <label key={k}>{w[k]}
              <select value={frames[k]} onChange={(e) => setFrames({ ...frames, [k]: e.target.value as TagLimits['trend'] })}>{tagFrames.map((f) => <option key={f}>{f}</option>)}</select>
            </label>
          ))}
        </section>
        <p className="card-note"><Icon name="info" size={14} />{w.note}</p>
        <footer>
          <button type="button" className="quiet reset" onClick={() => { setText(textsOf(limitNames, usualLimits)); setFrames({ trend: usualLimits.trend, market: usualLimits.market }) }}>{t.pine.reset}</button>
          <button type="button" onClick={onClose}>{t.pine.cancel}</button>
          <button className="primary" disabled={!good}>{t.pine.ok}</button>
        </footer>
      </form>
    </dialog>
  )
}
