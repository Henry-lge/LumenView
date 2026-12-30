import { locale, pick } from '../lang'
import { withPercent } from '../format'
import type { Problem, Reading } from './store'

export const w = pick({
  tabs: 'Bereiche der Daten',
  sources: 'Quellen',
  prices: 'Kurse und Stimmung',
  columns: { quotes: 'Kurse', volume: 'Volumen', book: 'Orderbuch', orders: 'Einzelorders', sides: 'Käufer/Verkäufer', sentiment: 'Stimmung' },
  yes: 'ja', no: 'nein', unchecked: 'nicht geprüft',
  ticks: 'Ticks', traded: 'echt', unclear: 'unklar', perSymbol: 'je Symbol', levels: (n: number) => (n === 1 ? '1 Stufe' : `${n} Stufen`), guess: 'Näherung', real: 'echt',
  broker: 'Dein Broker', brokerOn: 'Dein Broker. Verbunden', brokerOff: 'Dein Broker. Nicht verbunden',
  offer: 'Stimmung der Kunden, mit deinem eigenen Konto',
  readOnly: 'Demo-Zugang, nur lesen.',
  asOf: (time: string) => `Stand ${time}`, neverRead: 'Noch nichts abgerufen', opening: 'Der Schlüsselspeicher wird geöffnet.',
  connect: 'Verbinden', manage: 'Verwalten',
  later: 'Später möglich', laterNames: ['Futures', 'Krypto', 'Weiteres Sentiment'], laterHint: 'Für echtes Volumen und einzelne Orders',
  unlocks: 'Werkzeuge schalten sich frei, sobald eine Quelle kann, was sie brauchen.',
  title: 'Capital.com verbinden',
  intro: 'Bringt die Stimmung aus deinem eigenen Konto dort. Ein Demokonto reicht.',
  login: 'E-Mail bei Capital.com', key: 'API-Schlüssel', password: 'Passwort des Schlüssels', show: 'Anzeigen',
  passwordHint: 'Das Passwort hast du beim Anlegen des Schlüssels gewählt, es ist nicht dein Login.',
  warning: 'Capital.com hat keine Schlüssel nur zum Lesen, jeder darf auch handeln. LumenView liest damit nur, sendet dort nie Orders und nutzt nur die Demo-Adresse.',
  signIn: 'Anmeldung', signedIn: 'geklappt, Demokonto', price: 'Kurse', noPrice: 'nicht erhalten', found: 'Deine Symbole gefunden',
  buyers: (symbol: string, share: string) => `${symbol}, ${share} Käufer`, noShare: 'für kein Symbol',
  ofAll: (found: number, all: number, missing: string[]) => `${found} von ${all}${missing.length === 0 ? '' : missing.length === 1 ? `, ${missing[0]} fehlt` : `, ${missing[0]} und ${missing.length - 1} weitere fehlen`}`,
  testing: 'Der Zugang wird getestet.', connecting: 'LumenView verbindet sich.',
  how: 'So legst du einen Schlüssel an',
  steps: [
    'Bei Capital.com die Zwei-Faktor-Anmeldung einschalten.',
    'Dort Settings und dann API integrations öffnen.',
    'Einen Schlüssel anlegen und ihm ein eigenes Passwort geben. Er gilt normal ein Jahr.',
  ],
  storage: 'Schlüssel und Passwort liegen im Schlüsselspeicher deines Systems. Programme, die unter deinem Benutzer laufen, können dort mitlesen.',
  cancel: 'Abbrechen', test: 'Testen', close: 'Schließen',
  account: 'Konto', demo: (account: string) => `Demo, ${account}`, since: 'Verbunden seit', read: 'Letzter Abruf', stored: 'Gespeichert', inSystem: 'im Schlüsselspeicher', untilExit: 'nur bis zum Beenden',
  untilExitHint: 'Der Schlüsselspeicher deines Systems ist nicht erreichbar. Der Zugang gilt nur, bis du LumenView beendest.',
  use: 'Dafür nutzen', sentiment: 'Stimmung', sentimentOf: (first: string[], more: number) => (first.length ? `${first.join(', ')}${more ? ` und ${more} weitere` : ''}` : 'Für deine Watchlist'),
  remove: 'Entfernen', change: 'Zugang ändern',
  removeAsk: 'Zugang zu Capital.com entfernen?', removeText: 'Schlüssel und Passwort werden auf diesem Rechner gelöscht. Das hier pausiert:', removeCard: 'Karte „Stimmung privater Trader“',
  removeHint: 'Den Schlüssel selbst löschst du bei Capital.com.',
  notDeleted: 'LumenView nutzt den Zugang nicht mehr. Er ließ sich aber nicht aus dem Schlüsselspeicher löschen. Dort heißt er LumenView, capital.',
  worked: 'Der Zugang funktioniert.',
  problems: {
    rejected: 'Capital.com hat den Zugang abgelehnt. Prüfe E-Mail, API-Schlüssel und Passwort des Schlüssels.',
    unreachable: 'Capital.com ist nicht erreichbar.',
    limited: 'Zu viele Abrufe bei Capital.com. Versuch es in ein paar Minuten noch einmal.',
    unexpected: 'Capital.com hat etwas Unerwartetes geantwortet.',
    unsupported: 'Capital.com hat das nicht.',
    locked: 'Der Schlüsselspeicher deines Systems ist nicht erreichbar.',
  } satisfies Record<Problem, string>,
  noSource: 'Keine Quelle', needs: 'Dafür brauchst du ein eigenes Konto bei Capital.com.', connectSource: 'Quelle verbinden',
  paused: 'Aus', turnedOff: 'Die Stimmung von Capital.com ist ausgeschaltet.', manageSources: 'Quellen verwalten',
  buy: (symbol: string) => `Die meisten kaufen ${symbol}.`, sell: (symbol: string) => `Die meisten verkaufen ${symbol}.`, even: (symbol: string) => `Bei ${symbol} sind beide Seiten etwa gleich stark.`,
  notCarried: (symbol: string) => `${symbol} führt Capital.com nicht.`, notMatched: (symbol: string) => `${symbol} lässt sich bei Capital.com nicht sicher zuordnen.`,
  sides: 'Anteil Käufer und Verkäufer', outdated: (time: string) => `Stand ${time}, veraltet`, clients: 'Nur Kunden von Capital.com, nicht der ganze Markt.',
  configure: 'Stimmung einstellen', symbols: 'Symbole', watchlist: 'Watchlist', only: 'Nur dieses', stand: 'Einseitig hervorheben', standHint: 'Wenn eine Seite sehr überwiegt', standBad: 'Mehr als 50 und höchstens 100 %.',
  loading: 'Die Stimmung wird geladen.', bar: (long: string, short: string) => `${long} Käufer, ${short} Verkäufer`,
}, {
  tabs: 'Parts of the data',
  sources: 'Sources',
  prices: 'Prices and sentiment',
  columns: { quotes: 'Prices', volume: 'Volume', book: 'Order book', orders: 'Single orders', sides: 'Buyers/sellers', sentiment: 'Sentiment' },
  yes: 'yes', no: 'no', unchecked: 'not checked',
  ticks: 'Ticks', traded: 'real', unclear: 'unclear', perSymbol: 'per symbol', levels: (n: number) => (n === 1 ? '1 level' : `${n} levels`), guess: 'Estimate', real: 'real',
  broker: 'Your broker', brokerOn: 'Your broker. Connected', brokerOff: 'Your broker. Not connected',
  offer: 'Sentiment of its clients, with your own account',
  readOnly: 'Demo access, read only.',
  asOf: (time: string) => `As of ${time}`, neverRead: 'Nothing read yet', opening: 'The key store is being opened.',
  connect: 'Connect', manage: 'Manage',
  later: 'Possible later', laterNames: ['Futures', 'Crypto', 'Further sentiment'], laterHint: 'For real volume and single orders',
  unlocks: 'Tools unlock as soon as a source has what they need.',
  title: 'Connect Capital.com',
  intro: 'Brings the sentiment from your own account there. A demo account is enough.',
  login: 'Email at Capital.com', key: 'API key', password: 'Password of the key', show: 'Show',
  passwordHint: 'You chose this password when you created the key. It is not your login.',
  warning: 'Capital.com has no keys that can only read, each one may also trade. LumenView only reads with it, never sends orders there and only uses the demo address.',
  signIn: 'Login', signedIn: 'worked, demo account', price: 'Prices', noPrice: 'not received', found: 'Your symbols found',
  buyers: (symbol: string, share: string) => `${symbol}, ${share} buyers`, noShare: 'for no symbol',
  ofAll: (found: number, all: number, missing: string[]) => `${found} of ${all}${missing.length === 0 ? '' : missing.length === 1 ? `, ${missing[0]} is missing` : `, ${missing[0]} and ${missing.length - 1} more are missing`}`,
  testing: 'The access is being tested.', connecting: 'LumenView is connecting.',
  how: 'How to create a key',
  steps: [
    'Turn on two-factor authentication at Capital.com.',
    'Open Settings there, then API integrations.',
    'Create a key and give it a password of its own. It is usually valid for a year.',
  ],
  storage: 'The key and its password are in the key store of your system. Programs that run as your user can read them there.',
  cancel: 'Cancel', test: 'Test', close: 'Close',
  account: 'Account', demo: (account: string) => `Demo, ${account}`, since: 'Connected since', read: 'Last read', stored: 'Stored', inSystem: 'in the key store', untilExit: 'only until you quit',
  untilExitHint: 'The key store of your system cannot be reached. The access only lasts until you quit LumenView.',
  use: 'Use it for', sentiment: 'Sentiment', sentimentOf: (first: string[], more: number) => (first.length ? `${first.join(', ')}${more ? ` and ${more} more` : ''}` : 'For your watchlist'),
  remove: 'Remove', change: 'Change access',
  removeAsk: 'Remove the access to Capital.com?', removeText: 'The key and its password are deleted on this computer. This pauses:', removeCard: 'Card “Retail sentiment”',
  removeHint: 'The key itself you delete at Capital.com.',
  notDeleted: 'LumenView no longer uses the access, but it could not be deleted from the key store. There it is called LumenView, capital.',
  worked: 'The access works.',
  problems: {
    rejected: 'Capital.com refused the access. Check the email, the API key and the password of the key.',
    unreachable: 'Capital.com cannot be reached.',
    limited: 'Too many requests to Capital.com. Try again in a few minutes.',
    unexpected: 'Capital.com gave an unexpected answer.',
    unsupported: 'Capital.com does not have this.',
    locked: 'The key store of your system cannot be reached.',
  } satisfies Record<Problem, string>,
  noSource: 'No source', needs: 'This needs an account of your own at Capital.com.', connectSource: 'Connect a source',
  paused: 'Off', turnedOff: 'The sentiment of Capital.com is turned off.', manageSources: 'Manage sources',
  buy: (symbol: string) => `Most are buying ${symbol}.`, sell: (symbol: string) => `Most are selling ${symbol}.`, even: (symbol: string) => `Both sides are about even on ${symbol}.`,
  notCarried: (symbol: string) => `Capital.com does not have ${symbol}.`, notMatched: (symbol: string) => `It is not certain what Capital.com calls ${symbol}.`,
  sides: 'Share of buyers and sellers', outdated: (time: string) => `As of ${time}, outdated`, clients: 'Only clients of Capital.com, not the whole market.',
  configure: 'Set up the sentiment', symbols: 'Symbols', watchlist: 'Watchlist', only: 'Only this one', stand: 'Highlight one-sided ones', standHint: 'When one side clearly prevails', standBad: 'More than 50 and at most 100 %.',
  loading: 'The sentiment is loading.', bar: (long: string, short: string) => `${long} buyers, ${short} sellers`,
})

/** Clock of the broker, like all other times of the app. `offset` in seconds. */
export const clock = (at: number, offset: number) =>
  new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit', timeZone: 'UTC' }).format(at + offset * 1000)
export const dayAndClock = (at: number, offset: number) =>
  new Intl.DateTimeFormat(locale, { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit', timeZone: 'UTC' }).format(at + offset * 1000)

export const share = (percent: number) => withPercent(String(Math.round(percent)))
/** Both add up to 100, also when they are rounded. */
export const shares = (long: number): [string, string] => [share(long), share(100 - Math.round(long))]

/** One sentence about a symbol, or why there is none. */
export function sentence(reading: Reading, symbol: string): string {
  const s = reading.shares.find((x) => x.symbol === symbol)
  if (!s) return reading.unknown.includes(symbol) ? w.notMatched(symbol) : w.notCarried(symbol)
  return s.long >= 55 ? w.buy(symbol) : s.long <= 45 ? w.sell(symbol) : w.even(symbol)
}
