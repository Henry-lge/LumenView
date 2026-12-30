import { createContext, type ReactNode, useContext, useId, useState } from 'react'
import { Icon } from '../icons'
import { w } from './words'

/** What the page gives to each card. */
export interface CardFrame {
  title: string
  open: boolean
  toggle: () => void
  /** The button for its menu. */
  menu: ReactNode
  /** Takes the card out of the view. */
  remove?: () => void
}

export const Frame = createContext<CardFrame>({ title: '', open: true, toggle: () => {}, menu: null })

export type Tone = '' | 'red' | 'yellow' | 'blue'

/** What a card explains right now, and how a badge changes that. Only cards have it. */
const Why = createContext<{ why: string | null; explain: (why: string | null) => void } | null>(null)

/** Beside the title: where the values come from, or what state they are in. `hint` tells why, in a card also with a click. */
export function Badge({ children, tone = '', hint }: { children: ReactNode; tone?: Tone; hint?: string }) {
  const card = useContext(Why)
  if (!hint || !card) return <em className={`badge ${tone}`} title={hint}>{children}</em>
  const open = card.why === hint
  return <button type="button" className={`badge ${tone}`} title={hint} aria-expanded={open} onClick={() => card.explain(open ? null : hint)}>{children}</button>
}

interface Props {
  /** One sentence that is enough for a decision. */
  says?: string
  light?: Tone
  badge?: ReactNode
  hint?: string
  /** What the sentence rests on. Only there while the card is unfolded. */
  children?: ReactNode
}

/** How every card looks. Its title and menu come from the page. */
export function Card({ says, light = '', badge, hint, children }: Props) {
  const { title, open, toggle, menu } = useContext(Frame)
  const id = useId()
  const [why, explain] = useState<string | null>(null)
  return (
    <section className={`analysis-card ${open ? 'open' : ''}`} aria-label={title}>
      <header>
        <h2><button aria-expanded={open} aria-controls={id} title={hint} onClick={toggle}>{title}</button></h2>
        <Why value={{ why, explain }}>{badge}</Why>
        <span className="space" />
        {menu}
        <button className="fold" tabIndex={-1} aria-hidden onClick={toggle}><Icon name={open ? 'chevron-up' : 'chevron-down'} size={14} /></button>
      </header>
      {says && <p className={`says ${light}`} onClick={toggle}>{says}</p>}
      {why && <p className="card-note why" role="status"><Icon name="info" size={14} />{why}</p>}
      <div id={id} hidden={!open}>{open && children}</div>
    </section>
  )
}

/** What the broker does not have. Nothing will change that, so the card can go. */
export function Missing({ children }: { children: ReactNode }) {
  const { remove } = useContext(Frame)
  return <div className="missing"><Icon name="ban" size={16} /><p>{children}</p>{remove && <button type="button" className="link" onClick={remove}>{w.removeCard}</button>}</div>
}

/** While the first answer is on its way. */
export const Loading = ({ text = w.loading }: { text?: string }) => (
  <div className="loading" role="status">{[62, 100, 88, 94].map((n) => <i key={n} style={{ width: `${n}%` }} />)}<p className="hint">{text}</p></div>
)
