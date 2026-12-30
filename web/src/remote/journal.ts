import type { DeskStore } from '../desk'
import type { Entry } from '../journal/store'
import { longestOwn, mostOwn, ownTag } from '../journal/tags'
import type { Hours } from '../analysis/hours'
import { type Grouping, groupings, groupsOf, type Trade } from '../journal/trades'
import { statsOf } from '../practice/stats'
import { Refused } from './refused'

/** What the commands need of `journal/store.ts`. */
export interface Diary {
  trades: () => Trade[] | null
  entries: () => Record<string, Entry> | null
  /** The broker account that notes belong to, null while none can be written. */
  owner: () => string | null
  write: (account: string, position: string, note: string) => Promise<void>
  /** Replaces the user's own tags. */
  writeTags: (account: string, position: string, own: string[]) => Promise<void>
  utc: (time: number) => number
  hours: () => Hours
  tagger: (trades: readonly Trade[]) => (x: Trade) => readonly string[]
  /** Milliseconds on the server's clock. */
  now: () => number
}

const day = 86_400_000
const mostTrades = 200
const weekdays = ['sunday', 'monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday']
const round = (x: number | null) => (x === null ? null : Number(x.toFixed(2)))

function numbers(trades: Trade[]) {
  const s = statsOf(trades)
  return { trades: s.trades, profit: round(s.profit), wonPercent: s.won === null ? null : round(s.won * 100), profitFactor: round(s.factor), average: round(s.average), drawdown: round(s.drawdown) }
}

export function journalCommands(diary: Diary, desk: DeskStore, account: () => string): Record<string, (args: Record<string, any>) => unknown> {
  const known = () => {
    const trades = diary.trades()
    if (!trades) throw new Refused('notSent', 'the trades are not loaded yet. Try again in a few seconds')
    return trades
  }
  const writable = (position: string) => {
    const [owner, entries] = [diary.owner(), diary.entries()]
    if (!owner || !entries) throw new Refused('notSent', 'this can only be written for the account at the broker, once the journal is loaded')
    if (!known().some((x) => x.position === position)) throw new Refused('notFound', 'there is no closed trade with this position, see get_journal')
    return { owner, entries }
  }
  return {
    get_journal({ days = 30, symbol, groupBy }) {
      if (!(days > 0 && days <= 366)) throw new Refused('invalidArgument', 'days must be above 0 and at most 366')
      if (groupBy !== undefined && !groupings.includes(groupBy)) throw new Refused('invalidArgument', `groupBy must be one of ${groupings.join(', ')}`)
      const own = account()
      // An account of the window has a clock of its own in the replay.
      const list = known().filter((x) => (own !== 'broker' || x.closeTime >= diary.now() - days * day) && (symbol === undefined || x.symbol === symbol))
      const done = list.filter((x) => !x.open)
      const entries = own === 'broker' ? diary.entries() : null
      const tags = diary.tagger(known())
      const nameOf = (key: string) => (groupBy === 'weekday' && key !== 'unknown' ? weekdays[Number(key)]! : key)
      return {
        account: own, total: numbers(done),
        ...(groupBy && { groups: groupsOf(done, groupBy as Grouping, diary.utc, tags, diary.hours()).map((g) => ({
          [groupBy]: nameOf(g.key), ...numbers(g.trades), ...(groupBy === 'tag' && { without: numbers(done.filter((x) => !g.trades.includes(x))) }),
        })) }),
        trades: list.slice(-mostTrades).map((all) => [all, tags(all)] as const).map(([{ fills: _, open, ...x }, own]) => ({ ...x, profit: round(x.profit), costs: round(x.costs), partlyOpen: open, note: entries?.[x.position]?.note ?? '', tags: own })),
        truncated: list.length > mostTrades,
      }
    },
    async set_journal_note({ position, note }) {
      const { owner, entries } = writable(position)
      if (note.length > 10_000) throw new Refused('invalidArgument', 'a note can have at most 10000 characters')
      const before = entries[position]?.note ?? ''
      await diary.write(owner, position, note)
      return { position, note, before }
    },
    async set_journal_tags({ position, tags }) {
      const { owner, entries } = writable(position)
      const own = [...new Set((tags as string[]).map(ownTag))]
      if (own.length > mostOwn || own.includes(null)) throw new Refused('invalidArgument', `at most ${mostOwn} tags with 1 to ${longestOwn} characters each, and none with the name of an automatic one`)
      const before = entries[position]?.own ?? []
      await diary.writeTags(owner, position, own as string[])
      return { position, tags: own, before }
    },
    mark_history({ on }) {
      desk.prefer({ trades: on === true })
      return { on: desk.snapshot().planning.trades }
    },
  }
}
