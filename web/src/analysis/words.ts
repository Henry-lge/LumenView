import { locale, pick } from '../lang'
import { lots, money, price, withPercent } from '../format'
import type { Analysis, Bias, Check, Direction, Distance, Grade, LevelKind, Location, Note, Row, Session, SetupKind, Zone } from './types'
import type { BuiltIn, CardId } from './views'

// Every text of the analysis, and the one sentence each card says.

const number = (v: number, digits = 1) => v.toLocaleString(locale, { maximumFractionDigits: digits })

export const w = pick({
  title: 'Analyse',
  matrix: 'Zeitrahmen im Vergleich',
  columns: { timeframe: 'TF', trend: 'Trend', structure: 'Struktur', volume: 'Tick Vol.', bias: 'Bias' },
  view: 'Ansicht', ownViews: 'Eigene', newView: 'Neue Ansicht', viewName: 'Name der Ansicht', create: 'Anlegen', reallyDelete: 'Wirklich löschen?',
  resetView: (name: string) => `„${name}“ leeren`, deleteView: (name: string) => `„${name}“ löschen`, noCards: 'noch leer', keyOf: (n: number) => `Strg ${n}`,
  tool: 'Werkzeug', addTool: 'Werkzeug hinzufügen', allTools: (name: string) => `In „${name}“ sind schon alle Werkzeuge.`,
  emptyView: 'Diese Ansicht ist noch leer. Mit „+ Werkzeug“ legst du Karten hinein.', suggest: 'Vorschlag laden', suggestFor: (name: string) => `Vorschlag für „${name}“ laden`, suggestion: (cards: string) => `Im Vorschlag: ${cards}`, showLog: 'Ereignisliste zeigen', hideLog: 'Ereignisliste ausblenden', dragHint: 'Karten ziehen, um sie zu ordnen',
  menuOf: (card: string) => `Menü der Karte ${card}`, openWide: 'Groß öffnen', configure: 'Einstellen', riskRules: 'Risiko einstellen', reading: 'Erkennung einstellen', setAlarm: 'Alarm anlegen', asLines: 'Im Chart zeigen', asLevels: 'Als Linien im Chart zeigen',
  alsoIn: 'Auch in Ansicht', removeCard: 'Aus der Ansicht entfernen', removeFrom: (name: string) => `Aus „${name}“ entfernen`,
  spreadNow: 'Spread jetzt', usual: (n: string) => `üblich ${n}`, ofLimit: (percent: number, limit: number) => `${number(percent, 0)} %, Grenze ${number(limit, 0)} %`,
  ofUsualTicks: (tf: string) => `der üblichen Ticks, letzte ${tf}-Kerze gegen 20 Tage`,
  widen: 'Breite Ansicht',
  narrow: 'Schmale Ansicht',
  quality: { live: 'Live', delayed: 'Verzögert', gaps: 'Lücken', closed: 'Geschlossen' },
  log: 'Ereignisse',
  today: 'Heute',
  lastDays: 'Letzte drei Tage',
  since: { 0: 'Neueste', 1: 'Heute', 7: '7 Tage', 30: '30 Tage' }, filterLog: 'Ereignisse filtern und speichern', logSince: 'Zeitraum', logKinds: 'Art', logSave: 'Speichern', asFile: 'CSV oder JSON', openJournal: 'Journal öffnen', asCsv: 'Als CSV für Tabellen', asJson: 'Als JSON', logFailed: 'Die Ereignisse lassen sich gerade nicht laden.', logEmpty: 'Nichts passt zu diesem Filter.',
  logKind: { swept: 'Level gesweept', broken: 'Level gebrochen', choch: 'CHoCH', bos: 'BOS', setupActive: 'Setup aktiv', spreadHigh: 'Hoher Spread' },
  noLog: 'In den letzten drei Tagen nichts Auffälliges.',
  loading: 'Analyse wird berechnet …',
  failed: 'Zurzeit keine Analyse möglich. Ein neuer Versuch läuft.',
  chooseSymbol: 'Wähle ein Symbol für die Analyse.',
  unsaved: 'Nicht gespeichert, ein neuer Versuch läuft.',
  unknown: '–',

  lastTick: 'Letzter Tick',
  ago: (s: number) => (s < 1 ? 'gerade eben' : s < 120 ? `vor ${s} s` : `vor ${number(Math.floor(s / 60), 0)} min`),
  usualSpread: (r: number) => `${number(r)}× normal`,

  above: 'darüber',
  below: 'darunter',
  priceNow: 'Preis',
  atPrice: 'auf Preishöhe',
  swept: 'gesweept',
  noLevels: 'Noch keine Liquidity Pools bekannt.',

  volumeOf: (tf: string, grade: string, ratio: number) => `Letzte ${tf}-Kerze: ${number(ratio)}× normal, ${grade} (gegen 20 Tage, gleiche Uhrzeit)`,
  usually: (now: string, range: string) => `${now} von ${range} üblich`,
  checkMet: 'erfüllt',
  checkMissing: 'fehlt',
  checkOpen: 'nicht bekannt',
  points: (n: number) => `${n}/10`,
  spike: 'Letzte Spitze',
  volumeHint: 'MT5 zählt bei Währungen nur Kursänderungen (Ticks), kein Börsenvolumen.',

  atrHint: 'ATR 14, aus geschlossenen Kerzen',
  dayTop: 'Tagesrange oben',
  dayBottom: 'Tagesrange unten',
  dayRange: 'Heute gelaufen',
  spreadAtr: 'Spread zu ATR',

  score: 'Confluence',
  entry: 'Entry',
  stop: 'Stop',
  target: 'Target',
  atEntry: 'jetzt',
  reward: (n: number) => `1 : ${number(n)}`,
  planIt: 'Im Chart planen',
  past: 'Der Kurs ist schon durch den Entry gelaufen.',
  noPlan: 'Kein Plan mit genug Abstand zum Ziel.',
  risk: 'Risiko',
  noRisk: 'Keine Lots, Risiko nicht eingestellt',
  noLots: (why: string) => `Keine Lots, ${why}`,
  notSet: 'nicht eingestellt',
  notKnown: 'nicht berechenbar',
  tooSmall: 'kleinste Lotgröße riskiert mehr',
  needsPlan: 'braucht Risiko und Plan',
  disclaimer: 'Rechnet aus vergangenen Kerzen, keine Empfehlung. Es wird keine Order gesendet.',

  rulesIntro: 'Daraus rechnen „Handeln“ und „Analyse“ die Lots und was heute noch übrig ist.',
  rulesNote: 'Diese Werte warnen und rechnen nur. Sie sperren keine Orders. Für Orders der KI gelten eigene Grenzen. In der Analyse sieht sie auch diese Werte.',
  riskPercent: 'Risiko je Trade',
  riskHint: 'Verlust, wenn der Stop Loss greift',
  dailyLimit: 'Tagesverlust-Limit',
  dailyHint: 'Beginnt um Mitternacht Broker-Zeit neu',
  maxLimit: 'Max Drawdown',
  maxHint: 'Zählt fest ab dem Startkapital',
  startBalance: 'Startkapital',
  startHint: 'Kontostand, ab dem gezählt wird',
  startNeeded: 'Für den Max Drawdown fehlt das Startkapital.',
  spreadLimit: 'Spread-Grenze',
  spreadHint: 'Ab hier zeigt die Analyse „No-Trade“',
  ofAtr: '% des ATR',
  unitOf: 'Einheit',
  cancel: 'Abbrechen',
  save: 'Übernehmen',

  spreadNote: 'Spread > 2× normal',
}, {
  title: 'Analysis',
  matrix: 'Timeframes compared',
  columns: { timeframe: 'TF', trend: 'Trend', structure: 'Structure', volume: 'Tick vol.', bias: 'Bias' },
  view: 'View', ownViews: 'Your own', newView: 'New view', viewName: 'Name of the view', create: 'Create', reallyDelete: 'Really delete?',
  resetView: (name: string) => `Empty “${name}”`, deleteView: (name: string) => `Delete “${name}”`, noCards: 'still empty', keyOf: (n: number) => `Ctrl ${n}`,
  tool: 'Tool', addTool: 'Add a tool', allTools: (name: string) => `“${name}” already has all tools.`,
  emptyView: 'This view is still empty. Put cards into it with “+ Tool”.', suggest: 'Load the suggestion', suggestFor: (name: string) => `Load the suggestion for “${name}”`, suggestion: (cards: string) => `The suggestion: ${cards}`, showLog: 'Show the list of events', hideLog: 'Hide the list of events', dragHint: 'Drag cards to arrange them',
  menuOf: (card: string) => `Menu of the card ${card}`, openWide: 'Open wide', configure: 'Settings', riskRules: 'Risk settings', reading: 'Detection settings', setAlarm: 'Set an alert', asLines: 'Show in the chart', asLevels: 'Show as lines in the chart',
  alsoIn: 'Also in view', removeCard: 'Remove from the view', removeFrom: (name: string) => `Remove from “${name}”`,
  spreadNow: 'Spread now', usual: (n: string) => `usually ${n}`, ofLimit: (percent: number, limit: number) => `${number(percent, 0)}%, limit ${number(limit, 0)}%`,
  ofUsualTicks: (tf: string) => `of the usual ticks, last ${tf} candle against 20 days`,
  widen: 'Wide view',
  narrow: 'Narrow view',
  quality: { live: 'Live', delayed: 'Delayed', gaps: 'Gaps', closed: 'Closed' },
  log: 'Events',
  today: 'Today',
  lastDays: 'Last three days',
  since: { 0: 'Newest', 1: 'Today', 7: '7 days', 30: '30 days' }, filterLog: 'Filter and save events', logSince: 'Period', logKinds: 'Kind', logSave: 'Save', asFile: 'CSV or JSON', openJournal: 'Open journal', asCsv: 'As CSV for spreadsheets', asJson: 'As JSON', logFailed: 'The events cannot be loaded right now.', logEmpty: 'Nothing fits this filter.',
  logKind: { swept: 'Level swept', broken: 'Level broken', choch: 'CHoCH', bos: 'BOS', setupActive: 'Setup active', spreadHigh: 'Wide spread' },
  noLog: 'Nothing notable in the last three days.',
  loading: 'Calculating the analysis …',
  failed: 'No analysis possible right now. Trying again.',
  chooseSymbol: 'Choose a symbol for the analysis.',
  unsaved: 'Not saved, trying again.',
  unknown: '–',

  lastTick: 'Last tick',
  ago: (s: number) => (s < 1 ? 'just now' : s < 120 ? `${s} s ago` : `${number(Math.floor(s / 60), 0)} min ago`),
  usualSpread: (r: number) => `${number(r)}× normal`,

  above: 'above',
  below: 'below',
  priceNow: 'Price',
  atPrice: 'at the price',
  swept: 'swept',
  noLevels: 'No liquidity pools known yet.',

  volumeOf: (tf: string, grade: string, ratio: number) => `Last ${tf} candle: ${number(ratio)}× normal, ${grade} (against 20 days, same time of day)`,
  usually: (now: string, range: string) => `${now} of the usual ${range}`,
  checkMet: 'met',
  checkMissing: 'missing',
  checkOpen: 'not known',
  points: (n: number) => `${n}/10`,
  spike: 'Last spike',
  volumeHint: 'For currencies MT5 only counts price changes (ticks), not exchange volume.',

  atrHint: 'ATR 14, from closed candles',
  dayTop: 'Daily range top',
  dayBottom: 'Daily range bottom',
  dayRange: 'Moved today',
  spreadAtr: 'Spread to ATR',

  score: 'Confluence',
  entry: 'Entry',
  stop: 'Stop',
  target: 'Target',
  atEntry: 'now',
  reward: (n: number) => `1 : ${number(n)}`,
  planIt: 'Plan in the chart',
  past: 'The price has already run through the entry.',
  noPlan: 'No plan with enough distance to the target.',
  risk: 'Risk',
  noRisk: 'No lots, risk not set',
  noLots: (why: string) => `No lots, ${why}`,
  notSet: 'not set',
  notKnown: 'cannot be calculated',
  tooSmall: 'the smallest lot size risks more',
  needsPlan: 'needs risk and plan',
  disclaimer: 'Calculated from past candles, not a recommendation. No order is sent.',

  rulesIntro: '“Trade” and “Analysis” use them to calculate the lots and what is left for today.',
  rulesNote: 'These values only warn and calculate. They block no orders. The AI’s orders have their own limits. In the analysis it sees these values too.',
  riskPercent: 'Risk per trade',
  riskHint: 'Loss when the stop loss is hit',
  dailyLimit: 'Daily loss limit',
  dailyHint: 'Starts anew at midnight broker time',
  maxLimit: 'Max drawdown',
  maxHint: 'Always counts from the starting capital',
  startBalance: 'Starting capital',
  startHint: 'Balance to count from',
  startNeeded: 'The max drawdown needs the starting capital.',
  spreadLimit: 'Spread limit',
  spreadHint: 'From here on the analysis shows “No trade”',
  ofAtr: '% of the ATR',
  unitOf: 'Unit',
  cancel: 'Cancel',
  save: 'Apply',

  spreadNote: 'Spread > 2× normal',
})

