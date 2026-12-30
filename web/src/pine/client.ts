import type { Job, Outcome, Request, Response } from './protocol'

/** The part of a Worker this file uses, so tests can bring their own. */
export interface WorkerLike {
  postMessage(message: unknown, transfer: Transferable[]): void
  terminate(): void
  onmessage: ((event: MessageEvent) => void) | null
  onerror: ((event: ErrorEvent) => void) | null
}

export class ScriptTimeout extends Error {}
export class WorkerCrash extends Error {}

interface Waiting {
  id: number
  job: Job
  settle: (outcome: Outcome) => void
  fail: (error: Error) => void
}

/**
 * Runs jobs one after another in a worker. A script that runs too long, such
 * as an endless loop, loses its worker; the next job gets a new one.
 */
export class PineClient {
  private worker: WorkerLike | null = null
  private queue: Waiting[] = []
  private active: Waiting | null = null
  private timer: ReturnType<typeof setTimeout> | undefined
  private nextId = 1
  private closed = false

  constructor(private spawn: () => WorkerLike, private limitMs = 10_000) {}

  request(job: Job, signal?: AbortSignal): Promise<Outcome> {
    return new Promise((resolve, reject) => {
      if (this.closed || signal?.aborted) return reject(new DOMException('stopped', 'AbortError'))
      const waiting: Waiting = { id: this.nextId++, job, settle: resolve, fail: reject }
      signal?.addEventListener('abort', () => {
        this.queue = this.queue.filter((x) => x !== waiting)
        reject(new DOMException('stopped', 'AbortError'))
      }, { once: true })
      this.queue.push(waiting)
      this.next()
    })
  }

  close() {
    this.closed = true
    this.drop()
    for (const x of [this.active, ...this.queue]) x?.fail(new DOMException('stopped', 'AbortError'))
    this.active = null
    this.queue = []
  }

  private drop() {
    clearTimeout(this.timer)
    this.worker?.terminate()
    this.worker = null
  }

  private next() {
    if (this.active || this.closed) return
    const job = this.queue.shift()
    if (!job) return
    this.active = job
    try {
      if (!this.worker) {
        this.worker = this.spawn()
        this.worker.onmessage = (e) => this.answered(e.data as Response)
        this.worker.onerror = (e) => this.broke(new WorkerCrash(e.message || 'worker stopped'))
      }
      this.timer = setTimeout(() => this.broke(new ScriptTimeout()), this.limitMs)
      const buffers = job.job.kind === 'run' ? [job.job.bars.buffer, ...job.job.series.map((s) => s.bars.buffer)] : []
      this.worker.postMessage({ id: job.id, job: job.job } satisfies Request, buffers)
    } catch (err) {
      this.broke(err instanceof Error ? err : new WorkerCrash(String(err)))
    }
  }

  private answered({ id, outcome }: Response) {
    if (this.active?.id !== id) return
    clearTimeout(this.timer)
    const done = this.active
    this.active = null
    done.settle(outcome)
    this.next()
  }

  private broke(error: Error) {
    this.drop()
    const failed = this.active
    this.active = null
    failed?.fail(error)
    this.next()
  }
}
