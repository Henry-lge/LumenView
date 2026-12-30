import { useEffect, useRef, useState, type FormEvent } from 'react'
import { api, ApiError, codeOf, type Broker, type Certificate, type ErrorCode, type KnownAccount, type State } from './api'
import { nextAccount } from './accounts'
import { Backdrop } from './Backdrop'
import { CertificateDialog } from './CertificateDialog'
import { Icon } from './icons'
import { Licenses } from './Licenses'
import { t } from './strings'

export function Login({ state, lastServer, envProblem }: { state: State; lastServer: string; envProblem: boolean }) {
  // Chosen in the menu of the account that was left.
  const [known, setKnown] = useState<KnownAccount | null>(() => nextAccount.value)
  const [accounts, setAccounts] = useState<KnownAccount[]>([])
  const [remember, setRemember] = useState(true)
  const [server, setServer] = useState(known?.server ?? lastServer)
  const [error, setError] = useState<ErrorCode | null>(null)
  const [invalid, setInvalid] = useState(false)
  const [busy, setBusy] = useState(false)
  const [shown, setShown] = useState(false)
  const [licenses, setLicenses] = useState(false)
  const [cert, setCert] = useState<Certificate | null>(null)
  const account = useRef<HTMLInputElement>(null)
  // Uncontrolled, so that the password never enters React's state.
  const password = useRef<HTMLInputElement>(null)

  const forget = () => {
    if (password.current) password.current.value = ''
    setShown(false)
  }
  useEffect(() => forget, [])
  useEffect(() => {
    nextAccount.set(null)
    api.accounts().then(setAccounts, () => {})
    if (known) password.current?.focus()
  }, [])

  async function login() {
    const number = account.current?.value.trim() ?? ''
    if (!known && !/^\d{1,15}$/.test(number)) {
      setInvalid(true)
      account.current?.focus()
      return
    }
    setInvalid(false)
    setError(null)
    setBusy(true)
    try {
      const secret = password.current?.value ?? ''
      await (known ? api.loginKnown(known.id, secret) : api.login(server, Number(number), secret, remember))
      forget()
    } catch (err) {
      if (err instanceof ApiError && err.certificate) {
        // The password stays in its field until the user decides.
        setCert(err.certificate)
      } else {
        forget()
        setError(codeOf(err))
      }
    } finally {
      setBusy(false)
    }
  }

  async function trust(c: Certificate) {
    setCert(null)
    setBusy(true)
    try {
      await api.trust(c.server, c.sha256)
    } catch (err) {
      setBusy(false)
      forget()
      setError(codeOf(err))
      return
    }
    await login()
  }

  function submit(e: FormEvent) {
    e.preventDefault()
    if (!busy) void login()
  }

  function pick(name: string) {
    setKnown(null)
    setServer(name)
    setError(null)
    // The list with the focus is gone after this.
    if (name) setTimeout(() => account.current?.focus())
  }

  function choose(a: KnownAccount) {
    forget()
    setKnown(a)
    setServer(a.server)
    setError(null)
    setTimeout(() => password.current?.focus())
  }

  async function remove(a: KnownAccount) {
    try {
      await api.forgetAccount(a.id)
      setAccounts((all) => all.filter((x) => x.id !== a.id))
      if (known?.id === a.id) setKnown(null)
    } catch (err) {
      setError(codeOf(err))
    }
  }

  async function trustForEnv(c: Certificate) {
    setBusy(true)
    try {
      await api.trust(c.server, c.sha256)
      await api.loginFromEnv()
    } catch {
      // The program reports the reason in its state.
    } finally {
      setBusy(false)
    }
  }

  const envError = state.fromEnv && !state.certificate ? state.error : undefined
  const working = busy || state.phase === 'connecting'
  const problem = error ? t.errors[error] : envError && `${t.envFailed} ${t.errors[envError]}`
  return (
    <>
      <main className="login">
        <Backdrop />
        <form className="card" onSubmit={submit} autoComplete="off">
          <p className="brand"><span><Icon name="chart-candlestick" size={17} width={2} /></span>{t.appName}</p>
          <div>
            <h1>{t.loginTitle}</h1>
            <p>{t.loginHint}</p>
          </div>
          {accounts.length > 0 && (
            <div className="field known">
              <span>{t.accounts.known}</span>
              <ul>
                {accounts.map((a) => (
                  <li key={a.id}>
                    <button type="button" aria-pressed={known?.id === a.id} disabled={working} onClick={() => choose(a)}><strong>{a.server}</strong><small>{t.accounts.number(a.ending)}</small></button>
                    <button type="button" className="icon" disabled={working} aria-label={t.accounts.forget(a.server, a.ending)} title={t.accounts.forget(a.server, a.ending)} onClick={() => void remove(a)}><Icon name="x" size={14} /></button>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {known ? <button type="button" className="link" disabled={working} onClick={() => pick('')}>{t.accounts.other}</button> : <ServerPicker server={server} onPick={pick} disabled={working} />}
          <label hidden={!server || known !== null}>
            <span>{t.account}</span>
            <input ref={account} name="account" inputMode="numeric" autoComplete="off" required={known === null} disabled={working} aria-invalid={invalid} />
          </label>
          {invalid && <p className="error" role="alert">{t.accountInvalid}</p>}
          <div className="field" hidden={!server}>
            <label htmlFor="password">
              <span>{t.password}</span>
            </label>
            <span className="in">
              <input
                ref={password} id="password" name="password" type={shown ? 'text' : 'password'} autoComplete="off" spellCheck={false} required
                disabled={working} aria-invalid={error === 'auth'}
              />
              <button type="button" aria-label={t.showPassword} title={t.showPassword} aria-pressed={shown} disabled={working} onClick={() => setShown(!shown)}>
                <Icon name={shown ? 'eye-off' : 'eye'} />
              </button>
            </span>
          </div>
          {!known && server && <label className="check"><input type="checkbox" checked={remember} disabled={working} onChange={(e) => setRemember(e.target.checked)} /><span>{t.accounts.remember}<small>{t.accounts.rememberHint}</small></span></label>}
          {envProblem && <p className="note"><Icon name="info" />{t.envProblem}</p>}
          {problem && <p className="note error" role="alert"><Icon name="triangle-alert" />{problem}</p>}
          <button className="primary" hidden={!server} disabled={working || !server}>
            {working ? (state.fromEnv ? t.envLoggingIn : t.loggingIn) : problem ? t.loginRetry : t.login}
          </button>
          <p className="hint with-icon" hidden={!server}><Icon name="lock" size={14} />{t.passwordHint}</p>
        </form>
        {state.certificate && !busy && (
          <CertificateDialog
            cert={state.certificate}
            onTrust={() => void trustForEnv(state.certificate!)}
            onCancel={() => void api.logout()}
          />
        )}
        {cert && (
          <CertificateDialog
            cert={cert}
            onTrust={() => void trust(cert)}
            onCancel={() => {
              setCert(null)
              forget()
            }}
          />
        )}
      </main>
      <footer className="statusbar">
        <span>{working ? t.loggingIn : t.loggedOut} · {t.ordersGo}</span>
        <button onClick={() => setLicenses(true)}>{t.licenses}</button>
        {licenses && <Licenses onClose={() => setLicenses(false)} />}
      </footer>
    </>
  )
}

function ServerPicker({ server, onPick, disabled }: { server: string; onPick: (s: string) => void; disabled: boolean }) {
  const [query, setQuery] = useState('')
  const [found, setFound] = useState<Broker[] | null>(null)
  const [error, setError] = useState<ErrorCode | null>(null)
  const input = useRef<HTMLInputElement>(null)
  const text = query.trim()

  useEffect(() => {
    setFound(null)
    setError(null)
    if (text.length < 2) return
    let current = true
    const timer = setTimeout(() => {
      api.search(text).then(
        (r) => current && setFound(r),
        (err) => current && setError(codeOf(err)),
      )
    }, 350)
    return () => {
      current = false
      clearTimeout(timer)
    }
  }, [text])

  if (server) {
    return (
      <div className="field">
        <span>{t.broker}</span>
        <div className="picked">
          <strong>{server}</strong>
          <button type="button" className="link" disabled={disabled} onClick={() => onPick('')}>{t.serverChange}</button>
        </div>
      </div>
    )
  }
  const clear = () => {
    setQuery('')
    input.current?.focus()
  }
  const brokers = found?.filter((b) => b.servers?.length) ?? []
  return (
    <div className="field">
      <label htmlFor="broker">
        <span>{t.broker}</span>
      </label>
      <span className="in">
        <Icon name="search" size={15} />
        <input
          ref={input}
          id="broker"
          autoFocus
          value={query}
          placeholder={t.brokerPlaceholder}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== 'Enter') return
            e.preventDefault()
            const all = brokers.flatMap((b) => b.servers ?? [])
            const exact = all.find((s) => s.toLowerCase() === text.toLowerCase())
            if (exact ?? (all.length === 1 && all[0])) onPick(exact ?? all[0]!)
          }}
        />
        {query && <button type="button" aria-label={t.clearSearch} title={t.clearSearch} onClick={clear}><Icon name="x" size={15} /></button>}
      </span>
      {text.length >= 2 && (
        <div className="results" aria-live="polite">
          {error ? (
            <p className="error">{t.errors[error]}</p>
          ) : !found ? (
            <p>{t.searching}</p>
          ) : brokers.length === 0 ? (
            <p>{t.noBroker}</p>
          ) : (
            brokers.map((b) => (
              <section key={b.company}>
                <h2>{b.company}</h2>
                {b.servers!.map((s) => (
                  <button type="button" key={s} onClick={() => onPick(s)}>{s}</button>
                ))}
              </section>
            ))
          )}
        </div>
      )}
      <p className="hint">{t.brokerHint}</p>
    </div>
  )
}
