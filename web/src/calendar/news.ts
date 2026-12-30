// The answers of crates/app/src/calendar.rs, and which of them matter for a symbol.

/** From the least to the most. */
export const impacts = ['holiday', 'low', 'medium', 'high'] as const
export type Impact = (typeof impacts)[number]

export interface Release {
  /** Unix milliseconds, not on the broker's clock. */
  at: number
  title: string
  currency: string
  impact: Impact
  forecast: string | null
  previous: string | null
}
/** Where a calendar can come from. Each has to be turned on by the user. */
export const sourceNames = { forexFactory: 'Forex Factory' } as const
export type Source = keyof typeof sourceNames
export const terms: Record<Source, string> = { forexFactory: 'https://www.forexfactory.com/notices' }

export interface Agenda {
  on: boolean
  /** It is on from the time before it was a choice, and the user has not answered yet. */
  ask: boolean
  read: number | null
  failed: boolean
  releases: Release[]
}

/** Whether it can tell that no release is near. The program trusts it for as long, see `USABLE` there. */
export const canTell = ({ on, read }: Agenda, now: number) => on && read !== null && now >= read && now - read < 86_400_000

export const lineChoices = ['high', 'medium', 'off'] as const
export const warnChoices = [0, 15, 30, 60, 120] as const

export interface News {
  /** Which releases are lines in the charts: from this impact on. */
  lines: (typeof lineChoices)[number]
  /** How many minutes before an important release orders carry a warning, 0 for never. */
  warn: number
  /** The list shows only what matters for the chart in use. */
  own: boolean
  /** The list shows what has less impact as well. */
  all: boolean
}

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)

/** Takes what it understands. `bare`: nothing is drawn until the user wants it. */
export function readNews(value: unknown, bare = false): News {
  const v = isRecord(value) ? value : {}
  return { lines: lineChoices.find((l) => l === v.lines) ?? (bare ? 'off' : 'high'), warn: warnChoices.find((n) => n === v.warn) ?? 30, own: v.own === true, all: v.all === true }
}

const known = ['USD', 'EUR', 'GBP', 'JPY', 'CHF', 'CAD', 'AUD', 'NZD', 'CNY']
const others = ['CNH', 'SEK', 'NOK', 'DKK', 'PLN', 'CZK', 'HUF', 'TRY', 'ZAR', 'MXN', 'SGD', 'HKD', 'XAU', 'XAG', 'XPT', 'XPD', 'BTC', 'ETH', 'LTC', 'XRP']
const isCode = (s: string) => known.includes(s) || others.includes(s)
const byName: [RegExp, string][] = [
  [/^(GER|DE|EU|EUSTX|ESTX|STOXX|FRA|ES|ESP|IT|ITA|NETH|NL)\d|^(DAX|CAC|IBEX)|\.(DE|FR|ES|IT|NL)$/, 'EUR'],
  [/^(UK|GB)\d|^FTSE|^UKX|\.(UK|GB|L)$/, 'GBP'], [/^(JP|JPN)\d|^NIK/, 'JPY'], [/^AUS\d|\.AU$/, 'AUD'], [/^(CN|CHINA|HK)/, 'CNY'], [/^(SWI|CH|SUI)\d|^SMI\b|\.CH$/, 'CHF'], [/^(CA|CAN)\d|\.CA$/, 'CAD'],
]

/** The currencies whose figures move a symbol. By its name, as the broker does not tell. */
export function currenciesOf(symbol: string): string[] {
  const name = symbol.toUpperCase().replace(/^[^A-Z0-9]+/, '')
  const [a, b] = [name.slice(0, 3), name.slice(3, 6)]
  if (isCode(a) && isCode(b)) {
    const found = [a, b].map((c) => (c === 'CNH' ? 'CNY' : c)).filter((c) => known.includes(c))
    if (found.length) return [...new Set(found)]
  }
  // What is not known trades in dollars more often than not, as do shares, oil and coins.
  return [byName.find(([pattern]) => pattern.test(name))?.[1] ?? 'USD']
}

const rank = (impact: Impact) => impacts.indexOf(impact)

export function newsFor(symbol: string, releases: readonly Release[], from: Impact): Release[] {
  const own = currenciesOf(symbol)
  return releases.filter((r) => rank(r.impact) >= rank(from) && (own.includes(r.currency) || r.currency === 'ALL'))
}

const minute = 60_000
/** So long after a release prices still jump. */
const after = 10 * minute

/** The important release that is near, or was just now. The next one counts more. */
export function newsNear(symbol: string, releases: readonly Release[], warn: number, now: number): Release | null {
  if (!warn) return null
  const near = newsFor(symbol, releases, 'high').filter((r) => r.at - now <= warn * minute && now - r.at <= after)
  return near.find((r) => r.at >= now) ?? near.at(-1) ?? null
}
