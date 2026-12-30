import { pick } from '../lang'

export const words = pick({
  sources: { broker: 'Echte Trades', paper: 'Papierkonto', replay: 'Replay' }, source: 'Konto im Journal', noReplay: 'Trades aus dem Replay siehst du hier, solange es läuft.',
  filter: 'Alle Tags', all: 'Alle Trades', byTag: 'Tags', bySymbol: 'Symbole', byDay: 'Wochentage', none: 'Keine Trades in diesem Zeitraum',
  withTag: 'Mit Tag', withSymbol: 'Symbol', onDay: 'Wochentag', without: { tag: 'ohne diesen Tag', symbol: 'ohne dieses Symbol', weekday: 'an anderen Tagen' },
  few: 'wenig Daten', fewHint: 'Unter 30 Trades sagt die Trefferquote noch nicht viel.',
  limits: {
    title: 'Automatische Tags', open: 'Automatische Tags einstellen',
    fields: { scalp: ['Scalp unter', 'Min.'], reentry: ['Schnell nach Verlust', 'Min.'], spread: ['Hoher Spread ab', '× normal'], news: ['Nachricht im Abstand', 'Min.'] },
    trend: 'Trend aus', market: 'Setup, Lage und Volatilität aus',
    note: 'Scalp und schnell nach Verlust gelten für alle Trades. Alles andere wird beim Einstieg festgehalten und ändert sich nur für neue Trades.',
  },
  own: 'Tags', ownNone: 'Noch keine eigenen Tags. Wähle einen Trade und füge mit „Tag“ einen hinzu.', ownHint: 'Umbenennen und Löschen gilt für alle Trades. Automatische Tags beschreiben den Stand beim Einstieg.',
  rename: (tag: string) => `„${tag}“ umbenennen`, drop: (tag: string) => `„${tag}“ bei allen Trades löschen`,
  export: 'Exportieren', csv: 'Als CSV für Tabellen', json: 'Als JSON',
  auto: 'Bild automatisch beim Schließen', autoHint: 'Wenn ein Chart des Symbols offen ist', again: 'Neu aufnehmen', noPicture: 'Noch kein Bild', take: 'Aufnehmen', remove: 'Entfernen',
  add: 'Tag', addName: 'Neuer Tag', automatic: 'Automatisch', automaticHint: 'Ein entfernter Tag kommt nicht wieder.', takeOff: (tag: string) => `Tag „${tag}“ entfernen`,
  bad: 'Höchstens 40 Zeichen und 20 eigene Tags je Trade.', trades: 'Trades', profit: 'Gewinn', won: 'Trefferquote', hasPicture: 'mit Bild',
}, {
  sources: { broker: 'Real trades', paper: 'Paper account', replay: 'Replay' }, source: 'Account in the journal', noReplay: 'Trades of the replay are shown here while it runs.',
  filter: 'All tags', all: 'All trades', byTag: 'Tags', bySymbol: 'Symbols', byDay: 'Weekdays', none: 'No trades in this period',
  withTag: 'With tag', withSymbol: 'Symbol', onDay: 'Weekday', without: { tag: 'without this tag', symbol: 'without this symbol', weekday: 'on other days' },
  few: 'little data', fewHint: 'Below 30 trades the win rate does not say much yet.',
  limits: {
    title: 'Automatic tags', open: 'Set the automatic tags',
    fields: { scalp: ['Scalp under', 'min'], reentry: ['Soon after a loss', 'min'], spread: ['Wide spread from', '× usual'], news: ['News within', 'min'] },
    trend: 'Trend from', market: 'Setup, location and volatility from',
    note: 'Scalp and soon after a loss apply to all trades. Everything else is noted at the entry and changes only for new trades.',
  },
  own: 'Tags', ownNone: 'No tags of your own yet. Choose a trade and add one with “Tag”.', ownHint: 'Renaming and deleting changes all trades. Automatic tags describe the moment of the entry.',
  rename: (tag: string) => `Rename “${tag}”`, drop: (tag: string) => `Delete “${tag}” from all trades`,
  export: 'Export', csv: 'As CSV for spreadsheets', json: 'As JSON',
  auto: 'Picture taken when closed', autoHint: 'If a chart of the symbol is open', again: 'Take again', noPicture: 'No picture yet', take: 'Take one', remove: 'Remove',
  add: 'Tag', addName: 'New tag', automatic: 'Automatic', automaticHint: 'A removed tag does not come back.', takeOff: (tag: string) => `Remove tag “${tag}”`,
  bad: 'At most 40 characters, and 20 tags of your own per trade.', trades: 'Trades', profit: 'Profit', won: 'Win rate', hasPicture: 'with a picture',
})