export const viewNames: Record<BuiltIn, string> = pick(
  { start: 'Start', orderflow: 'Orderflow', markets: 'Märkte', statistics: 'Statistik', account: 'Konto' },
  { start: 'Start', orderflow: 'Order flow', markets: 'Markets', statistics: 'Statistics', account: 'Account' },
)

/** The cards: their names, a shorter one for the list of views, and what they are good for. */
export const cardWords: Record<CardId, { name: string; short: string; hint: string }> = pick({
  setup: { name: 'Setup und Risiko', short: 'Setup', hint: 'Checkliste, Entry, Stop, Target, Lots' },
  bias: { name: 'Bias und Zeitrahmen', short: 'Bias', hint: 'Trend, Struktur und Volumen von M15 bis D1' },
  liquidity: { name: 'Liquidität', short: 'Liquidität', hint: 'Abstand zu den nächsten Levels' },
  depth: { name: 'Markttiefe', short: 'Markttiefe', hint: 'Kauf- und Verkaufseite im Orderbuch deines Brokers' },
  walls: { name: 'Walls', short: 'Walls', hint: 'Ungewöhnlich große Stufen im Orderbuch' },
  execution: { name: 'Ausführung', short: 'Ausführung', hint: 'Spread gegen das Übliche und gegen den ATR' },
  volume: { name: 'Relatives Volumen', short: 'Relatives Volumen', hint: 'Gegen die gleiche Uhrzeit der letzten 20 Tage' },
  volatility: { name: 'Volatilität', short: 'Volatilität', hint: 'Wie unruhig es gerade ist, gegen die Vergangenheit' },
  pulse: { name: 'Marktpuls', short: 'Marktpuls', hint: 'Druck, Tempo und Abweichung der letzten Minuten' },
  spots: { name: 'Auffälligkeiten', short: 'Auffälligkeiten', hint: 'Die letzten Sweeps und Absorptionen' },
  sentiment: { name: 'Stimmung privater Trader', short: 'Stimmung', hint: 'Anteil Käufer und Verkäufer bei einem Anbieter' },
  rates: { name: 'Zinsen und Risiko', short: 'Zinsen', hint: 'US10Y, VIX und DXY' },
  cot: { name: 'COT-Report', short: 'COT', hint: 'Wie Spekulanten und Absicherer an der Börse stehen' },
  strength: { name: 'Währungsstärke', short: 'Währungsstärke', hint: 'Acht Währungen gegen ihren Durchschnitt' },
  correlation: { name: 'Korrelation', short: 'Korrelation', hint: 'Welche Symbole gleich oder gegenläufig laufen' },
  leadLag: { name: 'Lead-Lag', short: 'Lead-Lag', hint: 'Welches von zwei Symbolen zuerst läuft' },
  smt: { name: 'SMT-Divergenz', short: 'SMT', hint: 'Neue Hochs oder Tiefs, die nur eines macht' },
  sessions: { name: 'Session-Statistik', short: 'Sessions', hint: 'Tagesrange und Sweeps nach Uhrzeit' },
  regime: { name: 'Regime', short: 'Regime', hint: 'Trend, Range oder hohe Volatilität' },
  expected: { name: 'Erwartete Bewegung', short: 'Bewegung', hint: 'Wie weit es bis zum Schluss üblicherweise geht' },
  monteCarlo: { name: 'Monte Carlo', short: 'Monte Carlo', hint: 'Wie oft deine Limits brechen würden' },
  excursions: { name: 'MAE / MFE', short: 'MAE / MFE', hint: 'Wie weit Trades ins Minus und ins Plus liefen' },
  exposure: { name: 'Exposure', short: 'Exposure', hint: 'Worauf alle Positionen zusammen setzen' },
  divergences: { name: 'Divergenzen', short: 'Divergenzen', hint: 'Hochs und Tiefs, denen Delta, Volumen oder RSI nicht folgen' },
  barrier: { name: 'Triple-Barrier', short: 'Triple-Barrier', hint: 'Was aus Setups wurde: Ziel, Stop oder Zeit' },
  triggers: { name: 'Nach Auslöser', short: 'Nach Auslöser', hint: 'Welches Setup wie oft sein Ziel erreichte' },
  equity: { name: 'Equity-Kurve', short: 'Equity-Kurve', hint: 'Kontostand nach jedem Trade, mit Rückgängen' },
  sources: { name: 'Woher der Gewinn kommt', short: 'Gewinnquellen', hint: 'Gewinn nach Session, Symbol, Wochentag und Tag' },
  rules: { name: 'Kontoregeln', short: 'Kontoregeln', hint: 'Grenzen und Ziele deines Kontos, und wie du stehst' },
  rulesLog: { name: 'Protokoll', short: 'Protokoll', hint: 'Warnungen, Sperren und abgelehnte Orders' },
  rulesHistory: { name: 'Verlauf', short: 'Verlauf', hint: 'Equity gegen Ziel und Grenzen, die letzten Tage' },
  rulesDays: { name: 'Handelstage', short: 'Handelstage', hint: 'Welche Tage für deine Regeln zählen' },
}, {
  setup: { name: 'Setup and risk', short: 'Setup', hint: 'Checklist, entry, stop, target, lots' },
  bias: { name: 'Bias and timeframes', short: 'Bias', hint: 'Trend, structure and volume from M15 to D1' },
  liquidity: { name: 'Liquidity', short: 'Liquidity', hint: 'Distance to the nearest levels' },
  depth: { name: 'Market depth', short: 'Market depth', hint: 'Buy side and sell side in the order book of your broker' },
  walls: { name: 'Walls', short: 'Walls', hint: 'Unusually large steps in the order book' },
  execution: { name: 'Execution', short: 'Execution', hint: 'Spread against the usual and against the ATR' },
  volume: { name: 'Relative volume', short: 'Relative volume', hint: 'Against the same time of the last 20 days' },
  volatility: { name: 'Volatility', short: 'Volatility', hint: 'How restless it is, against the past' },
  pulse: { name: 'Market pulse', short: 'Market pulse', hint: 'Pressure, speed and deviation of the last minutes' },
  spots: { name: 'Events in the flow', short: 'Events', hint: 'The last sweeps and absorptions' },
  sentiment: { name: 'Retail sentiment', short: 'Sentiment', hint: 'Share of buyers and sellers at one provider' },
  rates: { name: 'Rates and risk', short: 'Rates', hint: 'US10Y, VIX and DXY' },
  cot: { name: 'COT report', short: 'COT', hint: 'How speculators and hedgers stand at the exchange' },
  strength: { name: 'Currency strength', short: 'Currency strength', hint: 'Eight currencies against their average' },
  correlation: { name: 'Correlation', short: 'Correlation', hint: 'Which symbols move together or against each other' },
  leadLag: { name: 'Lead-lag', short: 'Lead-lag', hint: 'Which of two symbols moves first' },
  smt: { name: 'SMT divergence', short: 'SMT', hint: 'New highs or lows that only one of them makes' },
  sessions: { name: 'Session statistics', short: 'Sessions', hint: 'Daily range and sweeps by hour' },
  regime: { name: 'Regime', short: 'Regime', hint: 'Trend, range or high volatility' },
  expected: { name: 'Expected move', short: 'Move', hint: 'How far it usually goes until the close' },
  monteCarlo: { name: 'Monte Carlo', short: 'Monte Carlo', hint: 'How often your limits would break' },
  excursions: { name: 'MAE / MFE', short: 'MAE / MFE', hint: 'How far trades went into loss and profit' },
  exposure: { name: 'Exposure', short: 'Exposure', hint: 'What all positions together bet on' },
  divergences: { name: 'Divergences', short: 'Divergences', hint: 'Highs and lows that delta, volume or RSI did not follow' },
  barrier: { name: 'Triple barrier', short: 'Triple barrier', hint: 'What became of setups: target, stop or time' },
  triggers: { name: 'By trigger', short: 'By trigger', hint: 'Which setup reached its target how often' },
  equity: { name: 'Equity curve', short: 'Equity curve', hint: 'The balance after each trade, with its falls' },
  sources: { name: 'Where the profit comes from', short: 'Profit sources', hint: 'Profit by session, symbol, weekday and day' },
  rules: { name: 'Account rules', short: 'Account rules', hint: 'Limits and targets of your account, and how you stand' },
  rulesLog: { name: 'Log', short: 'Log', hint: 'Warnings, locks and refused orders' },
  rulesHistory: { name: 'History', short: 'History', hint: 'Equity against target and limits, the last days' },
  rulesDays: { name: 'Trading days', short: 'Trading days', hint: 'Which days count for your rules' },
})

