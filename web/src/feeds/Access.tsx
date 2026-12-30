import { type FormEvent, type ReactNode, useId, useState } from 'react'
import { useModal } from '../away'
import { price } from '../format'
import { Icon } from '../icons'
import { live, useCell } from '../live'
import { type Checked, type Entered, feeds, type Problem, problemOf, useFeeds } from './store'
import { clock, dayAndClock, share, w } from './words'

type Tried = { checked: Checked } | { problem: Problem }

/** What a test found, one line for each question. */
function Findings({ tried, busy }: { tried: Tried | null; busy: boolean }) {
  const first = tried && 'checked' in tried ? tried.checked.reading.shares[0] : undefined
  const digits = useCell(live.quote(first?.symbol ?? ''))?.digits ?? 5
  if (busy) return <div className="findings" role="status"><p>{w.testing}</p></div>
  if (!tried) return null
  if ('problem' in tried) return <p className="note error" role="alert"><Icon name="triangle-alert" />{w.problems[tried.problem]}</p>
  const { price: bid, reading: { shares, missing, unknown } } = tried.checked
  const absent = [...missing, ...unknown]
  const line = (ok: boolean, name: string, said: string) => <li className={ok ? 'met' : ''}><Icon name={ok ? 'check' : 'minus'} size={15} width={2.5} /><span>{name}</span><small>{said}</small></li>
  return (
    <ul className="findings" role="status">
      {line(true, w.signIn, w.signedIn)}
      {line(bid !== null, w.price, bid !== null && first ? `${first.symbol}, ${price(bid, digits)}` : w.noPrice)}
      {line(first !== undefined, w.sentiment, first ? w.buyers(first.symbol, share(first.long)) : w.noShare)}
      {line(shares.length > 0, w.found, w.ofAll(shares.length, shares.length + absent.length, absent))}
    </ul>
  )
}

export function Connect({ symbols, onClose }: { symbols: string[]; onClose: () => void }) {
  const box = useModal('input')
  const [entered, setEntered] = useState<Entered>({ login: '', key: '', password: '' })
  const [tried, setTried] = useState<Tried | null>(null)
  const [busy, setBusy] = useState<'test' | 'connect' | null>(null)
  const [help, setHelp] = useState(false)
  const complete = entered.login.trim() !== '' && entered.key.trim() !== '' && entered.password !== ''
  const worked = tried !== null && 'checked' in tried
  const change = (field: keyof Entered) => (text: string) => {
    setEntered({ ...entered, [field]: text })
    // It was about something else.
    setTried(null)
  }
  const test = async () => {
    setBusy('test')
    setTried(await feeds.test(entered, symbols).then((checked) => ({ checked }), (e: unknown) => ({ problem: problemOf(e) })))
    setBusy(null)
  }
  const connect = async () => {
    setBusy('connect')
    try {
      await feeds.connect(entered)
      onClose()
    } catch (e) {
      setTried({ problem: problemOf(e) })
      setBusy(null)
    }
  }
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (!busy && complete) void (worked ? connect() : test())
  }
  return (
    <dialog ref={box} className="feed-access" aria-label={w.title} onCancel={onClose}>
      <form onSubmit={submit} autoComplete="off">
        <header><h1>{w.title}</h1><button type="button" className="icon" aria-label={w.close} title={w.close} onClick={onClose}><Icon name="x" size={18} /></button></header>
        <p className="muted">{w.intro}</p>
        <Field name={w.login} value={entered.login} onChange={change('login')} busy={busy !== null} />
        <div className="two">
          <Field name={w.key} secret value={entered.key} onChange={change('key')} busy={busy !== null} />
          <Field name={w.password} secret value={entered.password} onChange={change('password')} busy={busy !== null} />
        </div>
        <p className="about"><Icon name="info" size={14} />{w.passwordHint}</p>
        <p className="note framed"><Icon name="triangle-alert" />{w.warning}</p>
        {help && <div className="note help"><ol>{w.steps.map((s) => <li key={s}>{s}</li>)}</ol><p>{w.storage}</p></div>}
        <Findings tried={tried} busy={busy === 'test'} />
        <footer>
          <button type="button" className="link" aria-expanded={help} onClick={() => setHelp(!help)}>{w.how}</button>
          <span className="space" />
          <button type="button" onClick={onClose}>{w.cancel}</button>
          <button type="button" className="second" disabled={!complete || busy !== null} onClick={() => void test()}>{w.test}</button>
          <button className="primary" disabled={!worked || busy !== null} aria-busy={busy === 'connect'} title={busy === 'connect' ? w.connecting : undefined}>{w.connect}</button>
        </footer>
      </form>
    </dialog>
  )
}

