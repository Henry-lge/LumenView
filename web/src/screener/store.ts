import { api } from '../api'
import type { Finding, Scan } from './filter'

const none: Scan = { id: 0, state: 'idle', timeframe: null, began: 0, ended: null, total: 0, done: 0, empty: 0, from: 0, findings: [] }

const isOver = (s: Scan) => s.state !== 'running' && s.state !== 'waiting'

interface Program {
  startScreener: (symbols: string[], timeframe: string) => Promise<void>
  stopScreener: () => Promise<void>
  readScreener: (id: number, from: number) => Promise<Scan>
}

/** Follows the scan that the program runs. It goes on there without this page. */
export class ScanStore {
  private scan = none
  private listeners = new Set<() => void>()
  private timer: ReturnType<typeof setTimeout> | undefined
  private reading: Promise<void> | null = null

  constructor(private program: Program = api, private pause = 1000) {}

  /** Asks the program as long as somebody looks and the scan runs. */
  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    if (this.listeners.size === 1) void this.read().catch(() => {})
    return () => {
      this.listeners.delete(fn)
      if (this.listeners.size === 0) clearTimeout(this.timer)
    }
  }
  snapshot = () => this.scan

  async start(symbols: string[], timeframe: string) {
    await this.program.startScreener(symbols, timeframe)
    await this.renew()
  }

  async stop() {
    await this.program.stopScreener()
    await this.renew()
  }

  /** Brings what the program knows now. */
  read(): Promise<void> {
    this.reading ??= this.load().finally(() => (this.reading = null))
    return this.reading
  }

  /** An answer that is on its way may be from before. */
  private async renew() {
    await this.reading?.catch(() => {})
    await this.read()
  }

  private async load() {
    clearTimeout(this.timer)
    try {
      const { findings, ...now } = await this.program.readScreener(this.scan.id, this.scan.findings.length)
      const before: Finding[] = now.id === this.scan.id ? this.scan.findings.slice(0, now.from) : []
      this.scan = { ...now, findings: [...before, ...findings] }
      this.listeners.forEach((f) => f())
    } finally {
      clearTimeout(this.timer)
      if (this.listeners.size && !isOver(this.scan)) this.timer = setTimeout(() => void this.read().catch(() => {}), this.pause)
    }
  }
}

export const scans = new ScanStore()
export { isOver }
