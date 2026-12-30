import { ApiError, call } from '../api'
import type { Notice } from '../pine/store'

// The way of an alarm to the phone. The program sends it, see
// crates/app/src/notify.rs. It never tells the token or a whole address.

export type Problem = 'input' | 'token' | 'chat' | 'inUse' | 'offline' | 'refused' | 'storage'
export interface Last { at: number; problem: Problem | null }

export interface Receivers {
  telegram: {
    name: string
    /** null until the user wrote to the bot. */
    chat: string | null
    /** What to write to the bot until then. */
    code: string | null
    on: boolean
    last: Last | null
  } | null
  webhooks: { id: string; host: string; on: boolean; last: Last | null }[]
}

const messageOf = ({ symbol, from, text, detail, timeframe, time }: Omit<Notice, 'id' | 'at'>) =>
  ({ symbol, from, text, detail: detail ?? null, timeframe: timeframe ?? null, time: Math.round(time) })

export const phone = {
  state: () => call<Receivers>('notify/state'),
  setBot: (token: string) => call<void>('notify/telegram', { token }),
  /** Waits some seconds for the code. Whether a chat is known then. */
  pair: () => call<boolean>('notify/pair'),
  addWebhook: (url: string) => call<void>('notify/webhook', { url }),
  turn: (id: string, on: boolean) => call<void>('notify/turn', { id, on }),
  remove: (id: string) => call<void>('notify/remove', { id }),
  test: (id: string, notice: Omit<Notice, 'id' | 'at'>) => call<void>('notify/test', { id, alarm: messageOf(notice) }),
  /** The program tries again by itself, and tells in `state` what went wrong. */
  send: (notice: Notice) => void call('notify/send', messageOf(notice)).catch(() => {}),
}

export const problemOf = (err: unknown): Problem | 'program' => (err instanceof ApiError ? (err.code as Problem | 'program') : 'program')
