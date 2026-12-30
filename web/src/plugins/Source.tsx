import { useState } from 'react'
import { useModal } from '../away'
import { Icon } from '../icons'
import { t } from '../strings'
import { explain, w } from './words'

/** The text of a plugin. Without `onSave` only to read. */
export function SourceDialog({ title, source, line = 0, onSave, onClose }: { title: string; source: string; line?: number; onSave?: (source: string) => Promise<void>; onClose: () => void }) {
  const box = useModal('textarea')
  const [text, setText] = useState(source)
  const [problem, setProblem] = useState<string | null>(null)
  const place = (field: HTMLTextAreaElement | null) => {
    if (!field || line < 1) return
    const start = source.split('\n').slice(0, line - 1).reduce((sum, l) => sum + l.length + 1, 0)
    field.setSelectionRange(start, start + (source.split('\n')[line - 1]?.length ?? 0))
    field.scrollTop = Math.max(0, line - 6) * 20
  }
  const [field] = useState(() => {
    let done = false
    return (x: HTMLTextAreaElement | null) => { if (x && !done) { done = true; place(x) } }
  })
  return (
    <dialog ref={box} className="source" aria-label={title} onCancel={(e) => { e.stopPropagation(); onClose() }}>
      <header>
        <h1>{title}</h1>
        <button className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={18} /></button>
      </header>
      <textarea ref={field} aria-label={w.editor.text} spellCheck={false} readOnly={!onSave} value={text} onChange={(e) => setText(e.target.value)} />
      {problem && <p className="error" role="alert">{problem}</p>}
      <footer>
        {onSave && <span className="hint">{w.editor.hint}</span>}
        <button onClick={onClose}>{w.editor.close}</button>
        {onSave && <button className="primary" disabled={text === source} onClick={() => onSave(text).then(onClose, (err: unknown) => setProblem(explain(err)))}>{w.editor.save}</button>}
      </footer>
    </dialog>
  )
}