/** The indicators that the program draws itself, see `own.ts`. */
export const ownWords = pick({
  names: {
    structure: 'Marktstruktur', levels: 'Level', sessions: 'Sessions', orderBlocks: 'Order Blocks', gaps: 'Fair Value Gaps', ote: 'OTE-Zone', ema: 'EMA', vwap: 'VWAP',
    profile: 'Volume Profile', atrBands: 'ATR-Bänder', volume: 'Volumen', delta: 'Kumuliertes Delta', dots: 'Volume Dots', absorption: 'Absorption', sweeps: 'Sweeps und Stop-Runs', divergences: 'Divergenzen', barriers: 'Triple-Barrier', anchored: 'Anchored VWAP', us10y: 'US10Y', cot: 'COT', heatmap: 'Order-Book-Heatmap', tracker: 'Liquidity Tracker', imbalance: 'Order Book Imbalance',
  },
  /** Where scripts of the same name are beside them. */
  library: { ema: 'EMA kurz / lang', vwap: 'VWAP (Tag)' } as Partial<Record<string, string>>,
  hints: {
    structure: 'Swings, BOS, CHoCH und Premium/Discount', levels: 'Vortag, Vorwoche, Equal Highs/Lows', sessions: 'Killzones: Zeitfenster von Asia, London und New York mit High und Low',
    orderBlocks: 'Zonen vor starken Bewegungen, mit Stärke', gaps: 'Offene Lücken zwischen drei Kerzen, mit Stärke', ote: 'Rücklauf in den Trend, 62 bis 79 % der letzten Bewegung', ema: 'Die zwei üblichen Durchschnitte',
    vwap: 'Durchschnittspreis des Tages nach Tick Volume', profile: 'Tick Volume je Preis, mit POC und Value Area', atrBands: 'Wie weit ein Tag üblicherweise geht',
    volume: 'Tick Volume je Kerze, unten im Chart', delta: 'Kursänderungen nach oben minus nach unten, eigenes Feld', dots: 'Schnelle Kursänderungen als Kreise',
    absorption: 'Viele Ticks, aber der Preis steht', sweeps: 'Geräumte Hochs und Tiefs', divergences: 'Hochs und Tiefs, denen Delta, Volumen oder RSI nicht folgen', barriers: 'Setups mit Ziel, Stop und Zeitgrenze, und was daraus wurde', anchored: 'Ab dem letzten Swing oder Session-Beginn, mit Bändern',
    us10y: 'Rendite der US-Anleihe mit zehn Jahren, unter dem Chart', cot: 'Kontrakte netto aus dem COT-Report, unter dem Chart', heatmap: 'Markttiefe über die Zeit, mit Walls und Filter', tracker: 'Summe beider Seiten im Orderbuch, unter dem Chart', imbalance: 'Anteil der Kaufseite im Orderbuch, unter dem Chart',
  },
  most: 'Höchstens', mostEach: 'Höchstens je Zeitrahmen', frames: 'Aus welchen Zeitrahmen', framesHint: 'Ohne Auswahl gilt der Zeitrahmen des Charts. Eine Zone gilt nach Schluss ihrer Kerze.', ofTen: 'von 10', labelsStrength: 'Beschriftung und Stärke zeigen',
  look: 'Darstellung', plain: 'Einfarbig', sides: 'Kauf/Verkauf geteilt', dotsNote: 'Grün heißt, der Kurs wurde nach oben gehandelt, rot nach unten. Die Größe zählt Kursänderungen, nicht Lots.',
  strength: 'Ab Stärke', untouched: 'Nur unberührte', labels: 'Beschriftung zeigen', height: 'Höhe in % des Charts',
  since: (time: number) => `seit ${shortMoment(time, Date.now())}`,
  anchor: 'Anker', bands: 'Bänder', noBands: 'aus', anchorKinds: { swing: 'Swing', session: 'Session', news: 'Nachricht', free: 'Frei' }, anchorNames: { News: 'Nachricht', Free: 'Frei' } as Record<string, string>,
  anchorHints: {
    swing: (at: string) => `${at}, wandert mit. Zum Verschieben ziehen.`, session: (at: string) => `Beginn ${at}. Zum Verschieben ziehen.`, news: (name: string, time: string) => `${name}, ${time}.`, noNews: 'Keine wichtige Nachricht bekannt. Dafür muss der Kalender eingeschaltet sein.',
    free: (time: string) => `Ab ${time}. Zum Verschieben ziehen.`, notFree: 'Noch keine Kerze gewählt.',
  },
  pickAnchor: 'Im Chart wählen', picking: 'Klicke auf die Kerze, bei der der Anchored VWAP beginnen soll.', band: (n: number) => `Band ${n} σ`,
  gather: 'Zusammenfassen', gatherHint: '0: ein Fünftel der Kerze. Bei wenigen Sekunden gibt es in ruhigen Märkten weniger Kreise.', seconds: 'Sekunden',
  alarmDots: 'Alarm bei besonders großen Kreisen', fromSo: (n: number) => `Ab ${n} Ticks.`, alarmZones: (symbol: string, frame: string) => `Alarm, wenn ${symbol} eine Zone in ${frame} berührt`, zonesAlso: 'Er gilt für Order Blocks und Fair Value Gaps.', noAlarmRoom: 'Es gibt schon zu viele Alarme. Lösche erst einen.',
  fromTicks: 'Zeigen ab', size: 'Größe der Kreise', split: 'Kauf und Verkauf geteilt', largest: 'Nur die größten 10 %', numbers: 'Zahl in große Kreise schreiben', near: 'Näherung', atLeast: (n: number) => `ab ${n} Ticks`,
  held: { up: (at: string) => `Absorption: Käufer halten ${at}`, down: (at: string) => `Absorption: Verkäufer halten ${at}`, flat: (at: string) => `Absorption ${at}` }, swept: (above: boolean, at: string) => `Sweep ${above ? 'über' : 'unter'} ${at}`, estimated: 'geschätzt',
  apart: 'Nur solche, die sich nicht überlappen', divergence: 'Divergenz', diverges: { up: (of: string) => `Bullishe Divergenz${of}: Tief tiefer`, down: (of: string) => `Bearishe Divergenz${of}: Hoch höher` }, kinds: { delta: 'Delta', volume: 'Volumen', rsi: 'RSI' }, follows: { up: 'Delta höher', down: 'Delta tiefer' },
  outcomes: { profit: 'Ziel', stop: 'Stop', unclear: 'Stop', time: 'Zeit', runs: 'läuft' },
  day: 'Vortag', week: 'Vorwoche', today: 'Tag', open: 'nur offene', last: (n: number) => `letzte ${n}`, usualRange: 'übliche Tagesrange', ticks: 'Tick Volume je Kerze', daily: 'Tageswert', book: 'Buch deines Brokers', nothing: 'nichts gewählt', notInReplay: 'nicht im Replay',
  until: 'bis', oteFrom: 'Zone ab %', oteMiddle: 'Mitte bei %', oteTo: 'Zone bis %', oteHalf: 'Linie bei 50 %', oteMove: 'Bewegung zeigen',
  shortAverage: 'Kurzer EMA', longAverage: 'Langer EMA', short: 'Kurz', long: 'Lang', windowsTitle: 'Sessions und Killzones', windows: 'Zeitfenster', windowsHint: 'Je Fenster: Name von-bis strip, box oder off, getrennt mit ;', zone: 'Uhrzeiten in',
  extend: 'Hoch und Tief danach verlängern', recent: 'Nur die letzten 3 Tage', notify: 'Hinweis, wenn ein Fenster beginnt',
  inChart: 'Im Chart jetzt', shift: (hours: string, follows: boolean) => `${hours} Std.${follows ? ', folgt der Sommerzeit' : ''}`, sameTime: 'gleiche Uhrzeit', noClock: 'Serverzeit noch unbekannt',
  fromTo: 'Von und bis', draw: 'Zeichnen', drawn: { strip: 'Streifen', box: 'Box', off: 'Aus' }, ownWindow: 'Eigenes Zeitfenster', take: 'Übernehmen', ownName: (n: number) => `Fenster ${n}`,
  nameOf: 'Name', begins: (name: string) => `Beginn von ${name}`, ends: (name: string) => `Ende von ${name}`, colorOf: (name: string) => `Farbe von ${name}`, drawOf: (name: string) => `${name} zeichnen`,
  badTime: 'Uhrzeit als 07:00 eingeben', sameTimes: 'Von und bis dürfen nicht gleich sein', doubleName: 'Jedes Fenster braucht einen eigenen Namen', removeWindow: (name: string) => `${name} entfernen`,
  started: (name: string, from: string, to: string) => `${name} beginnt, ${from} bis ${to}`, detail: 'Killzone',
  move: (from: string, to: string, bullish: boolean) => `Bewegung ${from} bis ${to}, ${bullish ? 'bullish' : 'bearish'}`, onBlock: 'Trifft auf Order Block', noBlock: 'Kein Order Block dort',
  prepare: 'Limit vorbereiten', alarm: 'Alarm an der Zone', oteSettings: 'OTE-Zone einstellen',
}, {
  names: {
    structure: 'Market structure', levels: 'Levels', sessions: 'Sessions', orderBlocks: 'Order blocks', gaps: 'Fair value gaps', ote: 'OTE zone', ema: 'EMA', vwap: 'VWAP',
    profile: 'Volume profile', atrBands: 'ATR bands', volume: 'Volume', delta: 'Cumulative delta', dots: 'Volume dots', absorption: 'Absorption', sweeps: 'Sweeps and stop runs', divergences: 'Divergences', barriers: 'Triple barrier', anchored: 'Anchored VWAP', us10y: 'US10Y', cot: 'COT', heatmap: 'Order book heatmap', tracker: 'Liquidity tracker', imbalance: 'Order book imbalance',
  },
  library: { ema: 'EMA short / long', vwap: 'VWAP (day)' } as Partial<Record<string, string>>,
  hints: {
    structure: 'Swings, BOS, CHoCH and premium/discount', levels: 'Previous day, previous week, equal highs/lows', sessions: 'Killzones: time windows of Asia, London and New York with high and low',
    orderBlocks: 'Zones before strong moves, with their strength', gaps: 'Open gaps between three candles, with their strength', ote: 'Pullback in the trend, 62 to 79 % of the last move', ema: 'The two usual averages',
    vwap: 'Average price of the day by tick volume', profile: 'Tick volume by price, with POC and value area', atrBands: 'How far a day usually goes',
    volume: 'Tick volume per candle, at the bottom of the chart', delta: 'Price changes up minus down, in its own area', dots: 'Fast price changes as circles',
    absorption: 'Many ticks, but the price stands still', sweeps: 'Highs and lows that were taken', divergences: 'Highs and lows that delta, volume or RSI did not follow', barriers: 'Setups with target, stop and time limit, and what became of them', anchored: 'From the last swing or session start, with bands',
    us10y: 'Yield of the ten-year US bond, below the chart', cot: 'Net contracts from the COT report, below the chart', heatmap: 'Market depth over time, with walls and a filter', tracker: 'Sum of both sides of the order book, below the chart', imbalance: 'Share of the buy side in the order book, below the chart',
  },
  most: 'At most', mostEach: 'At most per timeframe', frames: 'From which timeframes', framesHint: 'Without a choice that of the chart. A zone counts after its candle has closed.', ofTen: 'of 10', labelsStrength: 'Show labels and strength',
  look: 'Look', plain: 'One colour', sides: 'Buys and sells split', dotsNote: 'Green means that the price was traded upwards, red downwards. The size counts price changes, not lots.',
  strength: 'From strength', untouched: 'Only untouched', labels: 'Show labels', height: 'Height in % of the chart',
  since: (time: number) => `since ${shortMoment(time, Date.now())}`,
  anchor: 'Anchor', bands: 'Bands', noBands: 'off', anchorKinds: { swing: 'Swing', session: 'Session', news: 'News', free: 'Free' }, anchorNames: {} as Record<string, string>,
  anchorHints: {
    swing: (at: string) => `${at}, moves along. Drag it to another place.`, session: (at: string) => `Start of ${at}. Drag it to another place.`, news: (name: string, time: string) => `${name}, ${time}.`, noNews: 'No important news is known. The calendar has to be turned on for this.',
    free: (time: string) => `From ${time} on. Drag it to another place.`, notFree: 'No candle chosen yet.',
  },
  pickAnchor: 'Choose in the chart', picking: 'Click on the candle where the anchored VWAP should begin.', band: (n: number) => `Band ${n} σ`,
  gather: 'Put together', gatherHint: '0: a fifth of the candle. With few seconds there are fewer circles in quiet markets.', seconds: 'seconds',
  alarmDots: 'Alert for very large circles', fromSo: (n: number) => `From ${n} ticks on.`, alarmZones: (symbol: string, frame: string) => `Alert when ${symbol} touches a zone in ${frame}`, zonesAlso: 'It counts for order blocks and fair value gaps.', noAlarmRoom: 'There are too many alerts already. Delete one first.',
  fromTicks: 'Show from', size: 'Size of the circles', split: 'Split into buys and sells', largest: 'Only the largest 10%', numbers: 'Write the number into large circles', near: 'Approximation', atLeast: (n: number) => `from ${n} ticks`,
  held: { up: (at: string) => `Absorption: buyers hold ${at}`, down: (at: string) => `Absorption: sellers hold ${at}`, flat: (at: string) => `Absorption ${at}` }, swept: (above: boolean, at: string) => `Sweep ${above ? 'above' : 'below'} ${at}`, estimated: 'estimated',
  apart: 'Only those that do not overlap', divergence: 'Divergence', diverges: { up: (of: string) => `Bullish divergence${of}: lower low`, down: (of: string) => `Bearish divergence${of}: higher high` }, kinds: { delta: 'Delta', volume: 'Volume', rsi: 'RSI' }, follows: { up: 'Delta higher', down: 'Delta lower' },
  outcomes: { profit: 'Target', stop: 'Stop', unclear: 'Stop', time: 'Time', runs: 'running' },
  day: 'Previous day', week: 'Previous week', today: 'Day', open: 'only open', last: (n: number) => `last ${n}`, usualRange: 'usual daily range', ticks: 'Tick volume per candle', daily: 'daily figure', book: 'book of your broker', nothing: 'nothing chosen', notInReplay: 'not in the replay',
  until: 'to', oteFrom: 'Zone from %', oteMiddle: 'Middle at %', oteTo: 'Zone to %', oteHalf: 'Line at 50 %', oteMove: 'Show the move',
  shortAverage: 'Short EMA', longAverage: 'Long EMA', short: 'Short', long: 'Long', windowsTitle: 'Sessions and killzones', windows: 'Time window', windowsHint: 'For each window: name from-to strip, box or off, separated by ;', zone: 'Times in',
  extend: 'Extend high and low afterwards', recent: 'Only the last 3 days', notify: 'Tell when a window begins',
  inChart: 'In the chart now', shift: (hours: string, follows: boolean) => `${hours} h${follows ? ', follows daylight saving' : ''}`, sameTime: 'the same time', noClock: 'Server time not known yet',
  fromTo: 'From and to', draw: 'Draw', drawn: { strip: 'Strip', box: 'Box', off: 'Off' }, ownWindow: 'Own time window', take: 'Apply', ownName: (n: number) => `Window ${n}`,
  nameOf: 'Name', begins: (name: string) => `Begin of ${name}`, ends: (name: string) => `End of ${name}`, colorOf: (name: string) => `Colour of ${name}`, drawOf: (name: string) => `Draw ${name}`,
  badTime: 'Enter a time like 07:00', sameTimes: 'From and to must not be the same', doubleName: 'Each window needs a name of its own', removeWindow: (name: string) => `Remove ${name}`,
  started: (name: string, from: string, to: string) => `${name} begins, ${from} to ${to}`, detail: 'Killzone',
  move: (from: string, to: string, bullish: boolean) => `Move from ${from} to ${to}, ${bullish ? 'bullish' : 'bearish'}`, onBlock: 'Meets an order block', noBlock: 'No order block there',
  prepare: 'Prepare limit', alarm: 'Set an alarm here', oteSettings: 'Settings of the OTE zone',
})

