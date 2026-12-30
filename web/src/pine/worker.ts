import { PineHost } from './host'
import type { Request, Response } from './protocol'
import moduleUrl from './generated/pine.wasm?url'

const host = fetch(moduleUrl)
  .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`pine.wasm: ${r.status}`))))
  .then((bytes) => WebAssembly.compile(bytes))
  .then((module) => new PineHost(module))

onmessage = async (event: MessageEvent<Request>) => {
  const { id, job } = event.data
  try {
    postMessage({ id, outcome: (await host).answer(job) } satisfies Response)
  } catch (err) {
    postMessage({ id, outcome: { kind: 'crashed', why: String(err) } } satisfies Response)
  }
}
