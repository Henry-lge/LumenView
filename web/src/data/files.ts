import { api, type ImportFile, type ImportZone } from '../api'
import { type Packed, unzip } from './zip'

// Files with ticks on their way into the archive. The program reads them, this
// only sends them over: once to look at them, and once more to store them, so
// that not all of them have to be in memory at the same time.

/** Characters of one request. */
const PIECE = 1 << 20

export interface TickFile extends Packed { id: string }

/** Tables in what the user has chosen. Other files, and what cannot be unpacked, come back by name. */
export async function tablesOf(files: File[]): Promise<{ tables: TickFile[]; refused: string[] }> {
  const tables: TickFile[] = []
  const refused: string[] = []
  for (const file of files) {
    const id = (name: string) => `${file.name} ${name} ${file.size}`
    if (/\.zip$/i.test(file.name)) {
      const inside = (await unzip(file).catch(() => null))?.filter((x) => /\.csv$/i.test(x.name)) ?? []
      if (inside.length === 0) refused.push(file.name)
      tables.push(...inside.map((x) => ({ ...x, id: id(x.name) })))
    } else if (/\.(csv|txt)$/i.test(file.name)) tables.push({ id: id(''), name: file.name, stream: () => file.stream() })
    else refused.push(file.name)
  }
  return { tables, refused }
}

/** For example EURUSD of DAT_ASCII_EURUSD_T_202610.csv. */
export const symbolIn = (name: string) => /_([A-Z0-9]{6})_T_\d{6}/i.exec(name)?.[1]?.toUpperCase() ?? null

/** The one of the broker that a name most likely means: the same, or with an ending of the broker. */
export function symbolFor(name: string | null, symbols: Iterable<string>): string | null {
  if (!name) return null
  const fits = [...symbols].filter((s) => s.toUpperCase().startsWith(name)).sort((a, b) => a.length - b.length)
  return fits[0] ?? null
}

/** Sends a file over and does something with it. It is gone there afterwards. */
async function send<T>(file: TickFile, zone: ImportZone, stopped: () => boolean, then: (id: number) => Promise<T>): Promise<T | null> {
  const id = await api.importBegin(zone)
  try {
    const reader = file.stream().getReader()
    const decoder = new TextDecoder()
    let text = ''
    for (;;) {
      if (stopped()) {
        await reader.cancel()
        return null
      }
      const { done, value } = await reader.read()
      text += done ? decoder.decode() : decoder.decode(value, { stream: true })
      while (text.length >= PIECE || (done && text)) {
        await api.importPiece(id, text.slice(0, PIECE))
        text = text.slice(PIECE)
      }
      if (done) return await then(id)
    }
  } finally {
    await api.importDrop(id).catch(() => {})
  }
}

export const lookAt = (file: TickFile, symbol: string, zone: ImportZone, stopped: () => boolean): Promise<ImportFile | null> =>
  send(file, zone, stopped, (id) => api.importCheck(id, symbol))

export const store = (file: TickFile, symbol: string, zone: ImportZone, stopped: () => boolean): Promise<ImportFile | null> =>
  send(file, zone, stopped, (id) => api.importStore(id, symbol))

/** Nothing new in it. */
export const isThere = (f: ImportFile) => f.ticks > 0 && f.already >= f.ticks