export const spanNames = { asia: 'Asia', london: 'London', newYork: 'New York', londonClose: pick('London-Schluss', 'London close') }

export const arrows: Record<Direction, string> = { up: '↑', flat: '→', down: '↓' }
export const trendNames: Record<Direction, string> = pick({ up: 'steigend', flat: 'seitwärts', down: 'fallend' }, { up: 'rising', flat: 'sideways', down: 'falling' })
export const biasNames: Record<Bias, string> = { bullish: 'bullish', neutral: 'neutral', bearish: 'bearish' }
export const structureNames = { bullish: 'bullish', bearish: 'bearish', ranging: 'Range' }
export const locationNames: Record<Location, string> = { premium: 'Premium', equilibrium: 'Equilibrium', discount: 'Discount' }
export const gradeNames: Record<Grade, string> = pick({ low: 'niedrig', normal: 'normal', high: 'hoch' }, { low: 'low', normal: 'normal', high: 'high' })
export const sessionNames: Record<Session, string> = { asia: 'Asian', london: 'London', newYork: 'New York', overlap: 'Overlap London/NY' }
export const sessionShort: Record<Session, string> = { asia: 'Asia', london: 'LDN', newYork: 'NY', overlap: 'LDN/NY' }
export const checkNames: Record<Check, string> = {
  htfBias: 'HTF-Bias', sweep: 'Sweep', choch: 'CHoCH', zone: 'OB/FVG', volume: 'Tick Volume', session: 'Session',
}
/** For a narrow place, and in full. */
export const checkShort: Record<Check, [short: string, full: string]> = {
  htfBias: ['HTF-Bias', 'HTF-Bias'], sweep: ['Sweep', 'Liquidity Sweep'], choch: ['CHoCH', 'CHoCH'], zone: ['OB/FVG', pick('Order Block oder FVG', 'Order block or FVG')],
  volume: ['Tick Volume', 'Tick Volume'], session: ['Session', pick('Session, die zählt', 'Session that counts')],
}
export const setupNames: Record<SetupKind, string> = {
  sweepChochOrderBlock: 'Sweep + CHoCH + OB', fvgRetest: 'FVG-Retest', rangePlay: 'Range-Play',
}
export const stateNames = pick(
  { active: 'Setup aktiv', watch: 'Beobachten', none: 'Kein Setup', noTrade: 'No-Trade' },
  { active: 'Setup active', watch: 'Watch', none: 'No setup', noTrade: 'No trade' },
)

