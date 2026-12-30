import { useState } from 'react'
import { Card, Frame } from '../analysis/Card'
import { locale } from '../lang'
import { useCell } from '../live'
import { t } from '../strings'
import { useRecorded } from './recorded'
import { replay } from './replay'
import type { Origin } from './ticks'
import { venue } from './venue'

const w = t.practice.replay

/** In place of the analysis, which knows the future: what the replay runs on. */
export function ReplayPanel({ symbol, timeframe }: { symbol: string; timeframe: string }) {
  const { step } = useCell(replay.state)
  const { spread } = useCell(venue.choices)
  const r = useRecorded(symbol)
  const [shut, setShut] = useState<string[]>([])
  const frame = (title: string) => ({ title, open: !shut.includes(title), toggle: () => setShut(shut.includes(title) ? shut.filter((x) => x !== title) : [...shut, title]), menu: null })
  const count = r ? r.count.toLocaleString(locale) : ''
  const gaps = r?.gaps ?? 0
  const has = (origin: Origin) => r?.parts.some((p) => p.origin === origin) ?? false
  const file = r?.origin === 'import'
  const here = r !== null && r.since !== null
  return (
    <section className="analysis" aria-label={w.analysis}>
      <header className="side-head"><h1>{w.analysis}</h1><span className="of">{symbol} {timeframe}</span><span className="quality replay">{w.title}</span></header>
      <div className="replay-cards">
        <Frame value={frame(w.recording)}>
          <Card says={!r ? undefined : r.count === 0 ? w.saysNone : !here ? w.saysHole : gaps > 0 ? w.saysPart : w.saysAll}>
            <dl>
              <div><dt>{w.ticks}</dt><dd>{!r ? '–' : r.count === 0 ? w.none : gaps ? w.gaps(count, gaps) : w.gapless(count)}</dd></div>
              {has('import') && <div><dt>{w.source}</dt><dd>{has('own') ? w.bothSources : w.fromFile}</dd></div>}
              <div><dt>{w.depth}</dt><dd>{w.noDepth}</dd></div>
              <div><dt>{w.candles}</dt><dd>{w.fromBroker}</dd></div>
            </dl>
            {has('import') && r?.certain === false && <p className="hint">{w.derived}</p>}
            {r?.unplaced && <p className="hint">{w.unplaced}</p>}
            <p className="hint">{w.play2}</p>
            <div className="segments" role="group" aria-label={w.play2}>
              <button aria-pressed={step === 'tick'} onClick={() => replay.setStep('tick')}>{w.everyTick}</button>
              <button aria-pressed={step !== 'tick'} onClick={() => replay.setStep(null)}>{w.everyCandle}</button>
            </div>
          </Card>
        </Frame>
        <Frame value={frame(w.execution)}>
          <Card says={here ? w.byTick : w.byCandle}><p className="hint">{!here ? w.byCandleText : file ? (spread === null ? w.byFileText : w.byFileSpreadText) : spread === null ? w.byTickText : w.bySpreadText}</p></Card>
        </Frame>
        <p className="hint off">{w.analysisOff}</p>
      </div>
    </section>
  )
}
