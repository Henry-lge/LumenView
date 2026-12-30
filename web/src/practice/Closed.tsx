import { locale } from '../lang'
import type { SymbolInfo } from '../api'
import { lots, money, percent, price, serverClock, signed } from '../format'
import { useCell } from '../live'
import { t } from '../strings'
import { statsOf } from './stats'
import { venue } from './venue'

const at = (time: number) => `${new Date(time * 1000).toLocaleDateString(locale, { timeZone: 'UTC', day: '2-digit', month: '2-digit', year: '2-digit' })} ${serverClock(time)}`
const color = (x: number) => (x > 0 ? 'up' : x < 0 ? 'down' : '')

/** What was traded on the account in this window, with its sums. */
export function ClosedTrades({ symbols, onSelect }: { symbols: Map<string, SymbolInfo>; onSelect: (symbol: string) => void }) {
  const account = useCell(venue.portfolio)
  const closed = venue.book()?.saved().closed ?? []
  if (!account || closed.length === 0) return <p className="hint">{t.practice.noClosed}</p>
  const s = statsOf(closed)
  const sums: [string, string, string?][] = [
    [t.practice.total, signed(s.profit, account.currency), color(s.profit)], [t.practice.trades, String(s.trades)],
    [t.practice.won, s.won === null ? '–' : percent(s.won * 100)], [t.practice.factor, s.factor === null ? '–' : price(s.factor, 2)],
    [t.practice.average, s.average === null ? '–' : signed(s.average, account.currency)], [t.practice.drawdown, money(s.drawdown, account.currency)],
  ]
  return (
    <>
      <p className="sums">{sums.map(([name, value, kind]) => <span key={name}>{name} <b className={kind}>{value}</b></span>)}</p>
      <div className="table">
        <table>
          <thead>
            <tr>
              <th>{t.symbol}</th><th>{t.trade.direction}</th><th>{t.trade.volume}</th><th>{t.practice.opened}</th><th>{t.trade.price}</th>
              <th>{t.practice.ended}</th><th>{t.trade.price}</th><th>{t.practice.reason}</th><th>{t.trade.profit}</th>
            </tr>
          </thead>
          <tbody>
            {closed.toReversed().map((c, i) => {
              const digits = symbols.get(c.symbol)?.digits ?? 5
              return (
                <tr key={closed.length - i}>
                  <td><button className="name" onClick={() => onSelect(c.symbol)}>{c.symbol}</button></td>
                  <td className={c.side}>{t.trade[c.side]}</td>
                  <td>{lots(c.volume)}</td>
                  <td>{at(c.openTime)}</td>
                  <td>{price(c.openPrice, digits)}</td>
                  <td>{at(c.closeTime)}</td>
                  <td>{price(c.closePrice, digits)}</td>
                  <td>{t.practice.why[c.why]}</td>
                  <td className={color(c.profit)}>{signed(c.profit, account.currency)}</td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </>
  )
}
