import { call } from '../api'
import type { Chart, Study } from '../chart/api'
import { themed } from '../chart/view'
import { linesOf } from './draw'
import { type Agenda, type News, newsFor, newsNear, readNews, type Release, type Source } from './news'
import { w } from './words'

/** The program asks its source at most once an hour, so this costs nothing. */
const every = 5 * 60_000
const nothing: Agenda = { on: true, ask: false, read: null, failed: false, releases: [] }

interface Tools {
  read: () => Promise<Agenda>
  /** null turns it off. */
  choose: (source: Source | null) => Promise<void>
  /** Seconds that the broker's clock is ahead of UTC, null while unknown. */
  offset: () => number | null
}

export class CalendarStore {
  private agenda = nothing
  private news: News = readNews(null)
  private listeners = new Set<() => void>()
  private charts = new Map<string, { chart: Chart; study: Study | null; off: (() => void)[] }>()
  private timer: ReturnType<typeof setInterval> | undefined
  private offset: number | null = null

  constructor(private tools: Tools) {
    themed.add(() => this.drawAll())
  }

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  snapshot = () => this.agenda

  /** Keeps the calendar up to date until the returned function is called. */
  start = () => {
    const read = () => void this.read().catch(() => {})
    read()
    this.timer = setInterval(read, every)
    return () => clearInterval(this.timer)
  }

  async read() {
    this.agenda = await this.tools.read()
    this.listeners.forEach((f) => f())
    this.drawAll()
  }

  async choose(source: Source | null) {
    await this.tools.choose(source).finally(() => this.read())
  }

  /** What the user wants to see, and the clock, as far as either is new. */
  follow(news: News) {
    const offset = this.tools.offset()
    if (news === this.news && offset === this.offset) return
    this.news = news
    this.offset = offset
    this.drawAll()
  }

  /** Milliseconds in UTC from seconds of the broker's clock. */
  utc = (time: number) => (time - (this.offset ?? 0)) * 1000

  near = (symbol: string, now = Date.now()): Release | null => newsNear(symbol, this.agenda.releases, this.news.warn, now)

  /** The important release that was out last, and when that was on the broker's clock. null: none is known. */
  last(symbol: string, now = Date.now()): { release: Release; time: number } | null {
    if (this.offset === null) return null
    const release = newsFor(symbol, this.agenda.releases, 'high').filter((r) => r.at <= now).reduce<Release | null>((a, b) => (a && a.at >= b.at ? a : b), null)
    // The measured offset is off by seconds, which would be another candle.
    return release && { release, time: release.at + Math.round(this.offset / 900) * 900_000 }
  }

  attach = (chart: Chart | null, id: string) => {
    this.charts.get(id)?.off.forEach((f) => f())
    this.charts.delete(id)
    if (!chart) return
    const own = { chart, study: null as Study | null, off: [] as (() => void)[] }
    own.off = [chart.on('bars', (what) => what !== 'live' && this.draw(own))]
    this.charts.set(id, own)
    this.draw(own)
  }

  private drawAll() {
    this.charts.forEach((c) => this.draw(c))
  }

  private draw(own: { chart: Chart; study: Study | null }) {
    const content = linesOf(this.agenda.releases, own.chart, this.news.lines, this.offset)
    if (!content.lines?.length) {
      own.study?.remove()
      own.study = null
      return
    }
    if (!own.study) {
      const study = own.chart.addStudy({ id: 'news', title: w.title, area: 'price', onVisible: (on) => study.setVisible(on) })
      own.study = study
    }
    own.study.draw(content)
  }
}

export const programCalendar = {
  read: () => call<Agenda>('calendar/read'),
  choose: (source: Source | null) => call<void>('calendar/choose', { source }),
}
