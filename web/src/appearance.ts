import { api } from './api'
import { contrast, distance, long, readTheme, theme as chart } from './chart/view'
import { isLanguage, type Language } from './language'
import { Cell } from './live'

export const themes = ['dark', 'light', 'system'] as const
export type Theme = (typeof themes)[number]
type Shade = 'dark' | 'light'

/** What the user may colour, and the variable of the page behind it. Only the chart uses these. */
export const paints = { up: '--chart-up', down: '--chart-down', background: '--chart', grid: '--grid' } as const
export type Paint = keyof typeof paints
export const paintNames = Object.keys(paints) as Paint[]
/** Each theme has its own: what stands out on black is lost on white. */
export interface Appearance {
  theme: Theme
  colors: Record<Shade, Partial<Record<Paint, string>>>
  /** Without one English, see `language.ts`. */
  language?: Language
}

export const plain: Appearance = { theme: 'dark', colors: { dark: {}, light: {} } }

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const isColor = (x: unknown): x is string => typeof x === 'string' && /^#[0-9a-f]{6}$/i.test(x)

/** Takes what it understands: the file may come from another version. */
export function readAppearance(value: unknown): Appearance {
  if (!isRecord(value)) return plain
  const colors = isRecord(value.colors) ? value.colors : {}
  const own = (shade: Shade) => {
    const from = isRecord(colors[shade]) ? colors[shade] : {}
    return Object.fromEntries(paintNames.filter((p) => isColor(from[p])).map((p) => [p, from[p]]))
  }
  return {
    theme: themes.find((x) => x === value.theme) ?? 'dark', colors: { dark: own('dark'), light: own('light') },
    ...(isLanguage(value.language) && { language: value.language }),
  }
}

/** Whether the numbers of the axes can still be read there. */
export const fits = (background: string, text: string) => contrast(background, text) >= 3

/** What can hardly be told apart. Rising and falling also colour the lines of target and stop. */
export type Flaw = 'numbers' | 'up' | 'down' | 'same'
export function flawsOf({ background, text, up, down }: Record<'background' | 'text' | 'up' | 'down', string>): Flaw[] {
  const flaws: Flaw[] = []
  if (!fits(background, text)) flaws.push('numbers')
  if (contrast(background, up) < 2) flaws.push('up')
  if (contrast(background, down) < 2) flaws.push('down')
  if (distance(up, down) < 0.15) flaws.push('same')
  return flaws
}

const style = () => document.documentElement.style
const system = globalThis.matchMedia?.('(prefers-color-scheme: light)')

class Look extends Cell<Appearance> {
  private saving: Promise<void> = Promise.resolve()
  private loaded = false
  /** Whether the last choice will be there after a restart. */
  readonly unsaved = new Cell(false)

  constructor() {
    super(plain)
    system?.addEventListener('change', () => this.value.theme === 'system' && this.show(this.value))
  }

  get shade(): Shade {
    const { theme } = this.value
    return theme === 'system' ? (system?.matches ? 'light' : 'dark') : theme
  }

  /** Only the first one counts. Later ones may be older than what the user chose meanwhile. */
  load(value: unknown) {
    if (this.loaded) return
    this.loaded = true
    this.show(readAppearance(value))
  }

  private show(value: Appearance) {
    this.value = value
    document.documentElement.dataset.theme = this.shade
    const own = value.colors[this.shade]
    for (const p of paintNames) {
      if (own[p]) style().setProperty(paints[p], own[p])
      else style().removeProperty(paints[p])
    }
    readTheme()
    this.set(value)
  }

  /** One after the other, so that the last choice is the one that is kept. */
  private keep() {
    const { value } = this
    this.saving = this.saving.then(async () => {
      // Dragging in a colour picker makes many of these.
      if (value !== this.value) return
      this.unsaved.set(await api.setAppearance(value).then(() => false, () => true))
    })
  }

  choose(theme: Theme) {
    this.loaded = true
    this.show({ ...this.value, theme })
    this.keep()
  }

  /** Whether it was saved. The texts only change when the page loads again. */
  async speak(language: Language): Promise<boolean> {
    this.loaded = true
    this.set({ ...this.value, language })
    this.keep()
    await this.saving
    return !this.unsaved.value
  }

  /** null: the one of the theme again. */
  paint(which: Paint, color: string | null) {
    this.loaded = true
    const { [which]: _, ...rest } = this.value.colors[this.shade]
    this.show({ ...this.value, colors: { ...this.value.colors, [this.shade]: color ? { ...rest, [which]: color } : rest } })
    this.keep()
  }

  /** All at once, or nothing if something of it could not be seen. null: the one of the theme again. */
  change(theme: Theme | undefined, colors: Partial<Record<Paint, string | null>>): Flaw[] {
    const before = this.value
    this.loaded = true
    if (theme) this.show({ ...before, theme })
    const { [this.shade]: own } = this.value.colors
    const next = Object.fromEntries(Object.entries({ ...own, ...colors }).filter(([, color]) => color))
    this.show({ ...this.value, colors: { ...this.value.colors, [this.shade]: next } })
    // Only now the page tells the colours of the other theme. What the user chose there is not judged.
    const flaws = colors.background !== undefined || colors.up !== undefined || colors.down !== undefined ? flawsOf(chart) : []
    if (flaws.length) this.show(before)
    else this.keep()
    return flaws
  }

  /** The colour in use now. */
  colorOf = (which: Paint) => long(getComputedStyle(document.documentElement).getPropertyValue(paints[which]))
}

export const look = new Look()
