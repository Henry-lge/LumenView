import { Fragment, useState } from 'react'
import { useModal } from '../away'
import { Icon } from '../icons'
import { pick } from '../lang'
import { t } from '../strings'
import { numbersOf, textsOf } from './SetupDialog'
import { goodHours, type Hours, usualHours } from './hours'
import { goodLead, leadNames, usualLead } from './lead'
import { type AnalysisStore, goodReading, goodReadings, type Reading, readingNames, usualReading } from './store'
import { clockText, minutesOf } from './windows'

const words = pick({
  title: 'Erkennung',
  groups: { trend: 'Trend und Durchschnitte', structure: 'Struktur', zones: 'Zonen', levels: 'Levels', volume: 'Volumen', flow: 'Absorption und Divergenzen', ote: 'OTE-Zone für die KI' },
  fields: {
    wing: ['Swing überragt je Seite', 'Kerzen'], quiet: ['Seitwärts möglich nach', 'Kerzen'], middle: ['Mitte der Range', '%'],
    zones: ['Höchstens je Art', 'Zonen'], gap: ['Fair Value Gap ab', 'ATR'],
    equal: ['Gleiche Hochs und Tiefs bis', 'ATR'], back: ['Sweep schließt zurück in', 'Kerzen'], swings: ['Einzelne Swings je Seite', 'Levels'],
    area: ['Value Area', '%'], rows: ['Volumenprofil', 'Zeilen'], spike: ['Spike ab', '×'],
    average: ['Kurzer EMA für den Trend', 'Kerzen'], steep: ['Trend ab Steigung', 'ATR'], slow: ['Langer EMA', 'Kerzen'], rsi: ['RSI', 'Kerzen'],
    effort: ['Absorption ab', '× Ticks'], result: ['Ihre Range höchstens', 'ATR'], busy: ['Dots: dichteste Stellen', '%'], fade: ['Volumen fällt auf höchstens', '%'], points: ['RSI weicht ab um', 'Punkte'],
    valley: ['Volumental unter', '%'], outweigh: ['Imbalance im Footprint ab', '×'], outweighFrom: ['Ticks dafür mindestens', 'Ticks'],
    oteFrom: ['Rücklauf ab', '%'], oteMiddle: ['Mitte', '%'], oteTo: ['Rücklauf bis', '%'],
  },
  back: 'Schließen so viele Kerzen jenseits, gilt das Level als gebrochen.',
  steep: 'Steigung des kurzen EMA in zehn Kerzen. Beide EMA gelten auch im Chart, der lange auch im Screener.',
  lead: 'Bias geben vor', leadHint: 'Widersprechen sie sich, ist der Bias neutral. Das Momentum kommt vom kürzesten.', leadNone: 'Mindestens ein Zeitrahmen muss den Bias vorgeben.',
  flow: 'Volumen und RSI gelten für Divergenzen, vom ersten Hoch oder Tief zum zweiten.', ote: 'Im Chart stellst du die Zone im Indikator OTE-Zone ein.',
  valley: 'Ein Volumental zählt gegen die niedrigere Spitze neben ihm.',
  middle: 'In der Mitte ist der Preis weder Premium noch Discount.',
  sessions: 'Sessions', sessionTimes: { asia: ['Asia ab', 'Asia bis'], london: ['London ab', 'London bis'], newYork: ['New York ab', 'New York bis'] }, there: 'Ortszeit', opens: 'London öffnet',
  sessionHint: 'Ohne Ende läuft Asia, bis London öffnet. Killzones im Chart stellst du im Indikator Sessions ein.',
  note: 'Gilt für Charts, Setup, Statistik, Screener, Alarme, Journal und die KI. Ein laufender Screener-Suchlauf bleibt, wie er begann. Auch ein Stop hinter dem letzten Swing in den Ordervorlagen richtet sich danach.',
}, {
  title: 'Detection',
  groups: { trend: 'Trend and averages', structure: 'Structure', zones: 'Zones', levels: 'Levels', volume: 'Volume', flow: 'Absorption and divergences', ote: 'OTE zone for the AI' },
  fields: {
    wing: ['Swing exceeds on each side', 'candles'], quiet: ['Ranging possible after', 'candles'], middle: ['Middle of the range', '%'],
    zones: ['At most of each kind', 'zones'], gap: ['Fair value gap from', 'ATR'],
    equal: ['Equal highs and lows within', 'ATR'], back: ['Sweep closes back within', 'candles'], swings: ['Single swings on each side', 'levels'],
    area: ['Value area', '%'], rows: ['Volume profile', 'rows'], spike: ['Spike from', '×'],
    average: ['Short EMA for the trend', 'candles'], steep: ['Trend from a slope of', 'ATR'], slow: ['Long EMA', 'candles'], rsi: ['RSI', 'candles'],
    effort: ['Absorption from', '× ticks'], result: ['Its range at most', 'ATR'], busy: ['Dots: busiest places', '%'], fade: ['Volume falls to at most', '%'], points: ['RSI differs by', 'points'],
    valley: ['Volume valley below', '%'], outweigh: ['Footprint imbalance from', '×'], outweighFrom: ['Ticks for it at least', 'ticks'],
    oteFrom: ['Pullback from', '%'], oteMiddle: ['Middle', '%'], oteTo: ['Pullback to', '%'],
  },
  back: 'If as many candles close beyond a level, it is broken.',
  steep: 'Slope of the short EMA over ten candles. Both EMA also apply in the chart, the long one in the screener too.',
  lead: 'Bias comes from', leadHint: 'If they contradict each other, the bias is neutral. The momentum comes from the shortest.', leadNone: 'At least one timeframe has to give the bias.',
  flow: 'Volume and RSI apply to divergences, from the first high or low to the second.', ote: 'In the chart you set the zone in the OTE zone indicator.',
  valley: 'A volume valley is measured against the lower peak beside it.',
  middle: 'In the middle the price is neither premium nor discount.',
  sessions: 'Sessions', sessionTimes: { asia: ['Asia from', 'Asia to'], london: ['London from', 'London to'], newYork: ['New York from', 'New York to'] }, there: 'local', opens: 'London opens',
  sessionHint: 'Without an end, Asia lasts until London opens. Killzones in the chart are set in the Sessions indicator.',
  note: 'Applies to charts, setup, statistics, screener, alerts, journal and the AI. A running scan stays as it began. A stop behind the last swing in the order templates follows it too.',
})
const groups: Record<keyof typeof words.groups, readonly (keyof Reading)[]> = {
  trend: ['average', 'steep', 'slow', 'rsi'], structure: ['wing', 'quiet', 'middle'], zones: ['zones', 'gap'], levels: ['equal', 'back', 'swings'], volume: ['area', 'rows', 'valley', 'spike', 'outweigh', 'outweighFrom'],
  flow: ['effort', 'result', 'busy', 'fade', 'points'], ote: ['oteFrom', 'oteMiddle', 'oteTo'],
}
const hints: Partial<Record<keyof typeof words.groups, string>> = { trend: words.steep, structure: words.middle, volume: words.valley, flow: words.flow, ote: words.ote }

