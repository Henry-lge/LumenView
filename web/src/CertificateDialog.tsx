import { locale } from './lang'
import { useEffect, useRef, useState } from 'react'
import type { Certificate } from './api'
import { Icon } from './icons'
import { t } from './strings'

export function CertificateDialog({ cert, onTrust, onCancel }: { cert: Certificate; onTrust: () => void; onCancel: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [checked, setChecked] = useState(false)
  useEffect(() => dialog.current?.showModal(), [])

  const names = cert.validFor?.join(', ')
  const rows = [
    [t.certServer, cert.server],
    [t.certAddress, cert.address],
    [t.certSubject, cert.subject],
    [t.certIssuer, cert.issuer],
    [t.certVouched, names ? t.certVouchedFor(names) : t.certNotVouched],
    [t.certValid, new Date(cert.notAfter).toLocaleDateString(locale, { dateStyle: 'long' })],
  ]
  return (
    <dialog ref={dialog} className={`certificate ${cert.changed ? 'changed' : ''}`} aria-labelledby="cert-title" onCancel={onCancel}>
      <h1 id="cert-title"><Icon name="shield" size={24} />{cert.changed ? t.certChangedTitle : t.certUnknownTitle}</h1>
      <p>{cert.changed ? t.certChanged : names ? t.certNamed(names) : t.certUnknown}</p>
      <dl>
        {rows.map(([name, value]) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      <h2>{t.certFingerprint}</h2>
      <code className="fingerprint">{cert.sha256.toUpperCase().match(/../g)?.map((x, i) => <span key={i}>{x}</span>)}</code>
      <p className="note"><Icon name="lock" />{cert.changed ? t.certChangedUnsent : t.certUnsent}</p>
      {cert.changed && (
        <label className="check">
          <input type="checkbox" checked={checked} onChange={(e) => setChecked(e.target.checked)} />
          {t.certCheck}
        </label>
      )}
      <footer>
        <button type="button" autoFocus onClick={onCancel}>{t.cancel}</button>
        <button type="button" className="primary" disabled={cert.changed && !checked} onClick={onTrust}>{t.certTrust}</button>
      </footer>
    </dialog>
  )
}
