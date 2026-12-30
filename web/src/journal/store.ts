import { api, call, codeOf } from '../api'
import { hoursInUse, tagsInUse } from '../analysis/store'
import type { Analysis } from '../analysis/types'
import { programCalendar } from '../calendar/store'
import type { Chart } from '../chart/api'
import type { CandleChart } from '../chart/engine'
import type { Portfolio, Side } from '../core/trade'
import { Cell, live } from '../live'
import { venue } from '../practice/venue'
import { headOf } from '../share'
import { TradeMarks } from './marks'
import { contextOf, type Stored, type Tag, tagger } from './tags'
import { type Deal, type Trade, toUtc, tradesOf, tradesOfClosed } from './trades'

export interface Entry extends Stored {
  note: string
  picture: boolean
}

const day = 86_400_000
/** How far back the trades go, in days. */
export const furthest = 366
/** The server tells of a deal a little later than of the position that is gone. */
const waits = [700, 3000, 8000, 20_000]
/** What is known this long after a trade was opened still tells what it was like then. */
const soon = 120_000

/** What was opened, by ticket and size: another one means there are new deals. */
const shapeOf = (p: Portfolio | null) => p?.positions.map((x) => `${x.ticket} ${x.volume}`).sort().join() ?? ''

/** The trades of the account in use, and what the user wrote about those at the broker. */
class Journal {
  /** null: not known yet. */
  readonly trades = new Cell<Trade[] | null>(null)
  /** The same at the broker, also while another account is in use. */
  readonly real = new Cell<Trade[] | null>(null)
  readonly failed = new Cell(false)
  /** By position. null: not known, so nothing may be written over it. */
  readonly entries = new Cell<Record<string, Entry> | null>(null)
  readonly marks = new TradeMarks()
  private charts = new Map<string, CandleChart>()
  private account: string | null = null
  private shape = ''
  private deals: Deal[] | null = null
  /** What was seen when a position appeared, until its deal tells when it was opened. By ticket. */
  private opened = new Map<string, { tags: Promise<Tag[]>; at: number }>()
  private turn = 0
  private timer: ReturnType<typeof setTimeout> | undefined

  constructor() {
    venue.portfolio.subscribe(this.look)
    venue.mode.subscribe(this.look)
    live.portfolio.subscribe(this.look)
    live.state.subscribe(this.look)
    this.trades.subscribe(() => this.marks.show(this.trades.value ?? [], venue.portfolio.value?.currency ?? ''))
    this.look()
  }

  attach = (chart: CandleChart | null, id: string) => {
    if (chart) this.charts.set(id, chart)
    else this.charts.delete(id)
    this.marks.attach(chart as Chart | null, id)
  }

  /** When the sessions are, as the user set them. */
  hours = hoursInUse.get

  /** UTC of a time on the server's clock. */
  utc = (time: number) => toUtc(time, (live.state.value?.clockOffset ?? 0) * 1000, Date.now())

  private look = () => {
    const p = live.portfolio.value
    if (p?.accountId !== this.account) {
      this.account = p?.accountId ?? null
      this.deals = null
      this.opened.clear()
      this.entries.set(null)
      this.failed.set(false)
      this.shape = shapeOf(p)
      clearTimeout(this.timer)
      this.turn++
      if (p) {
        void this.load(0)
        void this.read(p.accountId)
      }
    } else if (p && !p.problem && shapeOf(p) !== this.shape) {
      const had = new Set(this.shape.split(',').map((x) => x.split(' ')[0]))
      for (const x of p.positions) if (!had.has(x.ticket)) this.opened.set(x.ticket, { tags: this.situation(x.symbol, x.side).catch(() => []), at: this.now() })
      const gone = this.shape !== '' && this.shape.split(',').some((x) => !shapeOf(p).split(',').includes(x))
      this.shape = shapeOf(p)
      this.later(0, gone ? this.exits() : null)
    } else if (p && this.failed.value && live.state.value?.phase === 'online') this.again()
    this.publish()
  }

  /** Milliseconds on the server's clock. */
  private now = () => Date.now() + (live.state.value?.clockOffset ?? 0) * 1000

  private async situation(symbol: string, side: Side): Promise<Tag[]> {
    const [now, limits] = [Date.now(), tagsInUse.value]
    const [analysis, agenda] = await Promise.all([
      call<Analysis | null>('analysis', { symbol, timeframe: limits.market, revision: '' }),
      programCalendar.read().catch(() => null),
    ])
    return analysis ? contextOf(symbol, side, analysis, agenda?.releases ?? [], now, limits) : []
  }

  /** Keeps what was seen, but only of positions that were really opened then. After a pause a position is new here, but old. */
  private async keepOpened(account: string, deals: Deal[]) {
    for (const [position, { tags, at }] of this.opened) {
      const deal = deals.find((d) => d.position === position && d.entry === 'in')
      if (!deal) {
        if (this.now() - at > soon) this.opened.delete(position)
        continue
      }
      // Without the entries nothing is known about older tags. The next deals try again.
      if (!this.entries.value) continue
      this.opened.delete(position)
      if (Math.abs(at - deal.time) > soon || this.entries.value[position]?.tags.length) continue
      try {
        const found = await tags
        if (found.length && account === this.account) {
          await api.setTags(account, position, { tags: found })
          this.put(account, position, { tags: found })
        }
      } catch (err) {
        console.warn('no tags for the journal', codeOf(err))
      }
    }
  }

