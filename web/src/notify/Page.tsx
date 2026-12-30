import { useCallback, useEffect, useState } from 'react'
import { type Last, phone, type Problem, problemOf, type Receivers } from '../alarms/phone'
import { ReceiversPage } from '../alarms/Phone'
import { w as alarmWords } from '../alarms/texts'
import { type DeskStore } from '../desk'
import { price } from '../format'
import { Icon } from '../icons'
import { live } from '../live'
import { t } from '../strings'
import { isTime, kinds, type Notify, type Speech, speakers, styles, ways } from './settings'
import { sentenceOf, speak } from './speech'
import { w } from './words'

/** What tells the user something, and how. Only the user can change it. */
export function NotifyPage({ desk, open, onClose }: { desk: DeskStore; open: boolean; onClose: () => void }) {
  const [now, setNow] = useState<Notify>(() => desk.snapshot().notify)
  const [receivers, setReceivers] = useState<Receivers | null>(null)
  const [connecting, setConnecting] = useState(false)
  const [playing, setPlaying] = useState(false)
  const read = useCallback(() => phone.state().then(setReceivers, () => {}), [])
  useEffect(() => { if (open && !connecting) void read() }, [open, connecting, read])

  if (connecting) return <ReceiversPage open={open} onBack={() => setConnecting(false)} />
  const speech = (part: Partial<Speech>) => setNow({ ...now, speech: { ...now.speech, ...part } })
  const quiet = (part: Partial<Notify['quiet']>) => setNow({ ...now, quiet: { ...now.quiet, ...part } })
  const { speaker, rate, volume, style, digits } = now.speech
  const sample = sentenceOf({ ...w.sample, detail: price(1.0674, 5) }, style)
  const apply = () => {
    const { from, to } = now.quiet
    if (!isTime(from) || !isTime(to)) return
    // It can be muted by its shortcut while this is open.
    desk.setNotify({ ...now, muted: now.muted && desk.snapshot().notify.muted })
    onClose()
  }
  return (
    <>
      <div className="notify">
        <section className="table-of">
          <h3>{w.what}</h3>
          <table>
            <thead><tr><td />{ways.map((x) => <th key={x} scope="col">{w.ways[x]}</th>)}</tr></thead>
            <tbody>
              {kinds.map((k) => (
                <tr key={k}>
                  <th scope="row">{w.kinds[k][0]}<small>{w.kinds[k][1]}</small></th>
                  {ways.map((x) => (
                    <td key={x}>
                      <input type="checkbox" aria-label={`${w.kinds[k][0]}, ${w.ways[x]}`} checked={now.ways[k][x]}
                        onChange={(e) => setNow({ ...now, ways: { ...now.ways, [k]: { ...now.ways[k], [x]: e.target.checked } } })} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
          <div className="setting">
            <input type="checkbox" role="switch" aria-label={w.quiet} checked={now.quiet.on} onChange={(e) => quiet({ on: e.target.checked })} />
            <span>{w.quiet}<small>{w.quietHint}</small></span>
            <input type="time" aria-label={w.from} value={now.quiet.from} onChange={(e) => quiet({ from: e.target.value })} />
            <span className="between">{w.to}</span>
            <input type="time" aria-label={w.until} value={now.quiet.to} onChange={(e) => quiet({ to: e.target.value })} />
          </div>
          <Phone receivers={receivers} onSetUp={() => setConnecting(true)} />
        </section>
        <section className="voice">
          <h3>{w.voice}</h3>
          {now.muted && <p className="hint">{w.muted} <button className="link" onClick={() => setNow({ ...now, muted: false })}>{w.unmute}</button></p>}
          <label className="field"><span>{w.speaker}</span>
            <select value={speaker} onChange={(e) => speech({ speaker: e.target.value as Speech['speaker'] })}>{speakers.map((s) => <option key={s} value={s}>{w.speakers[s]}</option>)}</select>
          </label>
          <Slider name={w.rate} text={w.rates[Math.round(rate / 25)]!} value={rate} step={25} onChange={(x) => speech({ rate: x })} />
          <Slider name={w.volume} text={`${volume} %`} value={volume} step={5} onChange={(x) => speech({ volume: x })} />
          <div className="field"><span>{w.style}</span>
            <div className="segments">{styles.map((s) => <button key={s} aria-pressed={s === style} onClick={() => speech({ style: s })}>{w.styles[s]}</button>)}</div>
          </div>
          <div className="sample">
            <Icon name="volume-2" size={17} />
            <span>{w.quote(sample)}</span>
            <button className="second small" disabled={playing} onClick={() => { setPlaying(true); void speak(sample, now.speech, true).finally(() => setPlaying(false)) }}>{w.listen}</button>
          </div>
          <label className="setting plain"><span>{w.digits}</span><input type="checkbox" role="switch" checked={digits} onChange={(e) => speech({ digits: e.target.checked })} /></label>
          <p className="hint">{w.together}</p>
        </section>
      </div>
      <footer>
        <p className="hint">{w.local}</p>
        <button onClick={onClose}>{w.cancel}</button>
        <button className="primary" onClick={apply}>{w.apply}</button>
      </footer>
    </>
  )
}

function Slider({ name, text, value, step, onChange }: { name: string; text: string; value: number; step: number; onChange: (value: number) => void }) {
  return (
    <label className="slider">
      <span><span>{name}</span><b>{text}</b></span>
      <input type="range" min={0} max={100} step={step} value={value} aria-valuetext={text} style={{ '--at': `${value}%` } as React.CSSProperties} onChange={(e) => onChange(e.target.valueAsNumber)} />
    </label>
  )
}

function Phone({ receivers, onSetUp }: { receivers: Receivers | null; onSetUp: () => void }) {
  const [test, setTest] = useState<'running' | 'arrived' | Problem | 'program' | null>(null)
  const bot = receivers?.telegram
  const ready = bot?.on && bot.chat !== null
  const problem = (last: Last | null | undefined) => (last?.problem ? alarmWords.phone.problems[last.problem] : null)
  const send = () => {
    setTest('running')
    const time = Date.now() + (live.state.value?.clockOffset ?? 0) * 1000
    void phone.test('telegram', { from: t.alarms.title, symbol: 'LumenView', text: alarmWords.phone.testText, time }).then(() => 'arrived' as const, problemOf).then(setTest)
  }
  const hooks = receivers?.webhooks.filter((h) => h.on).length ?? 0
  const said = test === 'running' ? w.testing : test === 'arrived' ? w.arrived : test ? alarmWords.phone.problems[test] : problem(bot?.last) ?? [ready ? w.telegramOn : w.telegramOff, hooks > 0 && w.webhooks(hooks)].filter(Boolean).join(', ')
  return (
    <div className="setting">
      <span>{w.telegram}<small role="status">{said}</small></span>
      {ready && <button className="link" onClick={onSetUp}>{w.setUp}</button>}
      <button className="second small" disabled={test === 'running'} onClick={ready ? send : onSetUp}>{ready ? w.test : w.setUp}</button>
    </div>
  )
}
