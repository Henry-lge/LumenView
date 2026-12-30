import { useCallback, useEffect, useRef } from 'react'
import { type Alarms, look } from '../alarms'
import type { AnalysisStore } from '../analysis'
import type { SymbolInfo } from '../api'
import { api, ApiError, call } from '../api'
import { look as appearance } from '../appearance'
import type { Chart } from '../chart/api'
import type { CandleChart } from '../chart/engine'
import type { DeskStore } from '../desk'
import { journal } from '../journal/store'
import { live } from '../live'
import type { PineStore } from '../pine'
import { soundFromFirstUse } from '../pine/ring'
import { replay } from '../practice/replay'
import { venue } from '../practice/venue'
import { isTrading, planner } from '../trading/ask'
import { programCalendar } from '../calendar/store'
import type { Sources } from '../feeds/store'
import { scans } from '../screener/store'
import type { WatchlistStore } from '../watchlists/store'
import { commands } from './commands'
import { Refused } from './refused'

interface Command { id: number; name: string; args: Record<string, unknown> }

/** Answers the commands an AI sends through the program, see crates/mcp/src/ui.rs. */
class Link {
  private socket: WebSocket | null = null
  private timer: ReturnType<typeof setTimeout> | undefined
  private closed = false

  constructor(private table: ReturnType<typeof commands>) {
    this.connect()
    addEventListener('focus', this.focus)
    addEventListener('pointerdown', this.focus)
  }

  close() {
    this.closed = true
    clearTimeout(this.timer)
    removeEventListener('focus', this.focus)
    removeEventListener('pointerdown', this.focus)
    this.socket?.close()
  }

  say(message: object) {
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify(message))
  }

  /** Of several windows the one used last gets the commands. */
  private focus = () => this.say({ focus: {} })

  private connect() {
    const socket = new WebSocket(`ws://${location.host}/api/remote`)
    this.socket = socket
    socket.onmessage = (e) => void this.run(socket, JSON.parse(e.data) as Command)
    socket.onclose = () => {
      if (!this.closed) this.timer = setTimeout(() => this.connect(), 1500)
    }
  }

  private async run(socket: WebSocket, { id, name, args }: Command) {
    let answer: object
    try {
      const command = Object.hasOwn(this.table, name) ? this.table[name] : undefined
      if (!command) throw new Refused('internal', `this window does not know ${name}`)
      answer = { value: { id, value: (await command(args)) ?? null } }
    } catch (err) {
      if (!(err instanceof Refused)) console.error('AI command', name, err)
      // Only a refusal is certain. Anything else may have come halfway.
      answer = err instanceof Refused
        ? { error: { id, error: { code: err.code, message: err.message } } }
        : { failed: { id, message: `the window failed: ${String(err)}` } }
    }
    // Not over a later connection: there nobody waits for it any more.
    if (socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify(answer))
  }
}

interface Parts {
  desk: DeskStore
  pine: PineStore
  analysis: AnalysisStore
  alarms: Alarms
  symbols: Map<string, SymbolInfo>
  watchlists: WatchlistStore
}

/** Lets an AI use this window. Returns what has to hear of every chart that opens or closes. */
export function useRemote(parts: Parts): (chart: Chart | null, id: string) => void {
  const { desk, pine, analysis, alarms, symbols, watchlists } = parts
  const charts = useRef(new Map<string, CandleChart>())

  useEffect(() => {
    const link = new Link(commands({
      desk, pine, analysis, alarms, symbols,
      journal: {
        trades: () => journal.trades.value, entries: () => journal.entries.value, owner: journal.owner, write: (...all) => journal.write(...all), utc: journal.utc, hours: journal.hours, tagger: journal.tagger, writeTags: (account, position, own) => journal.writeTags(account, position, { own }),
        now: () => Date.now() + (live.state.value?.clockOffset ?? 0) * 1000,
      },
      look: (want) => look(pine, want),
      watchlists: watchlists.snapshot,
      setWatchlists: (book) => watchlists.set(book).catch((err) => {
        // Without an answer it may have been stored.
        throw err instanceof ApiError && err.code !== 'program' ? new Refused('internal', 'the watchlist could not be stored') : err
      }),
      scans,
      plugins: api.plugins,
      agenda: programCalendar.read,
      sources: () => call<Sources>('feeds/ai'),
      chart: (id) => charts.current.get(id),
      account: () => venue.mode.value,
      past: () => (replay.isOn() ? replay.state.value.at * 1000 : null),
      busy: isTrading,
      holds: () => planner.snapshot().drag !== null,
      appearance,
      onAlerts: soundFromFirstUse,
    }))
    let told = pine.snapshot().notices[0]?.id ?? 0
    const off = pine.subscribe(() => {
      const news = pine.snapshot().notices.filter((n) => n.id > told).reverse()
      for (const { from, symbol, text, time } of news) link.say({ alert: { from, symbol, text, time } })
      told = news.at(-1)?.id ?? told
    })
    return () => {
      off()
      link.close()
    }
  }, [desk, pine, analysis, alarms, symbols, watchlists])

  return useCallback((chart, id) => {
    // The grid makes every chart, and all of them are of this kind.
    if (chart) charts.current.set(id, chart as CandleChart)
    else charts.current.delete(id)
  }, [])
}