  /** The tags of a trade, those of its opening only for trades at the broker. */
  tagger = (trades: readonly Trade[], real = venue.mode.value === 'broker') => tagger(trades, this.utc, (position) => (real ? this.entries.value?.[position] : null), hoursInUse.value, tagsInUse.value)

  private exits = () => this.deals?.filter((d) => d.entry === 'out').length ?? 0

  /** Loads soon, and again until there are more closings than `before`. */
  private later(tries: number, before: number | null) {
    clearTimeout(this.timer)
    this.timer = setTimeout(() => void this.load(tries, before), waits[tries])
  }

  again() {
    this.failed.set(false)
    void this.load(0)
    if (this.account && !this.entries.value) void this.read(this.account)
  }

  private async load(tries: number, before: number | null = null) {
    const [turn, account] = [++this.turn, this.account]
    if (!account) return
    try {
      const now = Date.now()
      const deals = await api.deals(account, now - furthest * day, now + 2 * day)
      if (turn !== this.turn) return
      const known = this.deals && new Set(tradesOf(this.deals).flatMap((x) => x.fills.filter((f) => f.exit).map((f) => `${x.position} ${f.time}`)))
      this.deals = deals
      this.failed.set(false)
      this.publish()
      if (known) for (const x of tradesOf(deals)) if (!known.has(`${x.position} ${x.closeTime}`)) void this.capture(x)
      void this.keepOpened(account, deals)
      if (((before !== null && this.exits() <= before) || this.opened.size > 0) && tries + 1 < waits.length) this.later(tries + 1, before)
    } catch {
      if (turn !== this.turn) return
      if (tries + 1 < waits.length) this.later(tries + 1, before)
      else this.failed.set(true)
    }
  }

  private publish() {
    const open = new Set(live.portfolio.value?.positions.map((p) => p.ticket))
    const next = this.deals && tradesOf(this.deals, open)
    // It runs with every change of the account. The charts only care for other trades.
    if (JSON.stringify(next) !== JSON.stringify(this.real.value)) this.real.set(next)
    if (venue.mode.value !== 'broker') this.trades.set(tradesOfClosed(venue.book()?.saved().closed ?? []))
    else if (this.trades.value !== this.real.value) this.trades.set(this.real.value)
  }

  private async read(account: string) {
    try {
      const entries = await api.journal(account)
      if (account === this.account) this.entries.set(entries)
    } catch {
      setTimeout(() => account === this.account && !this.entries.value && void this.read(account), 10_000)
    }
  }

  private put(account: string, position: string, part: Partial<Entry>) {
    if (account !== this.account || !this.entries.value) return
    const old = this.entries.value[position] ?? { note: '', picture: false, tags: [], own: [], hidden: [] }
    this.entries.set({ ...this.entries.value, [position]: { ...old, ...part } })
  }

  /** The account that notes belong to. null while none can be written. */
  owner = () => (venue.mode.value === 'broker' ? this.keeper() : null)
  /** The same, also while another account is in use. */
  keeper = () => (this.entries.value ? this.account : null)

  /** Fails if it is not on disk. */
  async write(account: string, position: string, note: string) {
    await api.setNote(account, position, note)
    this.put(account, position, { note })
  }

  /** What the user changes about the tags of a trade. Fails if it is not on disk. */
  async writeTags(account: string, position: string, part: { own?: string[]; hidden?: string[] }) {
    await api.setTags(account, position, part)
    this.put(account, position, part)
  }

  /** Gives an own tag another name in all trades, or takes it away. */
  async renameTag(account: string, tag: string, to: string | null) {
    for (const [position, { own }] of Object.entries(this.entries.value ?? {})) {
      if (own.includes(tag)) await this.writeTags(account, position, { own: [...new Set(own.flatMap((x) => (x !== tag ? [x] : to === null ? [] : [to])))] })
    }
  }

  /** Keeps a picture of a chart that shows the symbol, the active one first. Returns whether there was one. */
  async takePicture(account: string, position: string, symbol: string, active?: string): Promise<boolean> {
    const fits = [...this.charts].filter(([, c]) => c.market.symbol === symbol && c.bars.length > 0)
    const chart = (fits.find(([id]) => id === active) ?? fits[0])?.[1]
    const picture = chart?.picture(headOf(chart))?.toDataURL('image/jpeg', 0.9)
    if (!picture) return false
    await api.setPicture(account, position, picture)
    this.put(account, position, { picture: true })
    return true
  }

  async removePicture(account: string, position: string) {
    await api.setPicture(account, position, null)
    this.put(account, position, { picture: false })
  }

  /** By itself, when a position closes while its chart is open. Never over a picture that is there. */
  private async capture(x: Trade) {
    const account = this.keeper()
    if (!account || this.entries.value?.[x.position]?.picture) return
    await this.takePicture(account, x.position, x.symbol).catch((err: unknown) => console.warn('no picture for the journal', codeOf(err)))
  }

  /** Shows a trade in a chart of its symbol. Returns whether all of it is in view. */
  async reveal(x: Trade, id: string): Promise<boolean> {
    const chart = this.charts.get(id)
    if (!chart || chart.market.symbol !== x.symbol) return false
    const from = x.openTime ?? x.closeTime
    // Some room on both sides, at least a few candles.
    const candle = chart.bars.length > 1 ? chart.bars.time(chart.bars.length - 1) - chart.bars.time(chart.bars.length - 2) : 3_600_000
    const room = Math.max((x.closeTime - from) / 2, 25 * candle)
    return chart.showRange(from - room, x.closeTime + room)
  }
}

export const journal = new Journal()
