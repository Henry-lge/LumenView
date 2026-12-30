import { barFields, type Job, type Outcome } from './protocol'

interface Exports {
  memory: WebAssembly.Memory
  job_room(bytes: number): number
  number_room(count: number): number
  answer(): number
  panic_text(): number
  text_len(): number
}

/** Beyond this the module starts afresh: WebAssembly never gives memory back. */
const keepBytes = 192 * 2 ** 20

/**
 * Runs jobs in the engine's module. The module gets nothing from outside, so
 * a script can compute and nothing else.
 */
export class PineHost {
  private exports: Exports | null = null

  constructor(private module: WebAssembly.Module) {}

  answer(job: Job): Outcome {
    this.exports ??= new WebAssembly.Instance(this.module, {}).exports as unknown as Exports
    const engine = this.exports
    try {
      const { text, numbers } = write(job)
      const at = engine.job_room(text.length)
      new Uint8Array(engine.memory.buffer).set(text, at)
      const count = numbers.reduce((sum, x) => sum + x.length, 0)
      let to = engine.number_room(count) / Float64Array.BYTES_PER_ELEMENT
      for (const part of numbers) {
        new Float64Array(engine.memory.buffer).set(part, to)
        to += part.length
      }
      const outcome = JSON.parse(read(engine, engine.answer())) as Outcome
      if (engine.memory.buffer.byteLength > keepBytes) this.exports = null
      return outcome
    } catch (err) {
      // After a trap the module's memory may be in any state.
      this.exports = null
      let why = ''
      try {
        why = read(engine, engine.panic_text())
      } catch {
        // It has nothing to say any more.
      }
      return { kind: 'crashed', why: why || String(err) }
    }
  }
}

function write(job: Job): { text: Uint8Array; numbers: Float64Array[] } {
  const encode = (x: unknown) => new TextEncoder().encode(JSON.stringify(x))
  if (job.kind !== 'run') return { text: encode(job), numbers: [] }
  const count = (numbers: Float64Array) => numbers.length / barFields
  return {
    text: encode({ ...job, bars: count(job.bars), series: job.series.map((s) => ({ key: s.key, bars: count(s.bars) })) }),
    numbers: [job.bars, ...job.series.map((s) => s.bars)],
  }
}

function read(engine: Exports, at: number): string {
  return new TextDecoder().decode(new Uint8Array(engine.memory.buffer, at, engine.text_len()))
}
