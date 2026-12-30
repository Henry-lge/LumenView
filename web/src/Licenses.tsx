import { useEffect, useState } from 'react'
import { useModal } from './away'
import { t } from './strings'

/** The licenses of everything in the program. */
export function LicenseText() {
  const [text, setText] = useState('…')
  useEffect(() => void fetch('/licenses.txt').then((r) => r.text()).then(setText, () => setText('–')), [])
  return <pre tabIndex={0} aria-label={t.licenses}>{text}</pre>
}

export function Licenses({ onClose }: { onClose: () => void }) {
  const dialog = useModal('footer button')
  return (
    <dialog ref={dialog} className="text" aria-labelledby="licenses-title" onCancel={onClose}>
      <h1 id="licenses-title">{t.licenses}</h1>
      <LicenseText />
      <footer><button onClick={onClose}>{t.closeDialog}</button></footer>
    </dialog>
  )
}