function Field({ name, value, secret = false, busy, onChange }: { name: string; value: string; secret?: boolean; busy: boolean; onChange: (text: string) => void }) {
  const [shown, setShown] = useState(false)
  const id = useId()
  return (
    <div className="field">
      <label htmlFor={id}>{name}</label>
      <span className="in">
        <input id={id} type={secret && !shown ? 'password' : 'text'} autoComplete="off" spellCheck={false} maxLength={200} disabled={busy} value={value} onChange={(e) => onChange(e.target.value)} />
        {secret && <button type="button" aria-label={`${name}: ${w.show}`} title={w.show} aria-pressed={shown} onClick={() => setShown(!shown)}><Icon name={shown ? 'eye-off' : 'eye'} size={15} /></button>}
      </span>
    </div>
  )
}

export function Manage({ symbols, offset, onChange, onClose }: { symbols: string[]; offset: number; onChange: () => void; onClose: () => void }) {
  const box = useModal('.icon')
  const { view, mood } = useFeeds()
  const [removing, setRemoving] = useState(false)
  const [tried, setTried] = useState<Tried | null>(null)
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const capital = view?.capital
  if (!capital) return null
  const gone = capital.state === 'off'
  const failed = typeof capital.state === 'object' ? w.problems[capital.state.failed] : null
  const run = async (work: () => Promise<unknown>, said: string) => {
    setBusy(true)
    setProblem(null)
    try {
      await work()
      return true
    } catch {
      setProblem(said)
      return false
    } finally {
      setBusy(false)
    }
  }
  const test = () => run(async () => setTried(await feeds.test(null, symbols).then((checked) => ({ checked }), (e: unknown) => ({ problem: problemOf(e) }))), w.problems.unexpected)
  const remove = async () => {
    // It is no longer in use even if the key store refused.
    if (await run(() => feeds.remove(), w.notDeleted)) onClose()
    else setRemoving(false)
  }
  const found = mood.reading?.shares.map((s) => s.symbol) ?? []
  const pair = (name: string, value: ReactNode) => <div><dt>{name}</dt><dd>{value}</dd></div>
  return (
    <dialog ref={box} className="feed-access pair-of-two" aria-label="Capital.com" onCancel={(e) => { if (removing) { e.preventDefault(); setRemoving(false) } else onClose() }}>
      <section className="manage">
        <header><i className={gone ? '' : failed ? 'bad' : 'on'} /><h1>Capital.com</h1><button className="icon" aria-label={w.close} title={w.close} onClick={onClose}><Icon name="x" size={18} /></button></header>
        {!gone && (
          <>
            <dl>
              {pair(w.account, w.demo(capital.account ?? ''))}
              {capital.since !== null && pair(w.since, dayAndClock(capital.since, offset))}
              {pair(w.read, capital.read === null ? w.neverRead : `${clock(capital.read, offset)}, ${w.sentiment}`)}
              {pair(w.stored, <span title={capital.kept === 'system' ? w.storage : w.untilExitHint}>{capital.kept === 'system' ? w.inSystem : w.untilExit}</span>)}
            </dl>
            {capital.kept === 'untilExit' && <p className="note"><Icon name="info" />{w.untilExitHint}</p>}
            {failed && !tried && <p className="note error" role="alert"><Icon name="triangle-alert" />{failed}</p>}
            <hr />
            <h2>{w.use}</h2>
            <label className="option">
              <span>{w.sentiment}<small>{w.sentimentOf(found.slice(0, 2), Math.max(0, found.length - 2))}</small></span>
              <input type="checkbox" role="switch" checked={capital.sentiment} disabled={busy} onChange={(e) => void run(() => feeds.turn(e.target.checked), w.problems.locked)} />
            </label>
            <Findings tried={tried} busy={false} />
          </>
        )}
        {problem && <p className="note error" role="alert"><Icon name="triangle-alert" />{problem}</p>}
        <hr />
        <footer>
          {gone ? <><span className="space" /><button className="second" onClick={onClose}>{w.close}</button></> : (
            <>
              <button className="second danger" disabled={busy} onClick={() => setRemoving(true)}>{w.remove}</button>
              <span className="space" />
              <button className="second" disabled={busy} onClick={onChange}>{w.change}</button>
              <button className="second" disabled={busy} onClick={() => void test()}>{w.test}</button>
            </>
          )}
        </footer>
      </section>
      {removing && (
        <section className="remove" role="alertdialog" aria-label={w.removeAsk}>
          <h2>{w.removeAsk}</h2>
          <p className="muted">{w.removeText}</p>
          <ul><li><Icon name="pause" size={14} />{w.removeCard}</li></ul>
          <p className="hint">{w.removeHint}</p>
          <footer><button autoFocus onClick={() => setRemoving(false)}>{w.cancel}</button><button className="bad" disabled={busy} onClick={() => void remove()}>{w.remove}</button></footer>
        </section>
      )}
    </dialog>
  )
}