type Clocks = Record<keyof Hours, readonly [from: string, to: string]>
const clocksOf = (x: Hours): Clocks => {
  const one = ({ from, to }: Hours['asia']) => [clockText(from), to === null ? '' : clockText(to)] as const
  return { asia: one(x.asia), london: one(x.london), newYork: one(x.newYork) }
}
/** Something that `goodHours` refuses if a time makes no sense. */
const hoursOf = (x: Clocks) => {
  const one = ([from, to]: readonly [string, string]) => ({ from: minutesOf(from), to: to.trim() ? minutesOf(to) ?? NaN : null })
  return { asia: one(x.asia), london: one(x.london), newYork: one(x.newYork) }
}

/** What the analysis takes for a swing, a zone, a level, a session. */
export function ReadingDialog({ store, onClose }: { store: AnalysisStore; onClose: () => void }) {
  const box = useModal('section input')
  const [text, setText] = useState(() => textsOf(readingNames, store.snapshot().reading))
  const [clocks, setClocks] = useState(() => clocksOf(store.snapshot().hours))
  const hours = hoursOf(clocks)
  const [lead, setLead] = useState(() => store.snapshot().lead)
  const read = numbersOf(readingNames, text)
  const good = goodReadings(read) && goodHours(hours) && goodLead(lead)
  const wrong = (k: keyof Reading) => !goodReading(k, read[k]) || (k === 'oteMiddle' && read.oteMiddle <= read.oteFrom) || (k === 'oteTo' && read.oteTo <= read.oteMiddle)
  const goodAt = (k: keyof Hours) => goodHours({ ...usualHours, [k]: hours[k] })
  return (
    <dialog ref={box} className="settings" aria-labelledby="reading-settings" onCancel={onClose}>
      <form onSubmit={(e) => {
        e.preventDefault()
        if (!good || !goodHours(hours)) return
        void store.change({ reading: read, hours, lead })
        onClose()
      }}>
        <header>
          <h1 id="reading-settings">{words.title}</h1>
          <button type="button" className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={17} /></button>
        </header>
        {(Object.keys(groups) as (keyof typeof groups)[]).map((g) => (
          <section key={g}>
            <h2>{words.groups[g]}</h2>
            {groups[g].map((k) => (
              <Fragment key={k}><label>{words.fields[k][0]}
                <span className="unit wide"><input inputMode="decimal" autoComplete="off" value={text[k]} aria-invalid={wrong(k)} onChange={(e) => setText({ ...text, [k]: e.target.value })} /><span>{words.fields[k][1]}</span></span>
              </label>{k === 'back' && <p className="hint">{words.back}</p>}</Fragment>
            ))}
            {hints[g] && <p className="hint">{hints[g]}</p>}
          </section>
        ))}
        <section>
          <h2>{words.lead}</h2>
          {leadNames.map((k) => <label key={k} className="switch"><span>{k.toUpperCase()}</span><input type="checkbox" role="switch" checked={lead[k]} onChange={(e) => setLead({ ...lead, [k]: e.target.checked })} /></label>)}
          {goodLead(lead) ? <p className="hint">{words.leadHint}</p> : <p className="error" role="alert">{words.leadNone}</p>}
        </section>
        <section>
          <h2>{words.sessions}</h2>
          {(['asia', 'london', 'newYork'] as const).flatMap((k) => ([0, 1] as const).map((i) => (
            <label key={k + i}>{words.sessionTimes[k][i]}
              <span className="unit wide"><input inputMode="numeric" autoComplete="off" maxLength={5} value={clocks[k][i]} placeholder={k === 'asia' && i === 1 ? words.opens : ''} aria-invalid={!goodAt(k)} onChange={(e) => setClocks({ ...clocks, [k]: i === 0 ? [e.target.value, clocks[k][1]] : [clocks[k][0], e.target.value] })} /><span>{k === 'asia' ? 'UTC' : words.there}</span></span>
            </label>
          )))}
          <p className="hint">{words.sessionHint}</p>
        </section>
        <p className="card-note"><Icon name="info" size={14} />{words.note}</p>
        <footer>
          <button type="button" className="quiet reset" onClick={() => { setText(textsOf(readingNames, usualReading)); setClocks(clocksOf(usualHours)); setLead(usualLead) }}>{t.pine.reset}</button>
          <button type="button" onClick={onClose}>{t.pine.cancel}</button>
          <button className="primary" disabled={!good}>{t.pine.ok}</button>
        </footer>
      </form>
    </dialog>
  )
}
