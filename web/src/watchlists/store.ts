import { useSyncExternalStore } from 'react'
import { api } from '../api'

/** A heading. What follows belongs to it, up to the next one. */
export interface Group { group: string; closed: boolean }
export interface Entry { symbol: string; color: string | null }
export type Item = Group | Entry
export interface List { id: string; name: string; color: string | null; items: Item[] }

export const views = ['day', 'quotes'] as const
export type View = (typeof views)[number]

export interface Book { lists: List[]; active: string; view: View }

export const colors = ['#f23645', '#ff9800', '#e8c547', '#089981', '#4fc3d9', '#4c8dff', '#bf52cb', '#a0a6b2']
/** MAX_WATCHLIST in crates/core/src/app.rs. */
export const mostSymbols = 200
export const mostLists = 30
const mostName = 40

export const isGroup = (item: Item): item is Group => 'group' in item
export const symbolsOf = (list: List): string[] => list.items.flatMap((i) => (isGroup(i) ? [] : [i.symbol]))
export const activeOf = (book: Book): List => book.lists.find((l) => l.id === book.active)!
export const cleanName = (name: string) => name.trim().slice(0, mostName)

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const isText = (x: unknown): x is string => typeof x === 'string' && x !== ''
const colorOf = (x: unknown) => (typeof x === 'string' && /^#[0-9a-f]{6}$/i.test(x) ? x : null)

function readItems(value: unknown): Item[] {
  const symbols = new Set<string>()
  const groups = new Set<string>()
  return (Array.isArray(value) ? value : []).flatMap((i): Item[] => {
    if (!isRecord(i)) return []
    if (isText(i.group) && !groups.has(i.group)) {
      groups.add(i.group)
      return [{ group: i.group, closed: i.closed === true }]
    }
    if (!isText(i.symbol) || symbols.has(i.symbol) || symbols.size >= mostSymbols) return []
    symbols.add(i.symbol)
    return [{ symbol: i.symbol, color: colorOf(i.color) }]
  })
}

/** Takes what it understands. `shown` is the list that gets quotes, and right where both differ. */
export function readBook(saved: unknown, shown: string[], name: string): Book {
  const value = isRecord(saved) && saved.version === 1 ? saved : {}
  const seen = new Set<string>()
  const lists = (Array.isArray(value.lists) ? value.lists : []).flatMap((l): List[] => {
    if (!isRecord(l) || !isText(l.id) || !isText(l.name) || seen.has(l.id)) return []
    seen.add(l.id)
    return [{ id: l.id, name: l.name, color: colorOf(l.color), items: readItems(l.items) }]
  })
  if (lists.length === 0) lists.push({ id: 'first', name, color: null, items: [] })
  const active = lists.find((l) => l.id === value.active)?.id ?? lists[0]!.id
  return withSymbols({ lists, active, view: views.find((v) => v === value.view) ?? 'day' }, active, shown, true)
}

const changeList = (book: Book, id: string, change: (l: List) => List): Book => ({ ...book, lists: book.lists.map((l) => (l.id === id ? change(l) : l)) })

/** Gives a list exactly these symbols. Those it had stay where they are, new ones come at the end. */
export function withSymbols(book: Book, id: string, symbols: string[], keepUnknown = false): Book {
  return changeList(book, id, (l) => {
    const had = new Set(symbolsOf(l))
    const wanted = new Set(symbols)
    // What this broker does not have right now never gets quotes, but is no reason to lose it.
    const stays = l.items.filter((i) => isGroup(i) || wanted.has(i.symbol) || keepUnknown)
    return { ...l, items: [...stays, ...symbols.filter((s) => !had.has(s)).map((symbol): Entry => ({ symbol, color: null }))] }
  })
}

export const change = {
  list: changeList,
  add(book: Book, name: string): Book {
    const list: List = { id: crypto.randomUUID(), name: cleanName(name), color: null, items: [] }
    return { ...book, lists: [...book.lists, list], active: list.id }
  },
  /** The last one stays. */
  drop(book: Book, id: string): Book {
    const lists = book.lists.filter((l) => l.id !== id)
    if (lists.length === 0) return book
    return { ...book, lists, active: book.active === id ? lists[0]!.id : book.active }
  },
  remove: (list: List, at: number): List => ({ ...list, items: list.items.filter((_, i) => i !== at) }),
  color: (list: List, at: number, color: string | null): List => ({ ...list, items: list.items.map((item, i) => (i === at && !isGroup(item) ? { ...item, color } : item)) }),
  /** Puts one item before another. `to` can be the end. A group takes its symbols along and never splits another one. */
  move(list: List, from: number, to: number): List {
    if (list.items[from] && isGroup(list.items[from])) return moveGroup(list, from, to)
    const items = [...list.items]
    const [item] = items.splice(from, 1)
    if (!item) return list
    items.splice(to > from ? to - 1 : to, 0, item)
    return { ...list, items }
  },
  /** null if there is a group of this name. */
  group(list: List, name: string, at = list.items.length): List | null {
    const group = cleanName(name)
    if (!group || list.items.some((i) => isGroup(i) && i.group === group)) return null
    return { ...list, items: [...list.items.slice(0, at), { group, closed: false }, ...list.items.slice(at)] }
  },
  rename(list: List, at: number, name: string): List {
    const group = cleanName(name)
    if (!group || list.items.some((i) => isGroup(i) && i.group === group)) return list
    return { ...list, items: list.items.map((item, i) => (i === at && isGroup(item) ? { ...item, group } : item)) }
  },
  fold: (list: List, at: number): List => ({ ...list, items: list.items.map((item, i) => (i === at && isGroup(item) ? { ...item, closed: !item.closed } : item)) }),
  /** Puts a symbol at the end of a group, null for the part before all groups. */
  into(list: List, symbol: string, group: string | null): List {
    const from = list.items.findIndex((i) => !isGroup(i) && i.symbol === symbol)
    const head = group === null ? -1 : list.items.findIndex((i) => isGroup(i) && i.group === group)
    if (from < 0 || (group !== null && head < 0)) return list
    return change.move(list, from, endOf(list, head))
  },
}

/** Where the group that begins here ends. */
export function endOf(list: List, head: number): number {
  const next = list.items.findIndex((i, at) => at > head && isGroup(i))
  return next < 0 ? list.items.length : next
}

function moveGroup(list: List, from: number, to: number): List {
  const end = endOf(list, from)
  // The next beginning of a group.
  let at = to
  while (at < list.items.length && !isGroup(list.items[at]!)) at++
  if (at >= from && at <= end) return list
  const block = list.items.slice(from, end)
  const rest = [...list.items.slice(0, from), ...list.items.slice(end)]
  rest.splice(at > from ? at - block.length : at, 0, ...block)
  return { ...list, items: rest }
}

/** Where an item goes one step up or down, null if there is none. */
export function stepOf(list: List, at: number, by: -1 | 1): number | null {
  const { items } = list
  if (!isGroup(items[at]!)) return by < 0 ? (at > 0 ? at - 1 : null) : at < items.length - 1 ? at + 2 : null
  if (by > 0) return endOf(list, at) < items.length ? endOf(list, endOf(list, at)) : null
  const before = items.findLastIndex((i, j) => j < at && isGroup(i))
  return before < 0 ? null : before
}

interface Row { item: Item; at: number; count: number }

/** Where each symbol of a list lies, without the folded ones. */
export function rowsOf(list: List): Row[] {
  let hidden = false
  return list.items.flatMap((item, at): Row[] => {
    if (!isGroup(item)) return hidden ? [] : [{ item, at, count: 0 }]
    hidden = item.closed
    return [{ item, at, count: endOf(list, at) - at - 1 }]
  })
}

/** The lists of one broker. */
export class WatchlistStore {
  private book: Book
  private kept: Book
  private symbols: string[]
  private listeners = new Set<() => void>()
  private saving: Promise<void> = Promise.resolve()

  constructor(saved: unknown, shown: string[], private known: (symbol: string) => boolean, name: string, private store: (symbols: string[], lists: unknown) => Promise<void> = api.setWatchlist) {
    this.book = this.kept = readBook(saved, shown, name)
    this.symbols = this.shown()
  }

  subscribe = (fn: () => void) => {
    this.listeners.add(fn)
    return () => void this.listeners.delete(fn)
  }
  snapshot = () => this.book
  /** The symbols of the active list that this broker has. The same array as long as they are the same. */
  active = () => this.symbols

  /** Shows it at once. Goes back and fails if the program did not store it. */
  set(next: Book): Promise<void> {
    this.publish(next)
    const saved = this.saving.then(async () => {
      try {
        const { lists, active, view } = next
        await this.store(symbolsOf(activeOf(next)).filter(this.known), { version: 1, lists, active, view })
        this.kept = next
      } catch (err) {
        // Not over a newer change, which is stored after this one.
        if (this.book === next) this.publish(this.kept)
        throw err
      }
    })
    this.saving = saved.catch(() => {})
    return saved
  }

  edit(what: (book: Book) => Book) {
    void this.set(what(this.book)).catch(() => {})
  }
  editList(id: string, what: (list: List) => List) {
    this.edit((b) => changeList(b, id, what))
  }

  /** For everything that knows only one list. */
  setSymbols = (symbols: string[]): Promise<void> => {
    const unknown = symbolsOf(activeOf(this.book)).filter((s) => !this.known(s))
    return this.set(withSymbols(this.book, this.book.active, [...symbols, ...unknown]))
  }

  private shown = () => symbolsOf(activeOf(this.book)).filter(this.known)

  private publish(book: Book) {
    this.book = book
    const symbols = this.shown()
    if (symbols.join('\n') !== this.symbols.join('\n')) this.symbols = symbols
    this.listeners.forEach((f) => f())
  }
}

export const useWatchlists = (store: WatchlistStore): Book => useSyncExternalStore(store.subscribe, store.snapshot)
