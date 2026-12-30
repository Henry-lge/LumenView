import type { IconName } from '../icons'

// Which cards the page on the right shows. Only the choice is here: what a card
// is stands in `cards.tsx`, its words in `words.ts`.

/** In the order of the library. A new card needs an entry here, in `cardWords` and in `cards.tsx`. */
export const cardIds = ['setup', 'bias', 'liquidity', 'depth', 'walls', 'pulse', 'spots', 'divergences', 'execution', 'volume', 'rates', 'sentiment', 'strength', 'cot', 'correlation', 'leadLag', 'smt', 'sessions', 'regime', 'expected', 'volatility', 'barrier', 'triggers', 'rules', 'equity', 'sources', 'rulesLog', 'rulesHistory', 'rulesDays', 'monteCarlo', 'excursions', 'exposure'] as const
export type CardId = (typeof cardIds)[number]

/** What the user can put into a view with one click. Until then it is empty. */
export const suggested = {
  start: ['setup', 'bias', 'liquidity'],
  orderflow: ['pulse', 'spots', 'divergences', 'execution', 'volume'],
  markets: ['rates', 'sentiment', 'strength', 'cot', 'correlation', 'leadLag', 'smt'],
  statistics: ['sessions', 'volume', 'regime', 'expected', 'volatility', 'barrier', 'triggers'],
  // Side by side the second half begins with the history.
  account: ['rules', 'equity', 'rulesLog', 'excursions', 'sources', 'rulesHistory', 'rulesDays', 'monteCarlo', 'exposure'],
} satisfies Record<string, CardId[]> as Record<BuiltIn, CardId[]>
export type BuiltIn = 'start' | 'orderflow' | 'markets' | 'statistics' | 'account'

const icons: Record<BuiltIn, IconName> = { start: 'crosshair', orderflow: 'activity', markets: 'globe', statistics: 'chart-column', account: 'shield' }

/** The card of a plugin, by the id of that plugin. */
export type PluginCard = `plugin:${string}`
export type AnyCard = CardId | PluginCard
export const isPlugin = (card: string): card is PluginCard => /^plugin:[a-z0-9-]{1,40}$/.test(card)
export const pluginOf = (card: PluginCard) => card.slice('plugin:'.length)

export interface OwnView { id: string; name: string; cards: AnyCard[] }

export interface Views {
  /** The one that is open. */
  view: string
  /** The cards of the built-in ones. All others are empty. */
  changed: Partial<Record<BuiltIn, AnyCard[]>>
  own: OwnView[]
  /** Cards of each view that only show their sentence. */
  folded: Record<string, AnyCard[]>
  /** Older versions left out what the user had not changed, and showed the suggestion. This tells that nothing is left out. */
  filled: true
}

export interface ViewInfo { id: string; icon: IconName; cards: AnyCard[]; builtIn: BuiltIn | null; name: string | null; changed: boolean }

/** So that the menu and the keys do not run out. */
export const mostOwn = 20

const builtIns = Object.keys(suggested) as BuiltIn[]
const isBuiltIn = (id: string): id is BuiltIn => (builtIns as string[]).includes(id)
const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
/** Those that this version knows, each once. */
const readCards = (x: unknown): AnyCard[] => ([...new Set(Array.isArray(x) ? x : [])].filter((c): c is AnyCard => typeof c === 'string' && ((cardIds as readonly string[]).includes(c) || isPlugin(c))))

/** `bare`: of somebody who began with an empty program. */
export function readViews(saved: unknown, bare = false): Views {
  const value = isRecord(saved) ? saved : {}
  const own = (Array.isArray(value.own) ? value.own : []).filter(isRecord)
    .flatMap((x) => (typeof x.id === 'string' && x.id && !isBuiltIn(x.id) && typeof x.name === 'string' && x.name ? [{ id: x.id, name: x.name, cards: readCards(x.cards) }] : []))
    .filter((x, i, all) => all.findIndex((o) => o.id === x.id) === i).slice(0, mostOwn)
  const views: Views = {
    view: 'start', own, filled: true,
    changed: Object.fromEntries(Object.entries({ ...(!bare && value.filled !== true && suggested), ...(isRecord(value.changed) && value.changed) }).filter(([id, x]) => isBuiltIn(id) && Array.isArray(x)).map(([id, x]) => [id, readCards(x)])),
    folded: Object.fromEntries(Object.entries(isRecord(value.folded) ? value.folded : {}).map(([id, x]) => [id, readCards(x)])),
  }
  return allViews(views).some((x) => x.id === value.view) ? { ...views, view: value.view as string } : views
}

