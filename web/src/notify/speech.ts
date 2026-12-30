import { call } from '../api'
import { lang, locale } from '../lang'
import type { Notice } from '../pine/store'
import { foremost, type Speech } from './settings'
import { w } from './words'

/** Longer texts of scripts would talk over the next alarm. */
const most = 240
/** What comes this close together is told together. */
const together = 400

type Said = Pick<Notice, 'symbol' | 'text' | 'about'> & Partial<Pick<Notice, 'spoken' | 'detail' | 'note'>>

/** As the user reads it. */
export function sentenceOf({ symbol, text, spoken, detail, note }: Said, style: Speech['style'] = 'short'): string {
  const parts = [[symbol, spoken ?? text].filter(Boolean).join(', '), style === 'price' && detail?.split(' · ')[0], style === 'note' && note]
  return parts.filter(Boolean).join('. ').slice(0, most)
}

/** As a voice reads it well: "EURUSD" would be one word, and a price one long number. */
export function aloudOf(sentence: string, digits: boolean): string {
  const text = sentence.replace(/\b([A-Z]{3})([A-Z]{3})\b/g, '$1 $2')
  if (!digits) return text
  return text.replace(/(\d+)[.,](\d{2,})(?![.,]?\d)/g, (_, whole: string, rest: string) => `${whole} ${w.point} ${[...rest].join(' ')}`)
}

/** The browser's own voice, for computers where the program has none. */
function byBrowser(text: string, { rate, volume }: Speech) {
  if (!('speechSynthesis' in globalThis) || speechSynthesis.getVoices().length === 0) return
  const words = new SpeechSynthesisUtterance(text)
  words.lang = locale
  words.rate = rate < 50 ? 0.5 + rate / 100 : 1 + (rate - 50) / 50
  words.volume = volume / 100
  speechSynthesis.speak(words)
}

/** Resolves when it was read. */
export function speak(sentence: string, speech: Speech, again = false): Promise<void> {
  const text = aloudOf(sentence, speech.digits)
  const { speaker, rate, volume } = speech
  return call<boolean>('notify/say', { text, language: lang, speaker, rate, volume, again }).then((said) => void (said || byBrowser(text, speech)), () => byBrowser(text, speech))
}

/** Reads one after the other. What comes meanwhile waits, and is told together. */
export class Voice {
  private waiting: Said[] = []
  private busy = false

  constructor(private say: (sentence: string, speech: Speech) => Promise<void> = speak, private pause = together) {}

  tell(notice: Said, speech: () => Speech) {
    this.waiting.push(notice)
    if (!this.busy) void this.read(speech)
  }

  private async read(speech: () => Speech) {
    this.busy = true
    while (this.waiting.length > 0) {
      await new Promise((r) => setTimeout(r, this.pause))
      const { first, more } = foremost(this.waiting.splice(0))!
      const now = speech()
      await this.say(sentenceOf(first, now.style) + (more > 0 ? `. ${w.more(more)}` : ''), now)
    }
    this.busy = false
  }
}
