/** The language of the page. Fixed once it has loaded: a new one needs a reload. Tests have no page and read the German texts. */
export const lang: 'de' | 'en' = globalThis.document?.documentElement.lang === 'en' ? 'en' : 'de'
/** For numbers, dates and times. */
export const locale = lang === 'en' ? 'en-GB' : 'de-DE'

/** The texts of one part of the app in both languages. English needs the same keys as German. */
export function pick(de: string, en: string): string
export function pick<T>(de: T, en: NoInfer<T>): T
export function pick<T>(de: T, en: T): T {
  return lang === 'en' ? en : de
}
