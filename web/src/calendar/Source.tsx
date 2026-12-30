import { useState } from 'react'
import { useModal } from '../away'
import { Icon } from '../icons'
import { calendar } from '.'
import { type Source, sourceNames, terms } from './news'
import { w } from './words'

/** What the user has to know about a source before it is turned on. */
function About({ source }: { source: Source }) {
  return (
    <>
      <p>{w.about[source]}</p>
      <p>{w.termsHint(sourceNames[source])} <a className="link" href={terms[source]} target="_blank" rel="noreferrer">{w.terms}</a></p>
    </>
  )
}

/** Turns one on, or all off, and tells if that failed. */
function useChoice(): [boolean, (source: Source | null) => void] {
  const [failed, setFailed] = useState(false)
  return [failed, (source) => {
    setFailed(false)
    void calendar.choose(source).catch(() => setFailed(true))
  }]
}

/** In place of the list, as long as there is no source. */
export function Sources() {
  const [failed, choose] = useChoice()
  return (
    <div className="scroll sources">
      <Icon name="calendar" size={28} width={1.5} />
      <strong>{w.off}</strong>
      <p>{w.offHint}</p>
      {(Object.keys(sourceNames) as Source[]).map((x) => (
        <section key={x}>
          <h2>{sourceNames[x]}</h2>
          <About source={x} />
          <button className="primary" onClick={() => choose(x)}>{w.turnOn}</button>
        </section>
      ))}
      {failed && <p className="error" role="alert">{w.unsaved}</p>}
    </div>
  )
}

/** Once, for those who had the calendar before it was a choice. */
export function SourceQuestion() {
  const [later, setLater] = useState(false)
  const box = useModal('.primary')
  const [failed, choose] = useChoice()
  if (later) return null
  return (
    <dialog ref={box} className="settings source-question" aria-labelledby="source-question" onCancel={() => setLater(true)}>
      <h1 id="source-question">{w.ask}</h1>
      <p>{w.askHint}</p>
      <About source="forexFactory" />
      <p>{w.offHint}</p>
      {failed && <p className="error" role="alert">{w.unsaved}</p>}
      <footer>
        <button type="button" onClick={() => choose(null)}>{w.turnOff}</button>
        <button type="button" className="primary" onClick={() => choose('forexFactory')}>{w.keep}</button>
      </footer>
    </dialog>
  )
}
