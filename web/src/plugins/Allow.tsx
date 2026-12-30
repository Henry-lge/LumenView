import { useState } from 'react'
import { useModal } from '../away'
import { Icon } from '../icons'
import { t } from '../strings'
import type { Right } from './types'
import { explain, w } from './words'

const a = w.allow

interface Props {
  kind: 'install' | 'turnOn' | 'update'
  of: { title: string; version: string; author: string; license: string; rights: readonly Right[]; card?: boolean; draws?: boolean }
  /** What an earlier version was allowed. The rest is new. */
  before?: readonly Right[]
  onSource: () => void
  /** Only after a click of the user. */
  onAllow: (rights: Right[]) => Promise<void>
  onClose: () => void
}

/** What a plugin may see. Asks before each first run, also after its file changed. */
export function AllowDialog({ kind, of, before, onSource, onAllow, onClose }: Props) {
  const box = useModal('.cancel')
  // Nothing more than candles is given without a click on it.
  const [given, setGiven] = useState<Right[]>(() => of.rights.filter((r) => r === 'candles' || before?.includes(r)))
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const go = () => {
    setBusy(true)
    setProblem(null)
    onAllow(given).then(onClose, (err: unknown) => {
      setProblem(err instanceof Error && err.message.includes(' ') ? err.message : explain(err))
      setBusy(false)
    })
  }
  return (
    <dialog ref={box} className="allow" aria-labelledby="allow-title" onCancel={(e) => { e.stopPropagation(); onClose() }}>
      <header>
        <h1 id="allow-title">{a[kind](of.title)}</h1>
        <button className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={18} /></button>
      </header>
      <p className="facts">
        <span>{a.version(of.version)}</span>{of.author && <span>{a.by(of.author)}</span>}{of.license && <span>{a.license(of.license)}</span>}
        <button className="link" onClick={onSource}>{a.source}</button>
      </p>
      <hr />
      <h3>{a.wants}</h3>
      <ul>
        {of.rights.map((r) => (
          <li key={r}>
            <label>
              <input type="checkbox" checked={given.includes(r)} disabled={r === 'candles'} onChange={(e) => setGiven(e.target.checked ? [...given, r] : given.filter((x) => x !== r))} />
              <span>{r === 'candles' && of.draws === false ? a.readsOnly : a.rights[r][0]}{before && !before.includes(r) && <em>{a.more}</em>}<small>{a.rights[r][1]}</small></span>
            </label>
          </li>
        ))}
        {of.card && <li><label><input type="checkbox" checked disabled /><span>{a.card[0]}<small>{a.card[1]}</small></span></label></li>}
      </ul>
      <hr />
      <h3>{a.never}</h3>
      <ul>{a.nevers.map(([name, hint]) => <li key={name}><Icon name="ban" size={17} /><span>{name}<small>{hint}</small></span></li>)}</ul>
      <p className="note warn"><Icon name="triangle-alert" />{a.foreign}</p>
      {problem && <p className="error" role="alert">{problem}</p>}
      <footer>
        <button className="cancel" onClick={onClose}>{a.cancel}</button>
        <button className="primary" disabled={busy} onClick={go}>{kind === 'install' ? a.doInstall : kind === 'update' ? a.doUpdate : a.doTurnOn}</button>
      </footer>
    </dialog>
  )
}
