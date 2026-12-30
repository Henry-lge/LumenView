import { useState } from 'react'
import { useModal } from './away'
import { Icon } from './icons'
import { pick } from './lang'

export const riskWords = pick({
  title: 'Bevor du loslegst',
  about: ['LumenView ist ein Werkzeug und ', 'keine Anlageberatung', '. Setups, Werte und Antworten der KI können falsch sein.'],
  points: [
    'Du kannst dein ganzes Geld verlieren, mit Hebel sehr schnell.', 'Vergangene Ergebnisse sagen nichts über künftige.',
    'Du entscheidest über jeden Trade selbst und trägst das Risiko.', 'LumenView ist freie Software ohne Garantie und gehört zu keinem Broker.',
  ],
  read: 'Ich habe das gelesen',
  where: 'Steht auch unter Optionen, Über LumenView',
  next: 'Weiter',
}, {
  title: 'Before you start',
  about: ['LumenView is a tool and ', 'not investment advice', '. Setups, values and answers of the AI can be wrong.'],
  points: [
    'You can lose all your money, very quickly with leverage.', 'Past results say nothing about future ones.',
    'You decide on every trade yourself and carry the risk.', 'LumenView is free software without any warranty and belongs to no broker.',
  ],
  read: 'I have read this',
  where: 'Also in the options, About LumenView',
  next: 'Continue',
})
const w = riskWords

export function RiskText() {
  return (
    <>
      <p className="lead">{w.about[0]}<b>{w.about[1]}</b>{w.about[2]}</p>
      <ul>{w.points.map((x) => <li key={x}><Icon name="minus" />{x}</li>)}</ul>
    </>
  )
}

/** Before the first use. Only the user can say that it was read. */
export function RiskNotice({ onRead }: { onRead: () => void }) {
  const box = useModal('input')
  const [read, setRead] = useState(false)
  return (
    <dialog ref={box} className="risk-notice" aria-label={w.title} onCancel={(e) => e.preventDefault()}>
      <h1><Icon name="triangle-alert" size={24} />{w.title}</h1>
      <RiskText />
      <hr />
      <label className="check"><input type="checkbox" checked={read} onChange={(e) => setRead(e.target.checked)} />{w.read}</label>
      <footer><span className="hint">{w.where}</span><button className="primary" disabled={!read} onClick={onRead}>{w.next}</button></footer>
    </dialog>
  )
}
