import { useSyncExternalStore } from 'react'
import { api, codeOf, type Bar, type Batch, type Quote, type State } from './api'
import type { CarePlans, OrderResult, Portfolio } from './core/trade'
import type { Depth } from './depth/book'
import type { View } from './rules/model'

type Listener = () => void

/** A value that components can follow. */
export class Cell<T> {
  private listeners = new Set<Listener>()
  constructor(public value: T) {}
  set(value: T) {
    this.value = value
    this.listeners.forEach((l) => l())
  }
  subscribe = (l: Listener) => {
    this.listeners.add(l)
    return () => void this.listeners.delete(l)
  }
  get = () => this.value
}

export function useCell<T>(cell: Cell<T>): T {
  return useSyncExternalStore(cell.subscribe, cell.get)
}

/** The event stream of the local program. */
class Live {
  readonly state = new Cell<State | null>(null)
  /** 'gone': the program does not answer. 'session': this window has no access. */
  readonly link = new Cell<'ok' | 'gone' | 'session'>('ok')
  /** null until the account was read. */
  readonly portfolio = new Cell<Portfolio | null>(null)
  /** What the program looks after by itself on the account at the broker. */
  readonly plans = new Cell<CarePlans | null>(null)
  /** The rules that the user set for the account at the broker, and how it stands. */
  readonly rules = new Cell<View>({ accountId: null, profile: null, status: null, noted: null, unreadable: false, unsaved: false })
  /** What became of the latest order. */
  readonly result = new Cell<OrderResult | null>(null)
  /** The newest market depth of the symbols that this page looks at. null: none of what came before counts any more. */
  readonly depth = new Cell<Depth[] | null>(null)
  private watched: string[] = []
  private quotes = new Map<string, Cell<Quote | null>>()
  private socket: WebSocket | null = null
  private chart = { symbol: '', timeframe: '' }
  private onBars: ((bars: Bar[]) => void) | null = null

  quote(symbol: string): Cell<Quote | null> {
    let cell = this.quotes.get(symbol)
    if (!cell) this.quotes.set(symbol, (cell = new Cell<Quote | null>(null)))
    return cell
  }

  connect() {
    const socket = new WebSocket(`ws://${location.host}/api/events`)
    this.socket = socket
    socket.onopen = () => {
      this.link.set('ok')
      if (this.chart.symbol) this.sendChart()
      if (this.watched.length) this.sendDepth()
    }
    socket.onmessage = (e) => this.receive(JSON.parse(e.data))
    socket.onclose = async () => {
      this.depth.set(null)
      try {
        await api.state()
      } catch (err) {
        if (codeOf(err) === 'session') return this.link.set('session')
        this.link.set('gone')
      }
      setTimeout(() => this.connect(), 1500)
    }
  }

  /** Follows the newest candles of one chart until the returned function runs. */
  followChart(symbol: string, timeframe: string, onBars: (bars: Bar[]) => void): () => void {
    this.chart = { symbol, timeframe }
    this.onBars = onBars
    this.sendChart()
    return () => {
      if (this.onBars !== onBars) return
      this.onBars = null
      this.chart = { symbol: '', timeframe: '' }
      this.sendChart()
    }
  }

  private sendChart() {
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify(this.chart))
  }

  /** The symbols whose market depth this page wants, four at most. The list belongs to the connection. */
  watchDepth(symbols: string[]) {
    this.watched = symbols
    this.sendDepth()
  }

  private sendDepth() {
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify({ depth: this.watched }))
  }

  private receive(batch: Batch) {
    if (batch.state) {
      if (batch.state.phase === 'loggedOut' || batch.state.phase === 'connecting') {
        this.quotes.forEach((c) => c.set(null))
        this.portfolio.set(null)
        this.result.set(null)
        this.depth.set(null)
      }
      this.state.set(batch.state)
    }
    for (const q of batch.quotes ?? []) this.quote(q.symbol).set(q)
    if (batch.depth) this.depth.set(batch.depth)
    if (batch.portfolio) this.portfolio.set(batch.portfolio)
    if (batch.plans) this.plans.set(batch.plans)
    if (batch.rules) this.rules.set(batch.rules)
    for (const r of batch.results ?? []) this.result.set(r)
    const c = batch.chart
    if (c && c.symbol === this.chart.symbol && c.timeframe === this.chart.timeframe) this.onBars?.(c.bars)
  }
}

export const live = new Live()

/** The current second, for clocks and ages. */
export const now = new Cell(Date.now())
setInterval(() => now.set(Date.now()), 1000)

const STALE_AFTER = 60_000

/** Whether a quote no longer shows the market. */
export function isStale(q: Quote, state: State, at: number): boolean {
  if (state.phase !== 'online' || q.received < state.since) return true
  const age = at - q.received
  // The first quote after subscribing can be from last Friday.
  const tickAge = state.clockOffset === null ? 0 : at + state.clockOffset * 1000 - q.serverTime * 1000
  return Math.max(age, tickAge) > STALE_AFTER
}
