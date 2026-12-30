// Just enough of a zip file to read the tables in it: HistData packs every month into one.

const u16 = (v: DataView, at: number) => v.getUint16(at, true)
const u32 = (v: DataView, at: number) => v.getUint32(at, true)

export interface Packed { name: string; stream: () => ReadableStream<Uint8Array<ArrayBuffer>> }

const view = async (file: Blob, from: number, to: number) => new DataView(await file.slice(from, to).arrayBuffer())

/** The files in it, or null if it is no zip file that can be read. */
export async function unzip(file: Blob): Promise<Packed[] | null> {
  // The directory is at the end, before a comment of at most 64 KB.
  const begin = Math.max(0, file.size - 65_557)
  const tail = await view(file, begin, file.size)
  let end = tail.byteLength - 22
  while (end >= 0 && u32(tail, end) !== 0x06054b50) end--
  if (end < 0) return null
  const [count, size, start] = [u16(tail, end + 10), u32(tail, end + 12), u32(tail, end + 16)]
  if (start + size > file.size) return null
  const all = await view(file, start, start + size)
  const out: Packed[] = []
  let at = 0
  for (let i = 0; i < count; i++) {
    if (at + 46 > all.byteLength || u32(all, at) !== 0x02014b50) return null
    const [flags, method, packed] = [u16(all, at + 8), u16(all, at + 10), u32(all, at + 20)]
    const [nameSize, extra, comment, local] = [u16(all, at + 28), u16(all, at + 30), u16(all, at + 32), u32(all, at + 42)]
    if (at + 46 + nameSize > all.byteLength) return null
    const name = new TextDecoder().decode(new Uint8Array(all.buffer, at + 46, nameSize))
    at += 46 + nameSize + extra + comment
    if (name.endsWith('/')) continue
    // Neither encrypted nor packed in another way.
    if (flags & 1 || (method !== 0 && method !== 8)) return null
    const head = await view(file, local, local + 30)
    if (head.byteLength < 30 || u32(head, 0) !== 0x04034b50) return null
    const from = local + 30 + u16(head, 26) + u16(head, 28)
    const body = file.slice(from, from + packed)
    out.push({ name, stream: () => (method === 0 ? body.stream() : body.stream().pipeThrough(new DecompressionStream('deflate-raw'))) })
  }
  return out
}
