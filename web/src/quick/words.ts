import { pick } from '../lang'
import type { Group } from './find'
import { commands, type CommandId } from './keys'

type Page = 'positions' | 'orders' | 'closed' | 'tester' | 'editor'
type Pages = [Page, string][]

export const w = pick({
  title: 'Schnellsuche',
  example: 'Symbol, Indikator, Zeitrahmen, Layout oder Funktion',
  exampleIndicator: 'Indikator oder Vorlage',
  nothing: 'Nichts gefunden.',
  open: 'Enter öffnet',
  shortcuts: 'Tastenkürzel',
  help: (key: string) => `${key} zeigt alle Tastenkürzel`,
  groups: {
    timeframe: 'Zeitrahmen', symbol: 'Symbol', template: 'Vorlage', indicator: 'Indikator', layout: 'Layout', page: 'Seite', tool: 'Zeichnen', action: 'Funktion',
  } satisfies Record<Group, string>,
  pages: [['positions', 'Positionen'], ['orders', 'Orders'], ['closed', 'Geschlossene Trades'], ['tester', 'Strategietester'], ['editor', 'Pine-Editor']] as Pages,
  template: (names: string) => `ersetzt die Indikatoren im Chart: ${names}`,
  options: (name: string) => `Optionen: ${name}`,
  view: (name: string) => `Analyse: ${name}`,
  viewKey: (n: number) => `Strg ${n}`,
  alarm: 'Alarm beim aktuellen Kurs',
  keep: 'Symbol in die Watchlist legen oder herausnehmen',
  next: 'Nächstes Symbol der Watchlist',
  previous: 'Voriges Symbol der Watchlist',
  magnet: 'Magnet an oder aus',
  keys: { Ctrl: 'Strg', Shift: 'Umschalt', ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→', Insert: 'Einfg' } as Record<string, string>,
  digits: (last: number) => `1 bis ${last}`,
  commands: {
    find: 'Schnellsuche', indicator: 'Indikator suchen', alarm: 'Alarm beim aktuellen Kurs', chart: 'Chart 1 bis 8', view: 'Ansicht 1 bis 9', forward: 'Replay: eine Kerze weiter', back: 'Replay: eine Kerze zurück',
    next: 'Nächstes Symbol der Watchlist', previous: 'Voriges Symbol der Watchlist', keep: 'Symbol in die Watchlist', help: 'Übersicht der Tastenkürzel',
    trend: 'Trendlinie', horizontal: 'Horizontale Linie', rectangle: 'Rechteck', vertical: 'Vertikale Linie', fibonacci: 'Fibonacci-Retracement',
    buy: 'Kauf vorbereiten', sell: 'Verkauf vorbereiten', stop: 'Not-Aus', mute: 'Alarm-Stimme stumm',
  } satisfies Record<CommandId, string> as Record<CommandId, string>,
  page: {
    title: 'Tastenkürzel',
    groups: { chart: 'Chart und Analyse', draw: 'Zeichnen', trade: 'Handeln' },
    search: 'Funktion oder Taste suchen',
    send: 'Entwurf senden',
    discard: 'Entwurf verwerfen',
    fixed: 'fest',
    none: 'nicht belegt',
    press: 'Drück eine Taste …',
    escape: 'Esc bricht ab',
    changed: 'geändert',
    also: (name: string) => `Auch: ${name}`,
    change: (name: string) => `Kürzel für „${name}“ ändern`,
    reset: (name: string) => `Kürzel für „${name}“ zurücksetzen`,
    clear: 'Kein Kürzel',
    taken: (keys: string) => `${keys} hat schon eine feste Aufgabe. Nimm etwas anderes.`,
    range: 'Hier geht nur Strg oder Alt mit einer Zahl.',
    drafts: 'Kürzel für Kauf und Verkauf öffnen nur einen Entwurf. Gesendet wird erst, wenn du bestätigst.',
    twice: (keys: string, winner: string) => `${keys} ist doppelt belegt. „${winner}“ gilt, bis du dich entscheidest.`,
    proposal: (keys: string, name: string) => `Vorschlag: ${keys} für „${name}“`,
    letter: (keys: string) => `Mit ${keys} beginnt dann keine Symbolsuche mehr.`,
    resetAll: 'Alle zurücksetzen',
    nothing: 'Nichts gefunden.',
    cancel: 'Abbrechen',
    apply: 'Übernehmen',
  },
  /** The list of all shortcuts. After an @ comes one that the user can change, see `keys.ts`. */
  list: [
    ['Suchen', [
      ['A bis Z', 'Symbol suchen, einfach lostippen'], ['1 bis 9', 'Zeitrahmen, zum Beispiel 15, 60, 90 oder 4h, dann Enter'], ['@indicator', 'Indikator suchen'],
      ['@find', 'Schnellsuche für alles'], ['@help', 'Diese Übersicht'],
    ]],
    ['Chart', [
      ['← →', 'Verschieben, mit Umschalt weiter'], ['↑ ↓', 'Größer und kleiner'], ['Ende', 'Zu den neuesten Kerzen'], ['@previous @next', 'Voriges und nächstes Symbol der Watchlist'],
      ['@chart', 'Zu diesem Chart wechseln'], ['@view', 'Ansicht der Analyse wechseln'], ['@keep', 'Symbol in die Watchlist oder heraus'], ['@alarm', 'Alarm beim aktuellen Kurs'],
    ]],
    ['Zeichnen', [
      ['@trend', 'Trendlinie'], ['@horizontal', 'Horizontale Linie'], ['@vertical', 'Vertikale Linie'], ['@rectangle', 'Rechteck'], ['@fibonacci', 'Fibonacci-Retracement'],
      ['Entf', 'Gewählte Zeichnung löschen'], ['Strg Z', 'Rückgängig, mit Umschalt wiederholen'], ['Esc', 'Abbrechen'],
    ]],
    ['Orders im Chart', [['Enter', 'Entwurf senden'], ['Esc', 'Entwurf verwerfen']]],
  ] as [string, [string, string][]][],
}, {
  title: 'Quick search',
  example: 'Symbol, indicator, timeframe, layout or function',
  exampleIndicator: 'Indicator or template',
  nothing: 'Nothing found.',
  open: 'Enter opens',
  shortcuts: 'Keyboard shortcuts',
  help: (key: string) => `${key} shows all keyboard shortcuts`,
  groups: {
    timeframe: 'Timeframe', symbol: 'Symbol', template: 'Template', indicator: 'Indicator', layout: 'Layout', page: 'Page', tool: 'Draw', action: 'Function',
  },
  pages: [['positions', 'Positions'], ['orders', 'Orders'], ['closed', 'Closed trades'], ['tester', 'Strategy tester'], ['editor', 'Pine editor']] as Pages,
  template: (names: string) => `replaces the indicators on the chart: ${names}`,
  options: (name: string) => `Options: ${name}`,
  view: (name: string) => `Analysis: ${name}`,
  viewKey: (n: number) => `Ctrl ${n}`,
  alarm: 'Alert at the current price',
  keep: 'Add the symbol to the watchlist or take it out',
  next: 'Next symbol of the watchlist',
  previous: 'Previous symbol of the watchlist',
  magnet: 'Magnet on or off',
  keys: { ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→' } as Record<string, string>,
  digits: (last: number) => `1 to ${last}`,
  commands: {
    find: 'Quick search', indicator: 'Search indicator', alarm: 'Alert at the current price', chart: 'Chart 1 to 8', view: 'View 1 to 9', forward: 'Replay: one candle forward', back: 'Replay: one candle back',
    next: 'Next symbol of the watchlist', previous: 'Previous symbol of the watchlist', keep: 'Symbol into the watchlist', help: 'Overview of the shortcuts',
    trend: 'Trend line', horizontal: 'Horizontal line', rectangle: 'Rectangle', vertical: 'Vertical line', fibonacci: 'Fibonacci retracement',
    buy: 'Prepare buy', sell: 'Prepare sell', stop: 'Emergency stop', mute: 'Mute alert voice',
  },
  page: {
    title: 'Keyboard shortcuts',
    groups: { chart: 'Chart and analysis', draw: 'Drawing', trade: 'Trading' },
    search: 'Search function or key',
    send: 'Send draft',
    discard: 'Discard draft',
    fixed: 'fixed',
    none: 'not set',
    press: 'Press a key …',
    escape: 'Esc cancels',
    changed: 'changed',
    also: (name: string) => `Also: ${name}`,
    change: (name: string) => `Change the shortcut for “${name}”`,
    reset: (name: string) => `Reset the shortcut for “${name}”`,
    clear: 'No shortcut',
    taken: (keys: string) => `${keys} already has a fixed use. Choose another one.`,
    range: 'Only Ctrl or Alt with a digit works here.',
    drafts: 'Shortcuts for buy and sell only open a draft. It is sent when you confirm it.',
    twice: (keys: string, winner: string) => `${keys} is used twice. “${winner}” counts until you decide.`,
    proposal: (keys: string, name: string) => `Suggestion: ${keys} for “${name}”`,
    letter: (keys: string) => `Then ${keys} no longer starts a symbol search.`,
    resetAll: 'Reset all',
    nothing: 'Nothing found.',
    cancel: 'Cancel',
    apply: 'Apply',
  },
  list: [
    ['Search', [
      ['A to Z', 'Search symbol, just start typing'], ['1 to 9', 'Timeframe, for example 15, 60, 90 or 4h, then Enter'], ['@indicator', 'Search indicator'],
      ['@find', 'Quick search for everything'], ['@help', 'This overview'],
    ]],
    ['Chart', [
      ['← →', 'Move, further with Shift'], ['↑ ↓', 'Larger and smaller'], ['End', 'To the newest candles'], ['@previous @next', 'Previous and next symbol of the watchlist'],
      ['@chart', 'Switch to this chart'], ['@view', 'Switch the view of the analysis'], ['@keep', 'Symbol into the watchlist or out'], ['@alarm', 'Alert at the current price'],
    ]],
    ['Drawing', [
      ['@trend', 'Trend line'], ['@horizontal', 'Horizontal line'], ['@vertical', 'Vertical line'], ['@rectangle', 'Rectangle'], ['@fibonacci', 'Fibonacci retracement'],
      ['Del', 'Delete the selected drawing'], ['Ctrl Z', 'Undo, with Shift redo'], ['Esc', 'Cancel'],
    ]],
    ['Orders in the chart', [['Enter', 'Send draft'], ['Esc', 'Discard draft']]],
  ] as [string, [string, string][]][],
})

/** Keys as they are written on a keyboard, "Alt+#" as "Alt 1 bis 8". */
export const keyText = (keys: string, last = 9) =>
  keys.split(/\+(?=.)/).map((k) => (k === '#' ? w.digits(last) : (w.keys[k] ?? k))).join(' ')
export const keysText = (keys: string, id: CommandId) => {
  const command = commands[id]
  return keyText(keys, 'range' in command ? command.range : undefined)
}