const levelNames: Record<LevelKind, [high: string, low: string]> = {
  previousDay: ['Previous Day High', 'Previous Day Low'],
  previousWeek: ['Weekly High', 'Weekly Low'],
  asia: ['Asian High', 'Asian Low'],
  london: ['London High', 'London Low'],
  newYork: ['NY High', 'NY Low'],
  equal: ['Equal Highs', 'Equal Lows'],
  swing: ['Swing High', 'Swing Low'],
}
const shortNames: Record<LevelKind, [high: string, low: string]> = {
  previousDay: ['PDH', 'PDL'], previousWeek: ['PWH', 'PWL'], asia: ['Asia H', 'Asia L'], london: ['LDN H', 'LDN L'],
  newYork: ['NY H', 'NY L'], equal: ['EQH', 'EQL'], swing: ['SH', 'SL'],
}
export const levelName = (kind: LevelKind, high: boolean) => levelNames[kind][high ? 0 : 1]
export const levelShort = (kind: LevelKind, high: boolean) => shortNames[kind][high ? 0 : 1]

export const unitName = (unit: Analysis['unit'], n: number) => (unit === 'pips' ? (Math.abs(n) === 1 ? pick('Pip', 'pip') : pick('Pips', 'pips')) : Math.abs(n) === 1 ? pick('Punkt', 'point') : pick('Punkte', 'points'))
export const pips = (n: number, unit: Analysis['unit']) => `${number(Math.abs(n))} ${unitName(unit, n)}`

