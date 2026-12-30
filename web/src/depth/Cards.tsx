import type { CardProps } from '../analysis/cards'
import { Badge, Card } from '../analysis/Card'
import { shortMoment } from '../analysis/words'
import { price, withPercent } from '../format'
import { Icon } from '../icons'
import { useContext, useSyncExternalStore } from 'react'
import { Asking } from '../analysis/study'
import { buyers, type Step } from './book'
import { wallsIn } from './source'
import { type Shown, useBook, useHistory } from './use'
import { sizeText, w } from './words'

/** Without a certain book there is nothing to show but why. */
const Unknown = ({ state }: { state: Shown }) => {
  const { short, says, more } = state === 'live' ? w.begins : w.states[state]
  return <Card says={says} badge={<Badge>{short}</Badge>}><p className="hint">{more}</p></Card>
}

const shown = 4
/** Within this both sides count as even. */
const even = 5

export function BookCard({ a }: CardProps) {
  const { state, book } = useBook(a.symbol)
  if (!book) return <Unknown state={state} />
  const share = buyers(book)
  const [asks, bids] = [book.asks.slice(0, shown).reverse(), book.bids.slice(0, shown)]
  const most = Math.max(...[...asks, ...bids].map((x) => x.size), 0)
  const says = share === null ? w.book.more.one : share >= 50 + even ? w.book.more.buy : share <= 50 - even ? w.book.more.sell : w.book.more.even
  const row = (side: 'up' | 'down', x: Step, i: number) => (
    <tr key={`${side} ${i}`} className={side}><th scope="row">{price(x.price, a.digits)}</th><td><i style={{ width: `${most > 0 ? (100 * x.size) / most : 0}%` }} /></td><td>{sizeText(x.size)}</td></tr>
  )
  return (
    <Card says={says} badge={<Badge hint={w.book.unit}>{w.live}</Badge>}>
      {share !== null && (
        <div className="book-share">
          <p className="pair"><small>{w.book.buy(withPercent(String(Math.round(share))))}</small><small>{w.book.sell(withPercent(String(100 - Math.round(share))))}</small></p>
          <div aria-hidden="true"><i style={{ flex: share }} /><i style={{ flex: 100 - share }} /></div>
        </div>
      )}
      <table className="book">
        <thead><tr><th scope="col">{w.book.price}</th><th scope="col">{w.book.sizes}</th><td /></tr></thead>
        <tbody>
          {asks.map((x, i) => row('down', x, i))}
          {book.asks[0] && book.bids[0] && <tr className="spread"><td colSpan={3}>{w.book.spread(price(Math.max(0, book.asks[0].price - book.bids[0].price), a.digits))}</td></tr>}
          {bids.map((x, i) => row('up', x, i))}
        </tbody>
      </table>
      <p className="book-note">{w.book.note}</p>
    </Card>
  )
}

/** So many of each side, the nearest ones. */
const mostWalls = 3

export function WallCard({ a }: CardProps) {
  const { state, book } = useBook(a.symbol, true)
  const history = useHistory(a.symbol)
  const store = useContext(Asking)!
  const { walls: rule } = useSyncExternalStore(store.subscribe, store.snapshot)
  const known = book && history
  if (!known) return <Unknown state={state} />
  const walls = wallsIn(known, rule).filter((x) => x.stands)
  const [above, below] = [walls.filter((x) => x.side === 'sell').sort((p, q) => p.price - q.price), walls.filter((x) => x.side === 'buy').sort((p, q) => q.price - p.price)]
  const [up, down] = [above.length, below.length]
  const says = up === 1 && down === 1 ? w.walls.one : up && down ? w.walls.both(up, down) : up ? w.walls.above(up) : down ? w.walls.below(down) : w.walls.none
  return (
    <Card says={says} badge={<Badge hint={w.walls.rule(rule)}>{w.walls.thumb}</Badge>}>
      {walls.length > 0 && (
        <ul className="walls">
          {[...above.slice(0, mostWalls).reverse(), ...below.slice(0, mostWalls)].map((x) => (
            <li key={`${x.side} ${x.price}`} title={w.size(sizeText(x.size))}><i className={x.side} /><b>{price(x.price, a.digits)}</b><span>{w.walls.sides[x.side]}</span><small>{(x.atLeast ? w.walls.atLeast : w.walls.since)(shortMoment(x.from, known.until))}</small></li>
          ))}
        </ul>
      )}
      <p className="card-note quiet"><Icon name="info" size={14} />{w.walls.note}</p>
    </Card>
  )
}
