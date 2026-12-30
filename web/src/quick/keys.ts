import type { Kind } from '../chart/drawings'

export type Action =
  /** Types on in the search for symbols. */
  | { do: 'symbol'; text: string }
  /** The quick search, with what was typed already or only for indicators. */
  | { do: 'find'; text: string; only?: 'indicator' }
  | { do: 'help' }
  | { do: 'draw'; kind: Kind }
  | { do: 'alarm' }
  | { do: 'keep' }
  | { do: 'step'; by: 1 | -1 }
  | { do: 'chart'; at: number }
  /** One candle on or back in the replay. */
  | { do: 'replay'; by: 1 | -1 }
  /** Only opens a draft. */
  | { do: 'draft'; side: 'buy' | 'sell' }
  /** Takes the permission away from the AI. */
  | { do: 'stop' }
  /** The voice of the alarms. */
  | { do: 'mute' }
  /** A view of the analysis. */
  | { do: 'view'; at: number }

export type Key = Pick<KeyboardEvent, 'key' | 'code' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey' | 'repeat' | 'defaultPrevented' | 'isComposing'>

export const groups = ['chart', 'draw', 'trade'] as const
export type Group = (typeof groups)[number]
interface Command {
  group: Group
  /** As it is before the user changes it. null: none. */
  keys: string | null
  /** With a range, `keys` ends with `#` and stands for the digits from 1 on, and this gets the digit. */
  run: Action | ((digit: number) => Action)
  /** How many digits. */
  range?: number
  /** Goes on while the key is held down. */
  repeats?: true
}

/**
 * Everything that has a shortcut, in the order of the page in the options. To
 * add one: a line here, its name in `words.ts` and what it does in `Workspace`.
 * If two have the same keys, the first one that the user did not change counts.
 */
export const commands = {
  find: { group: 'chart', keys: 'Ctrl+K', run: { do: 'find', text: '' } },
  indicator: { group: 'chart', keys: '/', run: { do: 'find', text: '', only: 'indicator' } },
  alarm: { group: 'chart', keys: 'Alt+A', run: { do: 'alarm' } },
  chart: { group: 'chart', keys: 'Alt+#', range: 8, run: (n: number) => ({ do: 'chart', at: n - 1 }) },
  view: { group: 'chart', keys: 'Ctrl+#', range: 9, run: (n: number) => ({ do: 'view', at: n - 1 }) },
  forward: { group: 'chart', keys: '.', repeats: true, run: { do: 'replay', by: 1 } },
  back: { group: 'chart', keys: ',', repeats: true, run: { do: 'replay', by: -1 } },
  next: { group: 'chart', keys: 'Alt+ArrowDown', repeats: true, run: { do: 'step', by: 1 } },
  previous: { group: 'chart', keys: 'Alt+ArrowUp', repeats: true, run: { do: 'step', by: -1 } },
  keep: { group: 'chart', keys: 'Alt+W', run: { do: 'keep' } },
  help: { group: 'chart', keys: '?', run: { do: 'help' } },
  trend: { group: 'draw', keys: 'Alt+T', run: { do: 'draw', kind: 'trend' } },
  horizontal: { group: 'draw', keys: 'Alt+H', run: { do: 'draw', kind: 'horizontal' } },
  rectangle: { group: 'draw', keys: 'Alt+R', run: { do: 'draw', kind: 'rectangle' } },
  vertical: { group: 'draw', keys: 'Alt+V', run: { do: 'draw', kind: 'vertical' } },
  fibonacci: { group: 'draw', keys: 'Alt+F', run: { do: 'draw', kind: 'fibonacci' } },
  buy: { group: 'trade', keys: null, run: { do: 'draft', side: 'buy' } },
  sell: { group: 'trade', keys: null, run: { do: 'draft', side: 'sell' } },
  stop: { group: 'trade', keys: null, run: { do: 'stop' } },
  mute: { group: 'trade', keys: 'Alt+M', run: { do: 'mute' } },
} satisfies Record<string, Command>
export type CommandId = keyof typeof commands
const all: Record<CommandId, Command> = commands
export const commandIds = Object.keys(commands) as CommandId[]
export const groupOf = (id: CommandId) => all[id].group
export const defaultOf = (id: CommandId) => all[id].keys

/** What the user changed. null: that one has no keys. */
export type Shortcuts = Partial<Record<CommandId, string | null>>
export const keysOf = (own: Shortcuts, id: CommandId): string | null => (Object.hasOwn(own, id) ? own[id]! : all[id].keys)

