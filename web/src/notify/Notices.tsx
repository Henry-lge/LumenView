import { useState } from 'react'
import type { Alarms } from '../alarms'
import { longestNote } from '../alarms/store'
import { w as alarmWords } from '../alarms/texts'
import { type DeskStore, useDesk } from '../desk'
import { labelOf } from '../feed'
import { Icon } from '../icons'
import { type Notice, type PineStore, usePine } from '../pine/store'
import { t } from '../strings'
import { sentenceOf } from './speech'
import { waysNow } from './settings'
import { w } from './words'

const hour = 3_600_000

interface Props { store: PineStore; desk: DeskStore; alarms: Alarms; onLook: (notice: Notice) => void }

/** What just came, on top of the charts. */
export function Notices({ store, desk, alarms, onLook }: Props) {
  const { notices, shown } = usePine(store)
  return (
    <div className="notices" role="log" aria-label={t.pine.alerts}>
      {notices.filter((n) => shown.includes(n.id)).map((n) => <One key={n.id} notice={n} desk={desk} alarms={alarms} onLook={() => { store.dismiss(n.id); onLook(n) }} onClose={() => store.dismiss(n.id)} />)}
    </div>
  )
}

function One({ notice: n, desk, alarms, onLook, onClose }: Omit<Props, 'store' | 'onLook'> & { notice: Notice; onLook: () => void; onClose: () => void }) {
  const { alarms: all, notify } = useDesk(desk)
  const alarm = all.find((a) => a.id === n.alarm)
  const [writing, setWriting] = useState(false)
  // As it was when it came.
  const [spoken] = useState(() => (waysNow(notify, n, new Date()).voice ? sentenceOf(n, notify.speech.style) : null))
  const note = alarm ? alarm.note : n.note
  const where = [n.symbol, n.timeframe && labelOf(n.timeframe)].filter(Boolean).join(' ')
  return (
    <div>
      <Icon name="bell" size={18} />
      <div>
        <p><b>{n.text}</b><small>{[where, n.detail ?? n.from].filter(Boolean).join(' · ')}</small></p>
        {spoken && <p className="aloud"><Icon name="volume-2" size={15} />{w.quote(spoken)}</p>}
        {note && !writing && <p className="aloud"><Icon name="sticky-note" size={15} /><span>{note}</span></p>}
        {writing && alarm && <textarea autoFocus rows={2} maxLength={longestNote} aria-label={alarmWords.noteLabel} defaultValue={note ?? ''} onBlur={(e) => { alarms.adjust(alarm.id, { note: e.target.value }); setWriting(false) }} />}
        <p className="actions">
          {n.symbol && <button className="second" onClick={onLook}>{t.alarms.look}</button>}
          {alarm && <button onClick={() => setWriting(true)}>{alarmWords.toastNote}</button>}
          {alarm?.on && <button onClick={() => { alarms.adjust(alarm.id, { mute: Date.now() + hour }); onClose() }}>{alarmWords.muteHour}</button>}
        </p>
      </div>
      <button className="icon" aria-label={t.pine.dismiss} title={t.pine.dismiss} onClick={onClose}><Icon name="x" size={16} /></button>
    </div>
  )
}