/** "18 Pips = 1,1 ATR", without a direction. */
export const distance = (d: Distance, unit: Analysis['unit']) =>
  d.atr === null ? pips(d.pips, unit) : `${pips(d.pips, unit)} = ${number(Math.abs(d.atr))} ATR`

/** Only the average true ranges, or pips if they are not known. */
export const atrs = (d: Distance, unit: Analysis['unit']) => (d.atr === null ? pips(d.pips, unit) : `${number(Math.abs(d.atr))} ATR`)

export const directedAtr = (d: Distance, unit: Analysis['unit']) => d.atr === 0 ? w.atPrice : `${atrs(d, unit)} ${d.pips >= 0 ? w.above : w.below}`

export const directed = (d: Distance, unit: Analysis['unit']) => `${distance(d, unit)} ${d.pips >= 0 ? w.above : w.below}`

export const zoneName = (z: Zone) => `${z.kind === 'orderBlock' ? 'Order Block' : 'FVG'} ${z.direction === 'up' ? 'bullish' : 'bearish'}`

export const structureOf = (r: Row): string => {
  if (!r.structure) return w.unknown
  if (r.structure === 'ranging' || !r.lastBreak) return structureNames[r.structure]
  return `${r.lastBreak.kind === 'bos' ? 'BOS' : 'CHoCH'} ${r.lastBreak.direction}`
}