/** The name of what was pressed, null for what only changes others. Letters as they are on the key: with Alt a Mac writes other signs. */
export function nameOf(e: Key): string | null {
  if (['Control', 'Shift', 'Alt', 'Meta', 'AltGraph', 'Dead', 'CapsLock', 'Process', 'Unidentified'].includes(e.key)) return null
  const ctrl = e.ctrlKey || e.metaKey
  // With both, it is AltGr and writes a sign.
  if (ctrl && e.altKey) return null
  const sign = [...e.key].length === 1
  const letter = e.altKey && !/^[a-z0-9]$/i.test(e.key) && /^Key[A-Z]$/.test(e.code) ? e.code[3]! : e.key === ' ' ? 'Space' : sign ? e.key.toUpperCase() : e.key
  // Shift belongs to a sign like "?", but not to a letter or to a key like F2.
  const shift = e.shiftKey && (!sign || /^\p{L}$/u.test(e.key) || e.key === ' ')
  return [ctrl && 'Ctrl', e.altKey && 'Alt', shift && 'Shift', letter].filter(Boolean).join('+')
}

/** Keys that have a meaning of their own everywhere, or belong to the browser or the system. */
const taken = [
  'Enter', 'Escape', 'Tab', 'Shift+Tab', 'Space', 'Backspace', 'Delete', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Shift+ArrowLeft', 'Shift+ArrowRight', 'Home', 'End', 'PageUp', 'PageDown', 'ContextMenu',
  'F5', 'F11', 'F12', 'Alt+F4', 'Alt+Tab', 'Ctrl+Tab', 'Ctrl+Enter', 'Ctrl+Space', ...[...'ACFLNPQRSTVWXYZ'].map((x) => `Ctrl+${x}`), 'Ctrl+Shift+Z',
]
/** Whether the user can give these keys to a command. Digits alone are the timeframes. */
export const isFree = (keys: string, id: CommandId) =>
  !taken.includes(keys) && !/^\d$/.test(keys) && !keys.startsWith('Shift+') && (all[id].range === undefined || /^(Ctrl|Alt)\+(Shift\+)?\d$/.test(keys))
/** What a command gets if the user presses this. */
export const asRange = (keys: string, id: CommandId) => (all[id].range === undefined ? keys : keys.replace(/\d$/, '#'))

/** The single keys that an entry stands for. */
const single = (keys: string, id: CommandId) => (keys.endsWith('#') ? Array.from({ length: all[id].range ?? 9 }, (_, i) => keys.replace('#', String(i + 1))) : [keys])

/** The commands that want the same keys as this one, without itself. */
export function rivals(own: Shortcuts, id: CommandId): CommandId[] {
  const mine = keysOf(own, id)
  if (mine === null) return []
  const wanted = new Set(single(mine, id))
  return commandIds.filter((other) => {
    const keys = other === id ? null : keysOf(own, other)
    return keys !== null && single(keys, other).some((k) => wanted.has(k))
  })
}

/** The commands in the order in which they get their keys. */
const ranked = (own: Shortcuts) => [...commandIds].sort((a, b) => Number(Object.hasOwn(own, a)) - Number(Object.hasOwn(own, b)))
/** Whether another command gets the keys of this one. */
export function loses(own: Shortcuts, id: CommandId): boolean {
  const order = ranked(own)
  return rivals(own, id).some((other) => order.indexOf(other) < order.indexOf(id))
}

/** Takes what it understands. */
export function readShortcuts(value: unknown): Shortcuts {
  if (typeof value !== 'object' || value === null) return {}
  const saved = value as Record<string, unknown>
  return Object.fromEntries(commandIds.flatMap((id) => {
    const keys = Object.hasOwn(saved, id) ? saved[id] : undefined
    const fits = typeof keys === 'string' && keys !== '' && keys.length < 30 && isFree(keys.replace(/#$/, '1'), id) && keys.endsWith('#') === (all[id].range !== undefined)
    return keys === null || fits ? [[id, keys]] : []
  })) as Shortcuts
}

/**
 * What a key means outside of fields and dialogs. Nothing here sends an
 * order: Enter and Escape for those are in `trading/keys.ts`.
 */
export function actionOf(e: Key, typing: boolean, own: Shortcuts = {}): Action | null {
  if (e.defaultPrevented || e.isComposing) return null
  const name = nameOf(e)
  if (!name) return null
  // In a field only what surely writes nothing.
  if (typing && !name.startsWith('Ctrl+')) return null
  for (const id of ranked(own)) {
    const keys = keysOf(own, id)
    const at = keys === null ? -1 : single(keys, id).indexOf(name)
    if (at < 0) continue
    const { run, repeats } = all[id]
    if (e.repeat && !repeats) return null
    return typeof run === 'function' ? run(at + 1) : run
  }
  if (typing || e.ctrlKey || e.metaKey || e.altKey || e.repeat || [...e.key].length !== 1) return null
  if (/\d/.test(e.key)) return { do: 'find', text: e.key }
  return /[\p{L}#]/u.test(e.key) ? { do: 'symbol', text: e.key } : null
}
