export const languages = { de: 'Deutsch', en: 'English' } as const
export type Language = keyof typeof languages

// The texts are fixed once their files have loaded, see `lang.ts`. This runs before
// that and must not import anything that has texts.

export const isLanguage = (x: unknown): x is Language => typeof x === 'string' && Object.hasOwn(languages, x)

/** What the user chose, otherwise English. */
export function languageOf(appearance: unknown): Language {
  const chosen = typeof appearance === 'object' && appearance !== null && 'language' in appearance ? appearance.language : null
  return isLanguage(chosen) ? chosen : 'en'
}
