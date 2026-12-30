import type { Notice } from '../pine/store'

// What tells the user something, and in which way. The words are in `words.ts`.

export const kinds = ['alarms', 'setups', 'orders', 'rules', 'news', 'link'] as const
export type Kind = (typeof kinds)[number]
/** On the screen, with a sound, aloud, and to the phone or a webhook. */
export const ways = ['show', 'sound', 'voice', 'phone'] as const
export type Way = (typeof ways)[number]
export type Ways = Record<Way, boolean>

export const speakers = ['system', 'female', 'male'] as const
export const styles = ['short', 'price', 'note'] as const
export interface Speech {
  speaker: (typeof speakers)[number]
  /** From 0 to 100, 50 is how fast the voice speaks by itself. */
  rate: number
  volume: number
  style: (typeof styles)[number]
  /** "1 point 0 6 7" instead of "1 point sixty-seven". */
  digits: boolean
}

export interface Notify {
  ways: Record<Kind, Ways>
  /** Then only account rules and orders make themselves heard. Times as "22:00" on the clock of the computer. */
  quiet: { on: boolean; from: string; to: string }
  speech: Speech
  /** By a shortcut, whatever else is chosen. */
  muted: boolean
}

const silent = (phone = false): Ways => ({ show: true, sound: true, voice: false, phone })
/** Nothing speaks and nothing new goes to the phone before the user wants it. */
const plain: Notify = {
  ways: { alarms: silent(true), setups: silent(true), orders: silent(), rules: silent(), news: { ...silent(), sound: false }, link: silent() },
  quiet: { on: false, from: '22:00', to: '07:00' },
  speech: { speaker: 'system', rate: 50, volume: 70, style: 'short', digits: true },
  muted: false,
}

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const bool = (x: unknown, or: boolean) => (typeof x === 'boolean' ? x : or)
const share = (x: unknown, or: number) => (typeof x === 'number' && x >= 0 && x <= 100 ? Math.round(x) : or)
export const isTime = (x: unknown): x is string => typeof x === 'string' && /^([01]\d|2[0-3]):[0-5]\d$/.test(x)

/** Takes what it understands: the file may come from another version. */
export function readNotify(value: unknown): Notify {
  const v = isRecord(value) ? value : {}
  const [all, quiet, speech] = [v.ways, v.quiet, v.speech].map((x) => (isRecord(x) ? x : {})) as [Record<string, unknown>, Record<string, unknown>, Record<string, unknown>]
  const waysOf = (kind: Kind): Ways => {
    const saved = isRecord(all[kind]) ? all[kind] : {}
    return Object.fromEntries(ways.map((w) => [w, bool(saved[w], plain.ways[kind][w])])) as Ways
  }
  return {
    ways: Object.fromEntries(kinds.map((k) => [k, waysOf(k)])) as Record<Kind, Ways>,
    quiet: { on: quiet.on === true, from: isTime(quiet.from) ? quiet.from : plain.quiet.from, to: isTime(quiet.to) ? quiet.to : plain.quiet.to },
    speech: {
      speaker: speakers.find((s) => s === speech.speaker) ?? 'system', rate: share(speech.rate, plain.speech.rate), volume: share(speech.volume, plain.speech.volume),
      style: styles.find((s) => s === speech.style) ?? 'short', digits: bool(speech.digits, true),
    },
    muted: v.muted === true,
  }
}

const minutes = (time: string) => Number(time.slice(0, 2)) * 60 + Number(time.slice(3))

export function isQuiet({ on, from, to }: Notify['quiet'], at: Date): boolean {
  if (!on) return false
  const [now, start, end] = [at.getHours() * 60 + at.getMinutes(), minutes(from), minutes(to)]
  // Most of the time it goes over midnight. The same time twice is the whole day.
  return start < end ? now >= start && now < end : now >= start || now < end
}

/** What is so important that it comes first, and in quiet times at all. */
const urgent: readonly Kind[] = ['rules', 'orders']
export const kindOf = (n: Pick<Notice, 'about'>): Kind => n.about ?? 'alarms'

/** In which ways something is told now. An alarm can have its own ones. */
export function waysNow(all: Notify, notice: Pick<Notice, 'about' | 'by'>, at: Date): Ways {
  const kind = kindOf(notice)
  const own = { ...all.ways[kind], ...notice.by }
  if (isQuiet(all.quiet, at) && !urgent.includes(kind)) return { show: false, sound: false, voice: false, phone: false }
  return { ...own, voice: own.voice && !all.muted }
}

const order: readonly Kind[] = ['rules', 'orders', 'alarms', 'setups', 'news', 'link']
/** What is said if several come at once: the most important one, and how many more there are. */
export function foremost<T extends Pick<Notice, 'about'>>(all: readonly T[]): { first: T; more: number } | null {
  const first = [...all].sort((a, b) => order.indexOf(kindOf(a)) - order.indexOf(kindOf(b)))[0]
  return first ? { first, more: all.length - 1 } : null
}