/** In the order of the menu and of Ctrl 1 to 9. */
export const allViews = (v: Views): ViewInfo[] => [
  ...builtIns.map((id): ViewInfo => ({
    id, icon: icons[id], cards: v.changed[id] ?? [], builtIn: id, name: null, changed: !!v.changed[id]?.length,
  })),
  ...v.own.map((o): ViewInfo => ({ id: o.id, icon: 'star', cards: o.cards, builtIn: null, name: o.name, changed: false })),
]

export const openView = (v: Views): ViewInfo => allViews(v).find((x) => x.id === v.view) ?? allViews(v)[0]!

export const setCards = (v: Views, id: string, cards: AnyCard[]): Views => (isBuiltIn(id)
  ? { ...v, changed: { ...v.changed, [id]: cards } }
  : { ...v, own: v.own.map((o) => (o.id === id ? { ...o, cards } : o)) })

const cardsOf = (v: Views, id: string) => allViews(v).find((x) => x.id === id)?.cards ?? []

export const addCard = (v: Views, id: string, card: AnyCard): Views => (cardsOf(v, id).includes(card) ? v : setCards(v, id, [...cardsOf(v, id), card]))
export const removeCard = (v: Views, id: string, card: AnyCard): Views => setCards(v, id, cardsOf(v, id).filter((c) => c !== card))

/** Out of all views, for a card whose plugin is gone. */
export const dropCard = (v: Views, card: AnyCard): Views => allViews(v).filter((x) => x.cards.includes(card)).reduce((all, x) => removeCard(all, x.id, card), v)
/** Into the open view, if it is in none. */
export const bringCard = (v: Views, card: AnyCard): Views => (allViews(v).some((x) => x.cards.includes(card)) ? v : addCard(v, openView(v).id, card))

/** Puts a card where another one is, or at the end with null. */
export function moveCard(v: Views, id: string, card: AnyCard, to: AnyCard | null): Views {
  const cards = cardsOf(v, id)
  if (card === to || !cards.includes(card)) return v
  const rest = cards.filter((c) => c !== card)
  // Downwards it goes behind the other one, or it could never be the last.
  const at = to === null ? rest.length : rest.indexOf(to) + (cards.indexOf(card) < cards.indexOf(to) ? 1 : 0)
  return setCards(v, id, [...rest.slice(0, at), card, ...rest.slice(at)])
}

/** Takes all cards out. An own view goes away. */
export function resetView(v: Views, id: string): Views {
  const folded = Object.fromEntries(Object.entries(v.folded).filter(([k]) => k !== id))
  if (!isBuiltIn(id)) return { ...v, folded, own: v.own.filter((o) => o.id !== id), view: v.view === id ? 'start' : v.view }
  const changed = Object.fromEntries(Object.entries(v.changed).filter(([k]) => k !== id))
  return { ...v, folded, changed }
}

/** Only what the program suggests, whatever was in there. */
export const suggest = (v: Views, id: BuiltIn): Views => setCards(resetView(v, id), id, suggested[id])

export const addView = (v: Views, id: string, name: string): Views =>
  (v.own.length >= mostOwn || !name.trim() ? v : { ...v, view: id, own: [...v.own, { id, name: name.trim().slice(0, 40), cards: [] }] })

export function foldCard(v: Views, id: string, card: AnyCard): Views {
  const folded = v.folded[id] ?? []
  return { ...v, folded: { ...v.folded, [id]: folded.includes(card) ? folded.filter((c) => c !== card) : [...folded, card] } }
}

/** For two columns: the first half on the left, a middle one on the right. */
export function columnsOf(cards: AnyCard[]): [AnyCard[], AnyCard[]] {
  const half = Math.max(1, Math.floor(cards.length / 2))
  return [cards.slice(0, half), cards.slice(half)]
}
