import { phone } from '../alarms/phone'
import { newsFor } from '../calendar/news'
import type { CalendarStore } from '../calendar/store'
import type { DeskStore } from '../desk'
import { shownOf } from '../desk'
import { lots, price } from '../format'
import { journal } from '../journal/store'
import { live } from '../live'
import { ring } from '../pine/ring'
import type { Notice, PineStore } from '../pine/store'
import { venue } from '../practice/venue'
import { teller } from '../rules/notices'
import { readNotify, waysNow } from './settings'
import { AccountWatch, ahead, closedBy, exitOf, isRefused, known, LinkWatch, NewsWatch, symbolOf } from './sources'
import { Voice } from './speech'
import { w } from './words'

export { NotifyPage } from './Page'

let settings = () => readNotify(null)
const voice = new Voice()

/** Whether it shows on the screen. It is in the list of what was told either way. */
export const shows = (notice: Pick<Notice, 'about' | 'by'>) => waysNow(settings(), notice, new Date()).show

/** Tells the user in every way that they chose for this kind of notice. */
export function deliver(notice: Notice) {
  const now = waysNow(settings(), notice, new Date())
  if (now.sound || now.show) ring(notice, now)
  if (now.phone) phone.send(notice)
  if (now.voice) voice.tell(notice, () => settings().speech)
}

/** Mutes the voice, or lets it speak again. Returns whether it is muted now. */
export function turnMute(desk: DeskStore): boolean {
  const { notify } = desk.snapshot()
  desk.setNotify({ ...notify, muted: !notify.muted })
  return !notify.muted
}

/** How long a message waits for the deal. The journal asks for it right after the end of a position. */
const patience = 6000

/** What a position was closed at. An account of this window knows it at once. */
function exitAt(ticket: string): Promise<number | null> {
  if (venue.mode.value === 'broker') return known(journal.real, () => exitOf(journal.real.value, ticket), patience)
  return Promise.resolve(venue.book()?.saved().closed.findLast((x) => x.ticket === ticket)?.closePrice ?? null)
}

/** Reports orders, news and the connection until the returned function runs. */
export function startSources(desk: DeskStore, pine: PineStore, calendar: CalendarStore, digitsOf: (symbol: string) => number): () => void {
  settings = () => desk.snapshot().notify
  const account = new AccountWatch(
    (p) => {
      const q = venue.prices(p.symbol)
      return q ? (p.side === 'buy' ? q.bid : q.ask) : null
    },
    (what) => {
      const tell = (text: string, at: number | null) =>
        pine.announce({ about: 'orders', from: w.sources.orders, symbol: what.symbol, text, ...(at !== null && { detail: price(at, digitsOf(what.symbol)) }) })
      if (what.is === 'filled') return tell(w.order.filled(what.side, lots(what.volume)), what.price)
      // The last tick is not what it was closed at. Without the deal it is told without a price.
      void exitAt(what.position.ticket).then((at) => tell(w.order[(at === null ? what.by : closedBy(what.position, at)) ?? 'closed'], at))
    },
  )
  const portfolio = () => account.next(venue.portfolio.value)
  // The last result is still there when this begins.
  let last = venue.result.value
  const result = () => {
    const r = venue.result.value
    if (r === last) return
    last = r
    if (r && isRefused(r)) pine.announce({ about: 'orders', from: w.sources.orders, symbol: symbolOf(r, venue.portfolio.value) ?? '', text: w.order.rejected })
  }
  const connection = new LinkWatch((up) => pine.announce({ about: 'link', from: w.sources.link, symbol: '', text: up ? w.again : w.lost }))
  const link = () => connection.next(live.state.value?.phase)
  teller.tell = (text) => pine.announce({ about: 'rules', from: w.sources.rules, symbol: '', text })
  const news = new NewsWatch()
  const look = () => {
    const now = Date.now()
    const { releases, on } = calendar.snapshot()
    if (!on || venue.mode.value === 'replay') return
    const symbols = shownOf(desk.snapshot().scene).map((c) => c.symbol)
    for (const r of news.next(releases, (r) => symbols.some((s) => newsFor(s, [r], 'high').length > 0), now)) {
      pine.announce({ about: 'news', from: w.sources.news, symbol: r.currency, text: w.soon(r.title, Math.max(1, Math.min(ahead / 60_000, Math.round((r.at - now) / 60_000)))) })
    }
  }
  portfolio()
  link()
  look()
  const timer = setInterval(look, 10_000)
  const off = [venue.portfolio.subscribe(portfolio), venue.result.subscribe(result), live.state.subscribe(link)]
  return () => {
    clearInterval(timer)
    connection.next(undefined)
    off.forEach((f) => f())
  }
}
