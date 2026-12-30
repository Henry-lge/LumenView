import { parse, shown } from './trading/numbers'
import { useState, type ReactNode } from 'react'
import { useAway } from './away'
import type { CandleChart } from './chart/engine'
import { byMove, byTime, type ChartStyle, flows, hasBox, isByVolume, isCounted, isFlow, scaleModes } from './chart/look'
import { type DeskStore, lookOf, useDesk } from './desk'
import { locale } from './lang'
import { t } from './strings'

const icons: Record<ChartStyle, ReactNode> = {
  candles: <><path d="M6 2v3M6 13v4M14 4v3M14 14v3" /><path d="M4 5h4v8H4zM12 7h4v7h-4z" fill="currentColor" /></>,
  hollow: <path d="M6 2v3M6 13v4M14 4v3M14 14v3M4 5h4v8H4zM12 7h4v7h-4z" />,
  heikinAshi: <><path d="M5 9v8M10 5v9M15 2v8" /><path d="M3.5 11h3v4h-3zM8.5 7h3v5h-3zM13.5 3.5h3v5h-3z" fill="currentColor" /></>,
  bars: <path d="M6 3v13M3 13h3M6 6h3M14 4v13M11 7h3M14 14h3" />,
  line: <path d="M2 14l5-6 4 4 7-8" />,
  area: <><path d="M2 12l5-5 4 3 7-7" /><path d="M2 12l5-5 4 3 7-7v14H2z" fill="currentColor" opacity="0.35" stroke="none" /></>,
  baseline: <><path d="M2 13l4-7 5 7 3 2 4-9" /><path d="M2 10h2M8 10h2M14 10h2" /></>,
  renko: <path d="M3 13h5v4H3zM8 9h5v4H8zM13 5h4v4h-4z" />,
  range: <path d="M3 9h3v7H3zM8.5 6h3v7h-3zM14 3h3v7h-3z" />,
  volume: <path d="M4 16v-5M8 16V6M12 16V9M16 16V3" />,
  ticks: <path d="M3 16v-5M7 16V9M11 16V5M15 16V3" />,
  footprint: <path d="M3 3h14v14H3zM3 7.7h14M3 12.3h14M10 3v14" />,
  marketProfile: <path d="M3 3v14M3 5h4M3 8.5h9M3 12h13M3 15.5h6" />,
  lineBreak: <path d="M3 11h4v6H3zM7 6h4v5H7zM11 3h4v10h-4z" />,
  kagi: <path d="M3 16V6h5v8h5V3h4v7" />,
  pointFigure: <><path d="M3 11l4 4M7 11l-4 4M3 4l4 4M7 4l-4 4" /><circle cx="14" cy="6" r="2.2" /><circle cx="14" cy="13" r="2.2" /></>,
}

function StyleIcon({ style }: { style: ChartStyle }) {
  return (
    <svg viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{icons[style]}</svg>
  )
}

/** How the active chart draws its prices. */
export function LookMenu({ desk, chart }: { desk: DeskStore; chart: () => CandleChart | null }) {
  const { scene, active } = useDesk(desk)
  const look = lookOf(scene.charts.find((c) => c.id === active)!)
  const [open, setOpen] = useState(false)
  const box = useAway(open, () => setOpen(false))
  const title = t.look.title(t.look.styles[look.style])
  return (
    <div className="drop look-menu" ref={box}>
      <button type="button" className="square" aria-expanded={open} title={title} aria-label={title} onClick={() => setOpen(!open)}><StyleIcon style={look.style} /></button>
      {open && (
        <div className="menu">
          {([[t.look.byTime, byTime], [t.look.byMove, byMove], [t.look.flow, flows]] as const).map(([name, all]) => (
            <div key={name} role="group" aria-label={name}>
              <h2>{name}</h2>
              <div className="styles">
                {all.map((style) => (
                  <button type="button" key={style} aria-pressed={look.style === style} onClick={() => desk.dress({ style, box: 0 })}><StyleIcon style={style} />{t.look.styles[style]}</button>
                ))}
              </div>
            </div>
          ))}
          {isCounted(look.style) && (
            <>
              <hr />
              <label className="field">
                {isByVolume(look.style) ? t.look.amount : t.look.count}
                <span className="unit"><AmountField key={`${active} ${look.box}`} amount={look.box} usual={chart()?.amount ?? null} onChange={(size) => desk.dress({ box: size })} /><i>{t.look.ticks}</i></span>
              </label>
              <button type="button" className="suggest" onClick={() => desk.dress({ box: chart()?.suggested ?? 0 })}>{t.look.suggest}</button>
              <p className="hint">{isByVolume(look.style) ? t.look.volumeHint : t.look.ticksHint}</p>
            </>
          )}
          {isFlow(look.style) && <><hr /><p className="hint">{look.style === 'footprint' ? t.look.footprintHint : t.look.profileHint}</p></>}
          {hasBox(look.style) && (
            <label className="field">
              {t.look.box}
              <BoxField key={`${active} ${look.style}`} box={look.box} onChange={(size) => desk.dress({ box: size })} />
            </label>
          )}
          <h2>{t.look.scale}</h2>
          <div className="modes" role="group" aria-label={t.look.scale}>
            {scaleModes.map((scale) => <button type="button" key={scale} aria-pressed={look.scale === scale} onClick={() => desk.dress({ scale })}>{t.look.scales[scale]}</button>)}
          </div>
          <label><input type="checkbox" checked={look.inverted} onChange={(e) => desk.dress({ inverted: e.target.checked })} />{t.look.inverted}</label>
          <label><input type="checkbox" checked={look.tip} onChange={(e) => desk.dress({ tip: e.target.checked })} />{t.look.tip}</label>
        </div>
      )}
    </div>
  )
}

/** Empty means the usual one, which is shown in grey. */
function AmountField({ amount, usual, onChange }: { amount: number; usual: number | null; onChange: (amount: number) => void }) {
  const whole = (n: number | null) => (n ? n.toLocaleString(locale) : '')
  const [text, setText] = useState(whole(amount))
  const done = () => {
    const value = Number(text.replace(/[^0-9]/g, ''))
    if (Number.isSafeInteger(value)) onChange(value)
    else setText(whole(amount))
  }
  return <input inputMode="numeric" placeholder={whole(usual) || t.look.automatic} value={text} onChange={(e) => setText(e.target.value)} onBlur={done} onKeyDown={(e) => e.key === 'Enter' && done()} />
}

function BoxField({ box, onChange }: { box: number; onChange: (box: number) => void }) {
  const [text, setText] = useState(shown(box || null))
  const done = () => {
    const value = parse(text) ?? 0
    if (Number.isFinite(value)) onChange(value)
    else setText(shown(box || null))
  }
  return <input inputMode="decimal" placeholder={t.look.automatic} value={text} onChange={(e) => setText(e.target.value)} onBlur={done} onKeyDown={(e) => e.key === 'Enter' && done()} />
}
