import { type ReactNode, useEffect, useState } from 'react'
import { Icon } from '../icons'
import { live, useCell } from '../live'
import { Connect, Manage } from './Access'
import './feeds.css'
import { type Abilities, feeds, useFeeds } from './store'
import { clock, w } from './words'

/** The tab "Quellen" of the options. `symbols`: what a test looks for. `children`: the sources nobody needs an access for. */
export function SourcesPage({ symbols, children }: { symbols: string[]; children?: ReactNode }) {
  const { view } = useFeeds()
  const state = useCell(live.state)
  const [dialog, setDialog] = useState<'connect' | 'manage' | null>(null)
  useEffect(() => void feeds.read().catch(() => {}), [])
  if (!view) return null
  const offset = state?.clockOffset ?? 0
  const online = state?.phase === 'online'
  const { capital, waiting } = view
  const connected = capital.state !== 'off'
  const failed = typeof capital.state === 'object' ? w.problems[capital.state.failed] : null
  const said = waiting ? w.opening : !connected ? w.offer : failed ?? `${w.readOnly} ${capital.read ? w.asOf(clock(capital.read, offset)) : w.neverRead}`
  return (
    <>
      <div className="scroll feeds">
        <section>
          <table>
            <thead><tr><th><h3>{w.prices}</h3></th>{Object.values(w.columns).map((c) => <th key={c} scope="col">{c}</th>)}<th /></tr></thead>
            <tbody>
              <Row name={state?.server || w.broker} said={online ? w.brokerOn : w.brokerOff} on={online} can={view.mt5} />
              <Row name="Capital.com" said={said} on={connected && !failed} bad={failed !== null} can={capital.abilities}>
                <button className={connected ? 'second' : 'primary'} disabled={waiting} onClick={() => setDialog(connected ? 'manage' : 'connect')}>{connected ? w.manage : w.connect}</button>
              </Row>
            </tbody>
          </table>
        </section>
        {children}
        <section className="later">
          <h3>{w.later}</h3>
          <p>{w.laterNames.map((n) => <span key={n}>{n}</span>)}<small>{w.laterHint}</small></p>
        </section>
      </div>
      <footer><span className="hint">{w.unlocks}</span></footer>
      {dialog === 'connect' && <Connect symbols={symbols} onClose={() => setDialog(null)} />}
      {dialog === 'manage' && <Manage symbols={symbols} offset={offset} onChange={() => setDialog('connect')} onClose={() => setDialog(null)} />}
    </>
  )
}

function Row({ name, said, on, bad = false, can, children }: { name: string; said: string; on: boolean; bad?: boolean; can: Abilities; children?: ReactNode }) {
  const support = (s: Abilities['quotes']) => (s === 'yes' ? <Yes /> : s === 'no' ? <No /> : w.unchecked)
  const volume = { no: <No />, ticks: w.ticks, traded: w.traded, unclear: w.unclear }[can.volume]
  const book = can.book === 'no' ? <No /> : can.book === 'unmeasured' ? w.perSymbol : w.levels(can.book.levels)
  // Prices tell a direction, so there is always an estimate with them.
  const sides = can.sides === 'yes' ? w.real : can.quotes === 'yes' ? w.guess : support(can.sides)
  return (
    <tr>
      <th scope="row"><i className={on ? 'on' : bad ? 'bad' : ''} /><span>{name}<small className={bad ? 'error' : undefined}>{said}</small></span></th>
      {[support(can.quotes), volume, book, support(can.orders), sides, support(can.sentiment)].map((c, i) => <td key={i}>{c}</td>)}
      <td>{children}</td>
    </tr>
  )
}

const Yes = () => <><Icon name="check" width={2.5} /><span className="sr-only">{w.yes}</span></>
const No = () => <><span className="none" aria-hidden>–</span><span className="sr-only">{w.no}</span></>