/** "Do 31.12. 14:30" or "Thu 31/12 14:30" on the server's clock. */
export const moment = (time: number) =>
  new Intl.DateTimeFormat(locale, { weekday: 'short', day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit', timeZone: 'UTC' }).format(time).replaceAll(',', '')

/** The time alone for today, otherwise the day. `now` in ms on the server's clock. */
export function shortMoment(time: number, now: number): string {
  const [day, clock] = new Date(time).toISOString().split('T') as [string, string]
  return day === new Date(now).toISOString().slice(0, 10) ? clock.slice(0, 5) : pick(`${day.slice(8)}.${day.slice(5, 7)}.`, `${day.slice(8)}/${day.slice(5, 7)}`)
}

export function noteText(n: Note): string {
  const frame = n.timeframe ? ` ${n.timeframe}` : ''
  const way = n.direction === 'up' ? pick(' nach oben', ' up') : n.direction === 'down' ? pick(' nach unten', ' down') : ''
  switch (n.kind) {
    case 'swept': return `${levelName(n.level!, n.high === true)} ${w.swept}`
    case 'broken': return `${levelName(n.level!, n.high === true)} ${pick('gebrochen', 'broken')}`
    case 'bos': return `BOS${frame}${way}`
    case 'choch': return `CHoCH${frame}${way}`
    case 'spreadHigh': return w.spreadNote
    case 'setupActive': return `${stateNames.active}${frame}, ${n.direction === 'up' ? 'long' : 'short'}`
  }
}

/** A long idea needs stops below a low to be taken, a short one those above a high. */
export const sweepFor = (side: 'buy' | 'sell') => (side === 'buy' ? pick('Sweep eines Tiefs', 'sweep of a low') : pick('Sweep eines Hochs', 'sweep of a high'))

const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

/** What each card says in one sentence. */
export const say = {
  data({ data }: Analysis): string {
    if (data.quality === 'closed') return pick('Der Markt ist geschlossen.', 'The market is closed.')
    if (data.quality === 'delayed') return pick('Der Feed hängt, Signale sind nicht verlässlich.', 'The feed is stuck, signals are not reliable.')
    if (data.quality === 'gaps') return pick(`Live, aber ${data.missing} ${data.missing === 1 ? 'M15-Kerze fehlt' : 'M15-Kerzen fehlen'}.`, `Live, but ${data.missing} M15 ${data.missing === 1 ? 'candle is' : 'candles are'} missing.`)
    if (data.spreadLight === 'red') return pick('Live, aber der Spread ist zu hoch.', 'Live, but the spread is too high.')
    if (data.spreadLight === 'yellow') return pick('Live, der Spread ist etwas hoch.', 'Live, the spread is a little high.')
    return pick('Live, die Daten sind vollständig.', 'Live, the data is complete.')
  },

  bias({ bias: b }: Analysis): string {
    if (b.known === 0) return pick('Zu wenig Kerzen für einen Bias.', 'Too few candles for a bias.')
    const name = capital(biasNames[b.bias])
    if (!b.location) return `${name}.`
    const place = locationNames[b.location]
    if (b.bias === 'neutral' || b.location === 'equilibrium') return pick(`${name}, Preis im ${place}.`, `${name}, price at ${place}.`)
    const good = (b.bias === 'bullish') === (b.location === 'discount')
    return good ? pick(`${name} und im ${place}.`, `${name} and in ${place}.`) : pick(`${name}, aber ${place}.`, `${name}, but ${place}.`)
  },

  /** Only the way to the next one. */
  nearest({ levels }: Analysis): string {
    const next = levels.filter((l) => l.state === 'open' && l.distance).sort((a, b) => Math.abs(a.distance!.pips) - Math.abs(b.distance!.pips))[0]
    return next ? pick(`Am nächsten: ${levelName(next.kind, next.high)}.`, `Nearest: ${levelName(next.kind, next.high)}.`) : w.noLevels
  },

  execution({ data: d }: Analysis): string {
    if (d.quality === 'closed') return pick('Der Markt ist geschlossen.', 'The market is closed.')
    if (d.quality === 'delayed') return pick('Der Feed hängt, keine frischen Kurse.', 'The feed is stuck, no fresh prices.')
    if (d.spreadLight === null) return pick('Noch kein Vergleich für den Spread.', 'No comparison for the spread yet.')
    return { green: pick('Der Spread ist normal.', 'The spread is normal.'), yellow: pick('Der Spread ist etwas hoch.', 'The spread is a little high.'), red: pick('Der Spread ist zu hoch.', 'The spread is too high.') }[d.spreadLight]
  },

  volume({ tickVolume: v }: Analysis): string {
    const now = v.grade === null ? pick('Noch kein Vergleich möglich.', 'No comparison possible yet.')
      : { low: pick('Ruhiger als sonst um diese Zeit.', 'Quieter than usual at this time.'), normal: pick('So viel los wie sonst um diese Zeit.', 'As busy as usual at this time.'), high: pick('Mehr los als sonst um diese Zeit.', 'Busier than usual at this time.') }[v.grade]
    if (v.divergence) return pick(`${now} Es bestätigt das letzte ${v.divergence === 'down' ? 'Hoch' : 'Tief'} nicht.`, `${now} It does not confirm the last ${v.divergence === 'down' ? 'high' : 'low'}.`)
    return now
  },

  volatility({ volatility: v }: Analysis): string {
    const regime = v.regime && gradeNames[v.regime]
    const used = v.dayUsed === null ? null : v.dayUsed >= 100 ? pick('die übliche Tagesrange ist erreicht', 'the usual daily range is reached') : pick(`${number(v.dayUsed, 0)} % der Tagesrange gelaufen`, `${number(v.dayUsed, 0)}% of the daily range used`)
    const parts = [regime, used].filter((p) => p !== null)
    return parts.length ? `${capital(parts.join(', '))}.` : pick('Zu wenig Kerzen.', 'Too few candles.')
  },

  setup({ setup: s, data }: Analysis): string {
    const reasons = {
      spread: pick(`Der Spread frisst ${number(data.spreadOfAtr ?? 0, 0)} % des ATR.`, `The spread eats ${number(data.spreadOfAtr ?? 0, 0)}% of the ATR.`),
      noLiveData: pick('Keine Live-Kurse.', 'No live prices.'),
      dailyLoss: pick('Das Tageslimit reicht dafür nicht.', 'The daily limit is not enough for this.'),
      maxLoss: pick('Der Max Drawdown reicht dafür nicht.', 'The max drawdown is not enough for this.'),
    }
    if (s.state === 'noTrade') return s.reasons.map((r) => reasons[r]).join(' ')
    if (!s.side) return pick('Keine Seite hat einen Vorteil.', 'Neither side has an advantage.')
    const side = s.side === 'buy' ? 'Long' : 'Short'
    if (s.state === 'active') return pick(`${side} am Entry, ${setupNames[s.kind!]}.`, `${side} at the entry, ${setupNames[s.kind!]}.`)
    const met = (c: Check) => s.checks.find((x) => x.check === c)?.met
    if (met('sweep') && met('choch') === false) return pick(`${side}: Sweep erfolgt, CHoCH fehlt.`, `${side}: sweep done, CHoCH missing.`)
    if (met('sweep') && met('choch') && met('zone') === false) return pick(`${side}: Sweep und CHoCH da, Preis ist an keiner Zone.`, `${side}: sweep and CHoCH there, price is at no zone.`)
    if (s.state === 'none') return pick(`Für ${side} spricht zu wenig.`, `Too little speaks for ${side}.`)
    const missing = s.checks.filter((c) => c.met === false).sort((a, b) => b.weight - a.weight).map((c) => (c.check === 'sweep' ? sweepFor(s.side!) : checkNames[c.check])).slice(0, 2)
    return missing.length ? pick(`${side}: es ${missing.length > 1 ? 'fehlen' : 'fehlt'} ${missing.join(' und ')}.`, `${side}: missing ${missing.join(' and ')}.`) : pick(`${side}: Preis ist noch nicht am Entry.`, `${side}: price is not at the entry yet.`)
  },
}

export function lotsText({ risk: r }: Analysis): string {
  if (r.lots !== null) return `${lots(r.lots)} Lots`
  return r.lotsProblem === 'tooSmall' ? w.tooSmall : r.lotsProblem === 'notComputable' ? w.notKnown : w.needsPlan
}

export function riskText({ risk: r }: Analysis): string {
  if (r.percent === null) return w.notSet
  const percent = withPercent(number(r.percent, 2))
  return r.money === null ? percent : `${percent}, ≈ ${money(r.money, r.currency)}`
}

export { number, price }

export const eventWords = pick({
  save: 'Exportieren', symbol: 'Symbol', timeframe: 'Zeitrahmen', allSymbols: 'Alle Symbole', allFrames: 'Alle Zeitrahmen', least: 'Ab Stärke', from: 'Von', to: 'Bis',
  strengthHint: '1 bis 5: wie weit über das Level, wie viele Ticks und wie wichtig Level oder Zeitrahmen sind. Von 10 zählt die Hälfte.',
  groups: { setup: 'Setup', bos: 'BOS', choch: 'CHoCH', sweep: 'Sweep', divergence: 'Divergenz', orderBlock: 'Order Block', fairValueGap: 'FVG', absorption: 'Absorption', alarm: 'Alarm' },
  alarmHint: 'Alarme, die sich seit dem Start von LumenView gemeldet haben', ai: 'KI', aiHint: 'Was die KI getan hat, steht in ihrem eigenen Protokoll.',
  columns: ['Zeit', 'Symbol', 'TF', 'Ereignis', 'Preis', 'Stärke', '1 Std. danach'], ofTen: (n: number) => `${n} von 10`, strength: (n: number) => `Stärke ${n}`,
  outcome: { running: 'läuft', target: 'Ziel', stop: 'Stop' }, askHint: 'Aus Bid-Kerzen. Bei Short löst der Broker den Stop am Ask aus, also um den Spread früher.', show: (what: string) => `${what} im Chart zeigen`,
  count: (n: number, all: number) => `${number(n)} von ${number(all)} Ereignissen. Klick springt im Chart an die Stelle.`, loading: (n: number, all: number) => `${n} von ${all} Symbolen geladen`,
  missing: (n: number) => (n === 1 ? 'Ein Symbol fehlt.' : `${n} Symbole fehlen.`),
  alarm: 'Als Alarm anlegen', noAlarm: 'Für die gewählten Arten gibt es keinen Alarm.', added: (what: string, symbol: string, tf: string) => `Alarm angelegt: ${what}, ${symbol} ${tf}`, full: 'Kein Platz mehr für weitere Alarme.',
}, {
  save: 'Export', symbol: 'Symbol', timeframe: 'Timeframe', allSymbols: 'All symbols', allFrames: 'All timeframes', least: 'From strength', from: 'From', to: 'To',
  strengthHint: '1 to 5: how far beyond the level, how many ticks, and how important the level or timeframe is. Out of 10 half counts.',
  groups: { setup: 'Setup', bos: 'BOS', choch: 'CHoCH', sweep: 'Sweep', divergence: 'Divergence', orderBlock: 'Order block', fairValueGap: 'FVG', absorption: 'Absorption', alarm: 'Alert' },
  alarmHint: 'Alerts that went off since LumenView started', ai: 'AI', aiHint: 'What the AI did is in its own log.',
  columns: ['Time', 'Symbol', 'TF', 'Event', 'Price', 'Strength', '1 h later'], ofTen: (n: number) => `${n} of 10`, strength: (n: number) => `Strength ${n}`,
  outcome: { running: 'running', target: 'Target', stop: 'Stop' }, askHint: 'From bid candles. For a short, the broker triggers the stop at the ask, so earlier by the spread.', show: (what: string) => `Show ${what} in the chart`,
  count: (n: number, all: number) => `${number(n)} of ${number(all)} events. A click jumps to the place in the chart.`, loading: (n: number, all: number) => `${n} of ${all} symbols loaded`,
  missing: (n: number) => (n === 1 ? 'One symbol is missing.' : `${n} symbols are missing.`),
  alarm: 'Create alert', noAlarm: 'There is no alert for the chosen kinds.', added: (what: string, symbol: string, tf: string) => `Alert created: ${what}, ${symbol} ${tf}`, full: 'No room for more alerts.',
})
