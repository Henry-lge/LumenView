import { template } from './words'

/** What the beginning of a file says. The program checks it again, this is only for asking before it. */
export function headOf(source: string): { id: string; title: string; card: boolean; draws: boolean } | null {
  const text = /^# \/\/\/ lumenview\r?\n((?:#.*\r?\n)+?)# \/\/\/\s*$/m.exec(source)?.[1]
  try {
    const x = JSON.parse((text ?? '').replace(/^#/gm, '')) as { id?: unknown; title?: unknown; card?: unknown; draws?: unknown }
    return typeof x.id === 'string' && typeof x.title === 'string' ? { id: x.id, title: x.title, card: x.card === true, draws: x.draws !== false } : null
  } catch {
    return null
  }
}

/** A first text that works, with an id that nothing else has. */
export function newPlugin(title: string, taken: readonly string[]): string {
  const base = title.toLowerCase().normalize('NFD').replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 30) || 'plugin'
  let id = base
  for (let n = 2; taken.includes(id); n++) id = `${base}-${n}`
  const name = id === base ? title : `${title} ${id.slice(base.length + 1)}`
  return template.replaceAll('NAME', id).replaceAll('TITLE', name.replace(/["\\]/g, ''))
}
