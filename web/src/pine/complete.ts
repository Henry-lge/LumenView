import { highlight, words } from './highlight'
import type { Name } from './protocol'

// What the editor offers while you type. The names come from the engine, so it
// never offers one that does not work here.

export interface Offer {
  name: string
  /** What a function takes. */
  params?: string[]
  /** 'own': from this script, 'argument': of the call around the caret. */
  kind: 'function' | 'value' | 'word' | 'own' | 'argument'
}
export interface Offers {
  /** Where the word begins that an offer replaces. */
  from: number
  list: Offer[]
}

const most = 60
const beforeWord = /[A-Za-z_][\w.]*$/

/** Whether something is typed there that is no code. */
function isText(line: string): boolean {
  // The word at the end decides, so one is added.
  const last = highlight(`${line}x`).at(-1)
  return last?.[0] === 'comment' || last?.[0] === 'string'
}
const lineTo = (source: string, caret: number) => source.slice(source.lastIndexOf('\n', caret - 1) + 1, caret)

/** The variables and functions a script declares. */
export function ownNames(source: string, except = ''): Offer[] {
  const found = new Map<string, Offer>()
  const add = (name: string, params?: string[]) => {
    if (name !== except && name !== '_' && !words.includes(name)) found.set(name, { name, kind: 'own', ...(params && { params }) })
  }
  for (const line of source.split('\n')) {
    const code = highlight(line).filter(([kind]) => kind !== 'comment' && kind !== 'string').map(([, text]) => text).join('')
    const made = /^\s*(?:export\s+)?(?:method\s+)?([A-Za-z_]\w*)\s*\(([^()]*)\)\s*=>/.exec(code)
    if (made) {
      add(made[1]!, made[2]!.split(',').map((p) => p.split('=')[0]!.trim().split(/\s+/).at(-1)!).filter(Boolean))
      continue
    }
    const several = /^\s*\[([\w\s,]+)\]\s*=[^=]/.exec(code)
    if (several) several[1]!.split(',').forEach((n) => add(n.trim()))
    const one = /^\s*(?:(?:varip|var|const|simple|series|input|[A-Za-z_][\w.]*(?:<[^>]*>)?(?:\[\])?)\s+)*([A-Za-z_]\w*)\s*=(?![=>])/.exec(code)
    if (one) add(one[1]!)
    const loop = /^\s*for\s+\[?\s*([A-Za-z_]\w*)(?:\s*,\s*([A-Za-z_]\w*))?/.exec(code)
    for (const name of loop?.slice(1) ?? []) if (name) add(name)
  }
  return [...found.values()]
}

/** The call the caret is in, and which of its arguments. */
export function callAt(source: string, caret: number): { name: string; index: number; named: string | null } | null {
  // A call can go over several lines, but not over an empty one.
  const start = Math.max(source.lastIndexOf('\n\n', caret - 1) + 1, 0)
  // Brackets in texts and comments do not count.
  const code = highlight(source.slice(start, caret)).map(([kind, text]) => (kind === 'comment' || kind === 'string' ? text.replace(/[^\n]/g, ' ') : text)).join('')
  let depth = 0
  let index = 0
  let from = -1
  for (let i = code.length - 1; i >= 0; i--) {
    const c = code[i]!
    if (c === ')' || c === ']') depth++
    else if (c === '(' || c === '[') {
      if (depth > 0) {
        depth--
        continue
      }
      const name = c === '(' && /([A-Za-z_][\w.]*)\s*$/.exec(code.slice(0, i))
      if (name && !words.includes(name[1]!)) {
        const now = code.slice(from < 0 ? i + 1 : from)
        return { name: name[1]!, index, named: /^\s*([A-Za-z_]\w*)\s*=(?!=)/.exec(now)?.[1] ?? null }
      }
      // Only a bracket within an argument.
      index = 0
      from = -1
    } else if (c === ',' && depth === 0) {
      index++
      if (from < 0) from = i + 1
    }
  }
  return null
}

/** Letters after the last dot. Of those that fit, the shortest is meant most often: sma before small. */
const short = (name: string) => name.length - name.lastIndexOf('.')

/** Lower is better, null: does not fit. */
function rank(name: string, typed: string): number | null {
  const [own, want] = [name.toLowerCase(), typed.toLowerCase()]
  if (own.startsWith(want)) return name.startsWith(typed) ? 0 : 1
  // "sma" finds ta.sma.
  if (own.slice(own.lastIndexOf('.') + 1).startsWith(want)) return 2
  return want.length > 2 && own.includes(want) ? 3 : null
}

/** What fits at the caret. `asked`: with the key for it, so also without a letter. */
export function offersAt(source: string, caret: number, names: Name[], asked = false): Offers | null {
  const line = lineTo(source, caret)
  if (isText(line)) return null
  const typed = beforeWord.exec(line)?.[0] ?? ''
  // Numbers such as 1.5e are no names.
  if ((!typed && !asked) || /\d$/.test(line.slice(0, line.length - typed.length))) return null
  const from = caret - typed.length
  const own = ownNames(source, typed)
  const call = callAt(source, from)
  const params = call && call.named === null ? (own.find((n) => n.name === call.name) ?? names.find((n) => n.name === call.name))?.params : undefined
  const all: Offer[] = [
    ...(params ?? []).filter((p) => p !== '*').map((name) => ({ name, kind: 'argument' as const })),
    ...own,
    ...words.map((name) => ({ name, kind: 'word' as const })),
    ...names.map((n) => ({ ...n, kind: n.params ? 'function' as const : 'value' as const })),
  ]
  const fitting = all.flatMap((offer, i) => {
    const r = typed ? rank(offer.name, typed) : 0
    return r === null ? [] : [{ offer, r, i }]
  })
  const list = fitting.sort((a, b) => a.r - b.r || (a.r === 2 ? short(a.offer.name) - short(b.offer.name) : 0) || a.i - b.i).slice(0, most).map((x) => x.offer)
  // Nothing left to complete.
  if (list.length === 0 || (list.length === 1 && list[0]!.name === typed && !list[0]!.params)) return null
  return { from, list }
}

/** What an offer writes, and how far the caret goes back from its end. */
export function written(offer: Offer, after: string): { text: string; back: number } {
  if (offer.kind === 'argument') return { text: `${offer.name} = `, back: 0 }
  if (!offer.params || /^\s*\(/.test(after)) return { text: offer.name, back: 0 }
  return { text: `${offer.name}()`, back: offer.params.length ? 1 : 0 }
}

/** How far the line after this one is indented. */
export function indentAfter(line: string): string {
  const own = /^[ \t]*/.exec(line)![0]
  const code = line.replace(/\/\/.*$/, '').trim()
  return code.endsWith('=>') || /^(?:if|else|for|while)\b/.test(code) || /(?:=|^)\s*(?:switch|if|for|while)\b[^\n]*$/.test(code) ? `${own}    ` : own
}
