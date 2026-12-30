import { type FormEvent, useCallback, useEffect, useState } from 'react'
import { Icon } from '../icons'
import { w as words } from '../notify/words'
import { OptionHead } from '../OptionHead'
import { live } from '../live'
import { t } from '../strings'
import { phone, type Last, type Problem, problemOf, type Receivers } from './phone'
import { endText, w } from './words'

const p = w.phone
const every = 3000

/** Where notices go besides this window. Only the user can change it. */
export function ReceiversPage({ open, onBack }: { open: boolean; onBack: () => void }) {
  const [now, setNow] = useState<Receivers | null>(null)
  const [problem, setProblem] = useState<Problem | 'program' | null>(null)
  const [token, setToken] = useState('')
  const [url, setUrl] = useState('')
  const [busy, setBusy] = useState(false)

  const read = useCallback(() => phone.state().then(setNow, () => setProblem('program')), [])
  useEffect(() => {
    if (!open) return
    void read()
    const timer = setInterval(read, every)
    return () => clearInterval(timer)
  }, [open, read])

  // The bot learns who to write to from the first message to it.
  const code = now?.telegram?.code ?? null
  useEffect(() => {
    if (!open || code === null) return
    let ended = false
    void (async () => {
      while (!ended) {
        const found = await phone.pair().then((is) => { if (!ended) setProblem(null); return is }, (err: unknown) => { if (!ended) setProblem(problemOf(err)); return null })
        if (ended) return
        if (found) return void read()
        if (found === null) await new Promise((r) => setTimeout(r, every))
      }
    })()
    return () => void (ended = true)
  }, [open, code, read])

  const run = async (what: () => Promise<unknown>, done = () => {}) => {
    setBusy(true)
    setProblem(null)
    try {
      await what()
      done()
    } catch (err) {
      setProblem(problemOf(err))
    }
    await read()
    setBusy(false)
  }
  const submit = (what: () => Promise<unknown>, done: () => void) => (e: FormEvent) => {
    e.preventDefault()
    void run(what, done)
  }
  const receiver = (id: string, name: string, on: boolean, last: Last | null) => (
    <Receiver key={id} id={id} name={name} on={on} last={last} busy={busy} onTurn={(next) => void run(() => phone.turn(id, next))} onRemove={() => void run(() => phone.remove(id))} onTested={read} />
  )
  const bot = now?.telegram ?? null
  return (
    <div className="scroll receivers">
      <OptionHead><button className="second small" onClick={onBack}>{words.back}</button></OptionHead>
      <p className="intro">{p.intro}</p>
      {problem && <p className="error" role="alert">{p.problems[problem]}</p>}
      <h3>{p.telegram}</h3>
      {now && !bot && (
        <form onSubmit={submit(() => phone.setBot(token.trim()), () => setToken(''))}>
          <p className="hint">{p.steps}</p>
          <div className="line">
            <input type="password" autoComplete="off" aria-label={p.token} placeholder={p.token} value={token} onChange={(e) => setToken(e.target.value)} />
            <button className="primary" disabled={busy || token.trim() === ''}>{p.connect}</button>
          </div>
        </form>
      )}
      {bot && bot.chat === null && (
        <div className="pairing">
          <p>{p.pair(bot.name)}</p>
          <p className="line">
            <a className="second" href={`https://t.me/${bot.name}?start=${bot.code}`} target="_blank" rel="noreferrer">{p.open}</a>
            <button className="icon" aria-label={p.remove(p.telegram)} title={p.remove(p.telegram)} disabled={busy} onClick={() => void run(() => phone.remove('telegram'))}><Icon name="trash-2" /></button>
          </p>
          <p className="hint">{p.code} <code>/start {bot.code}</code></p>
          <p className="hint" role="status">{p.waiting}</p>
        </div>
      )}
      {bot && bot.chat !== null && receiver('telegram', p.to(bot.name, bot.chat), bot.on, bot.last)}
      <h3>{p.webhooks}</h3>
      {now?.webhooks.map((h) => receiver(h.id, h.host, h.on, h.last))}
      <form onSubmit={submit(() => phone.addWebhook(url.trim()), () => setUrl(''))}>
        <p className="hint">{p.webhookHint}</p>
        <div className="line">
          <input type="url" autoComplete="off" aria-label={p.address} placeholder="https://" value={url} onChange={(e) => setUrl(e.target.value)} />
          <button className="second" disabled={busy || url.trim() === ''}>{p.add}</button>
        </div>
      </form>
    </div>
  )
}

interface ReceiverProps { id: string; name: string; on: boolean; last: Last | null; busy: boolean; onTurn: (on: boolean) => void; onRemove: () => void; onTested: () => void }

function Receiver({ id, name, on, last, busy, onTurn, onRemove, onTested }: ReceiverProps) {
  const [test, setTest] = useState<'running' | 'arrived' | Problem | 'program' | null>(null)
  const send = async () => {
    setTest('running')
    const time = Date.now() + (live.state.value?.clockOffset ?? 0) * 1000
    setTest(await phone.test(id, { from: t.alarms.title, symbol: 'LumenView', text: p.testText, time }).then(() => 'arrived' as const, problemOf))
    onTested()
  }
  const said = test === 'running' ? p.testing : test === 'arrived' ? p.arrived : test ? p.problems[test]
    : last === null ? p.never : last.problem ? p.problems[last.problem] : p.last(endText(last.at))
  const bad = test ? test !== 'running' && test !== 'arrived' : !!last?.problem
  return (
    <div className="option">
      <span>{name}<small className={bad ? 'error' : ''} role="status">{said}</small></span>
      <button className="second" disabled={busy || test === 'running'} onClick={() => void send()}>{p.test}</button>
      <button className="icon" aria-label={p.remove(name)} title={p.remove(name)} disabled={busy} onClick={onRemove}><Icon name="trash-2" /></button>
      <input type="checkbox" role="switch" checked={on} disabled={busy} aria-label={name} onChange={(e) => onTurn(e.target.checked)} />
    </div>
  )
}
