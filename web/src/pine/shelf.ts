import type { AnalysisStore } from '../analysis'
import { isBook, isPublished, ownLibrary, ownOf } from '../analysis/own'
import { type CardId, cardIds } from '../analysis/views'
import { cardWords } from '../analysis/words'
import { pick } from '../lang'
import { isStrategy, library, type Script } from './library'
import type { PineStore } from './store'

// How the library sorts what can be put on a chart, and what it says about each.

export const categories = ['structure', 'flow', 'trend', 'volatility', 'momentum', 'markets'] as const
export type Category = (typeof categories)[number]

const sorted: Record<Category, string[]> = {
  structure: ['lumen:structure', 'lumen:levels', 'lumen:sessions', 'lumen:orderBlocks', 'lumen:gaps', 'lumen:ote', 'lumen:barriers'],
  flow: ['lumen:profile', 'lumen:vwap', 'lumen:anchored', 'builtin:vwap', 'lumen:volume', 'lumen:delta', 'lumen:dots', 'lumen:absorption', 'lumen:sweeps', 'lumen:divergences', 'lumen:heatmap', 'lumen:tracker', 'lumen:imbalance'],
  trend: ['lumen:ema', 'builtin:ema', 'builtin:sma', 'builtin:supertrend'],
  volatility: ['lumen:atrBands', 'builtin:bb', 'builtin:atr'],
  momentum: ['builtin:rsi', 'builtin:macd', 'builtin:stoch'],
  markets: ['lumen:us10y', 'lumen:cot'],
}

/** What stays locked until a source can send it. They have no program behind them yet. */
export const locked: readonly Script[] = pick(
  [['icebergs', 'Stops und Icebergs', 'Zeigt versteckte große Orders und ausgelöste Stops.'], ['tradermap', 'Tradermap', 'Zeigt, wie groß die einzelnen Orders auf jeder Preisstufe sind.']],
  [['icebergs', 'Stops and icebergs', 'Shows hidden large orders and stops that were triggered.'], ['tradermap', 'Tradermap', 'Shows how large the single orders on each price are.']],
).map(([id, name, hint]) => ({ id: `locked:${id}`, name: name!, hint: hint!, source: '' }))
export const isLocked = (id: string) => id.startsWith('locked:')

const all = [...ownLibrary, ...library]
export const strategies = library.filter((s) => isStrategy(s.source))
/** The entries of a category, in the order of the library. */
export const inCategory = (c: Category): Script[] => [...sorted[c].flatMap((id) => all.filter((s) => s.id === id)), ...(c === 'flow' ? locked : [])]
export const supplied = categories.flatMap(inCategory)

/** The cards of the page on the right, sorted for the library. */
export const groups = ['decision', 'orderflow', 'markets', 'statistics', 'account'] as const
export type Group = (typeof groups)[number]
const groupOf: Record<CardId, Group> = {
  setup: 'decision', bias: 'decision', liquidity: 'decision', depth: 'orderflow', walls: 'orderflow', pulse: 'orderflow', spots: 'orderflow', divergences: 'orderflow', execution: 'orderflow', volume: 'orderflow',
  rates: 'markets', sentiment: 'markets', cot: 'markets', strength: 'markets', correlation: 'markets', leadLag: 'markets', smt: 'markets', sessions: 'statistics', regime: 'statistics', expected: 'statistics', volatility: 'statistics', barrier: 'statistics', triggers: 'statistics',
  rules: 'account', rulesLog: 'account', rulesHistory: 'account', rulesDays: 'account', monteCarlo: 'account', excursions: 'account', exposure: 'account', equity: 'account', sources: 'account',
}
export const cardOf = (id: string): CardId | null => cardIds.find((c) => id === `card:${c}`) ?? null
export const tools: Script[] = cardIds.map((c) => ({ id: `card:${c}`, name: cardWords[c].name, hint: cardWords[c].hint, source: '' }))
export const inGroup = (g: Group): Script[] => tools.filter((s) => groupOf[cardOf(s.id)!] === g)
/** What a card is made of. */
export const madeOf = (card: CardId): 'ticks' | 'trades' | 'positions' | 'candles' | 'public' | 'provider' | 'book' =>
  (card === 'depth' || card === 'walls' ? 'book' : card === 'sentiment' ? 'provider' : ['rates', 'cot'].includes(card) ? 'public' : ['pulse', 'execution'].includes(card) ? 'ticks' : ['monteCarlo', 'excursions', 'equity', 'sources'].includes(card) ? 'trades' : card === 'exposure' || card.startsWith('rules') ? 'positions' : 'candles')

export function matching(scripts: Script[], query: string): Script[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  return scripts.filter((s) => words.every((word) => `${s.name} ${s.hint ?? ''}`.toLowerCase().includes(word)))
}

/** Puts a template on a chart. Older ones hold only scripts, those leave the program's own indicators alone. */
export function useOn(pine: PineStore, analysis: AnalysisStore, template: string, chart: string) {
  const own = pine.snapshot().templates.find((x) => x.id === template)?.own
  pine.applyTemplate(template, chart)
  if (own) analysis.set(chart, own)
}

export const about: Record<string, string> = pick({
  'lumen:structure': 'Zeigt Hochs und Tiefs mit HH, HL, LH und LL und wo der Preis die Struktur bricht.',
  'lumen:levels': 'Zeigt die Hochs und Tiefs, an denen oft Stops liegen, und ob sie schon geholt wurden.',
  'lumen:sessions': 'Zeigt Hoch und Tief der Sessions Asia, London und New York.',
  'lumen:orderBlocks': 'Zeigt die letzte Gegenkerze vor einer starken Bewegung als Zone, mit einer Stärke von 1 bis 10.',
  'lumen:gaps': 'Zeigt Lücken zwischen drei Kerzen, die der Preis noch nicht gefüllt hat, mit einer Stärke von 1 bis 10.',
  'lumen:ema': 'Zeichnet die Durchschnitte über 50 und 200 Kerzen, einzeln abschaltbar.',
  'lumen:vwap': 'Zeigt den Durchschnittspreis des Tages. Kerzen mit mehr Ticks zählen stärker.',
  'lumen:profile': 'Zeigt, auf welchem Preis am meisten gehandelt wurde, mit POC, VAH und VAL.',
  'lumen:atrBands': 'Zeigt, wie weit ein Tag nach oben und unten üblicherweise geht.',
  'lumen:volume': 'Zeigt unten im Chart, wie viele Kursänderungen jede Kerze hatte.',
  'lumen:anchored': 'Zeigt den Durchschnittspreis ab einem Swing oder dem Beginn einer Session, mit Bändern um eine und zwei Standardabweichungen.',
  'lumen:delta': 'Zählt, wie oft der Kurs heute stieg und wie oft er fiel. Gestrichelt ist aus M1-Kerzen geschätzt, der Rest aus Ticks gezählt.',
  'lumen:dots': 'Zeigt, wo viele Kursänderungen auf einmal kamen. Grün ging es nach oben, rot nach unten. Die Größe zählt Kursänderungen, nicht Lots. Beginnt mit der Aufzeichnung der Ticks.',
  'lumen:absorption': 'Rahmt Kerzen ein, in denen viel los war und der Preis trotzdem kaum lief.',
  'lumen:sweeps': 'Zeigt mit einem Pfeil, wo der Preis ein Hoch oder Tief kurz überschritt und zurückkam.',
  'lumen:ote': 'Zeigt, wie weit der Preis im Trend üblicherweise zurückläuft, bevor es weitergeht: 62 bis 79 % der letzten Bewegung.',
  'lumen:divergences': 'Verbindet zwei Hochs oder Tiefs, wenn der Preis weiter lief, Delta, Volumen oder RSI aber nicht. Erscheint erst, wenn das zweite feststeht. Ein Hinweis, kein Signal.',
  'lumen:barriers': 'Legt um jedes Setup einen Kasten mit Ziel, Stop und Zeitgrenze und zeigt, was zuerst erreicht wurde. Die Abstände stellst du in der Karte Triple-Barrier ein.',
  'lumen:heatmap': 'Zeigt hinter den Kerzen, wo im Orderbuch deines Brokers wie viel wartete. Hell ist viel, orange ist eine Wall. Beginnt, sobald jemand das Symbol ansieht, und reicht höchstens eine Stunde zurück. Am besten auf M1 oder M5.',
  'lumen:tracker': 'Zählt unter dem Chart, wie viel auf der Kauf- und der Verkaufseite im Orderbuch wartet, je Kerze im Durchschnitt. Auf Wunsch nur Preisstufen einer bestimmten Größe.',
  'lumen:imbalance': 'Zeigt unter dem Chart, welcher Anteil der wartenden Größe im Orderbuch auf der Kaufseite liegt. Bei 50 % sind beide Seiten gleich.',
  'lumen:us10y': 'Zeigt unter dem Chart die Rendite der US-Anleihe mit zehn Jahren, je Tag einen Wert.',
  'lumen:cot': 'Zeigt unter dem Chart, wie Spekulanten oder Absicherer an der Börse stehen, je Woche einen Wert.',
  'builtin:sma': 'Mittelt die letzten Kerzen, alle zählen gleich.',
  'builtin:ema': 'Mittelt die letzten Kerzen, neue zählen stärker. Länge und Quelle sind frei wählbar.',
  'builtin:bb': 'Zeichnet ein Band um den Durchschnitt, das mit der Schwankung breiter und enger wird.',
  'builtin:rsi': 'Vergleicht die Stärke der letzten Anstiege mit der der letzten Rückgänge.',
  'builtin:macd': 'Zeigt den Abstand zweier Durchschnitte und seine eigene Glättung.',
  'builtin:stoch': 'Zeigt, wo der Kurs in der Spanne der letzten Kerzen steht.',
  'builtin:atr': 'Zeigt, wie weit sich eine Kerze im Durchschnitt bewegt.',
  'builtin:supertrend': 'Folgt dem Trend mit Abstand und dreht, wenn der Kurs die Linie bricht.',
  'builtin:vwap': 'Zeigt den Durchschnittspreis des Tages als Pine-Skript, das du als Kopie anpassen kannst.',
  'builtin:cross': 'Kauft und verkauft, wenn sich zwei Durchschnitte kreuzen. Der Strategietester zeigt das Ergebnis.',
  'builtin:rsi-turn': 'Handelt gegen Übertreibungen im RSI, mit Stop und Ziel in ATR. Der Strategietester zeigt das Ergebnis.',
}, {
  'lumen:structure': 'Shows highs and lows as HH, HL, LH and LL and where the price breaks the structure.',
  'lumen:levels': 'Shows the highs and lows where stops often rest, and whether they were already taken.',
  'lumen:sessions': 'Shows the high and low of the Asia, London and New York sessions.',
  'lumen:orderBlocks': 'Shows the last opposite candle before a strong move as a zone, with a strength from 1 to 10.',
  'lumen:gaps': 'Shows gaps between three candles that the price has not filled yet, with a strength from 1 to 10.',
  'lumen:ema': 'Draws the averages of 50 and 200 candles, each can be turned off.',
  'lumen:vwap': 'Shows the average price of the day. Candles with more ticks count more.',
  'lumen:profile': 'Shows at which price most was traded, with POC, VAH and VAL.',
  'lumen:atrBands': 'Shows how far a day usually goes up and down.',
  'lumen:volume': 'Shows at the bottom of the chart how many price changes each candle had.',
  'lumen:anchored': 'Shows the average price since a swing or the start of a session, with bands of one and two standard deviations.',
  'lumen:delta': 'Counts how often the price rose and fell today. Dashed is estimated from M1 candles, the rest is counted from ticks.',
  'lumen:dots': 'Shows where many price changes came at once. Green went up, red went down. The size counts price changes, not lots. Begins with the recording of the ticks.',
  'lumen:absorption': 'Frames candles with a lot of activity in which the price hardly moved.',
  'lumen:sweeps': 'Shows with an arrow where the price briefly went beyond a high or low and came back.',
  'lumen:ote': 'Shows how far the price usually pulls back in a trend before it goes on: 62 to 79% of the last move.',
  'lumen:divergences': 'Connects two highs or lows if the price went further but delta, volume or RSI did not. Appears only once the second one is certain. A hint, not a signal.',
  'lumen:barriers': 'Puts a box with target, stop and time limit around each setup and shows what was reached first. Set the distances in the card Triple barrier.',
  'lumen:heatmap': 'Shows behind the candles how much waited where in the order book of your broker. Bright is much, orange is a wall. Begins once someone looks at the symbol and goes back one hour at most. Best on M1 or M5.',
  'lumen:tracker': 'Counts below the chart how much waits on the buy side and on the sell side of the order book, as an average per candle. Only prices of a certain size, if you like.',
  'lumen:imbalance': 'Shows below the chart which share of the waiting size in the order book is on the buy side. At 50% both sides are even.',
  'lumen:us10y': 'Shows the yield of the ten-year US bond below the chart, one figure per day.',
  'lumen:cot': 'Shows below the chart how speculators or hedgers stand at the exchange, one figure per week.',
  'builtin:sma': 'Averages the last candles, all count the same.',
  'builtin:ema': 'Averages the last candles, new ones count more. Length and source are up to you.',
  'builtin:bb': 'Draws a band around the average that widens and narrows with the movement.',
  'builtin:rsi': 'Compares the strength of the last rises with that of the last falls.',
  'builtin:macd': 'Shows the distance of two averages and its own smoothing.',
  'builtin:stoch': 'Shows where the price is in the range of the last candles.',
  'builtin:atr': 'Shows how far a candle moves on average.',
  'builtin:supertrend': 'Follows the trend at a distance and turns when the price breaks the line.',
  'builtin:vwap': 'Shows the average price of the day as a Pine script that you can change as a copy.',
  'builtin:cross': 'Buys and sells when two averages cross. The strategy tester shows the result.',
  'builtin:rsi-turn': 'Trades against extremes of the RSI, with stop and target in ATR. The strategy tester shows the result.',
})

/** Whether it only comes near to what it is named after, because the broker counts ticks. */
export const isNear = (id: string) => ['lumen:profile', 'lumen:vwap', 'lumen:anchored', 'builtin:vwap', 'lumen:delta', 'lumen:dots', 'lumen:absorption'].includes(id)
/** Whether it shows what an authority publishes, and nothing of the broker. */
export const isPublic = (id: string) => { const own = ownOf(id); return own !== null && isPublished(own) }
/** Whether it shows the order book of the broker. */
export const isDepth = (id: string) => { const own = ownOf(id); return own !== null && isBook(own) }
export const needsOf = (id: string): 'candles' | 'volume' | 'sides' | 'orders' | 'public' | 'book' => (isLocked(id) ? 'orders' : isDepth(id) ? 'book' : isPublic(id) ? 'public' : ['lumen:delta', 'lumen:dots'].includes(id) ? 'sides' : countsTicks(id) ? 'volume' : 'candles')

/** Whether it counts ticks, which are no volume of an exchange. */
export const countsTicks = (id: string) => ['lumen:profile', 'lumen:vwap', 'lumen:anchored', 'lumen:volume', 'builtin:vwap'].includes(id)
/** The replay only has the candles. */
export const notInReplay = (id: string) => ownOf(id) !== null && id !== 'lumen:volume' && !isPublic(id)

export const shelfWords = pick({
  title: 'Bibliothek', find: 'Indikator suchen', findTool: 'Werkzeug suchen', inView: 'In dieser Ansicht', inNamed: (view: string) => `In „${view}“`, toView: (view: string) => `Zu „${view}“ hinzufügen`, offView: (view: string) => `Aus „${view}“ entfernen`,
  groups: { decision: 'Entscheidung', orderflow: 'Orderflow', markets: 'Märkte', statistics: 'Statistik', account: 'Konto' } as Record<Group, string>,
  made: { ticks: 'Aus den Ticks deines Brokers', book: 'Aus dem Orderbuch deines Brokers', trades: 'Aus deinen geschlossenen Trades', positions: 'Aus deinem Konto', candles: 'Aus den Kerzen deines Brokers', public: 'Aus öffentlichen Daten: US-Finanzministerium und CFTC', provider: 'Aus deinem Konto bei Capital.com' }, lazy: 'Lädt erst, wenn die Karte sichtbar ist', emptyView: 'Diese Ansicht hat noch keine Werkzeuge.', kinds: 'Bereich', categories: 'Kategorien', list: 'Treffer',
  tabs: { indicators: 'Indikatoren', tools: 'Analyse-Werkzeuge', strategies: 'Strategien', own: 'Eigene Skripte' },
  names: { structure: 'Struktur und Level', flow: 'Volumen und Orderflow', trend: 'Trend', volatility: 'Volatilität', momentum: 'Momentum', markets: 'Märkte' } as Record<Category, string>,
  needs: { public: 'Braucht: öffentliche Daten', candles: 'Braucht: Kerzen', volume: 'Braucht: Volumen', sides: 'Braucht: Käufer und Verkäufer', orders: 'Braucht: Einzelorders', book: 'Braucht: Orderbuch, mehrere Stufen' }, near: 'Näherung', noSource: 'Keine Quelle',
  sources: (symbol: string) => `Deine Quellen für ${symbol}`, broker: 'Dein Broker', brokerHas: 'Kurse, Ticks', exchange: 'Börse', notConnected: 'nicht verbunden',
  whyOrders: 'Dafür muss die Quelle jede Order einzeln senden. Das machen nur Börsen, zum Beispiel für Futures.', unlocks: 'Schaltet sich von selbst frei',
  favorites: 'Favoriten', all: 'Alle',
  noFavorites: 'Noch keine Favoriten. Wähle einen Eintrag und klicke rechts auf den Stern.',
  toChart: 'In den Chart', off: 'Aus dem Chart entfernen',
  star: (name: string) => `${name} zu den Favoriten`, unstar: (name: string) => `${name} aus den Favoriten entfernen`,
  fromCandles: 'Aus den Kerzen deines Brokers', profile: 'Tick Volume der Kerzen, auf ihre Preise verteilt',
  ticks: 'Tick Volume, kein Börsenvolumen', noReplay: 'Nicht im Replay', script: 'Pine-Skript, als Kopie bearbeitbar', ownScript: 'Dein eigenes Pine-Skript', toSources: 'Quellen ansehen', notAi: 'Nur für dich, die KI bekommt es nicht', ai: 'Für die KI lesbar',
}, {
  title: 'Library', find: 'Search indicators', findTool: 'Search tools', inView: 'In this view', inNamed: (view: string) => `In “${view}”`, toView: (view: string) => `Add to “${view}”`, offView: (view: string) => `Remove from “${view}”`,
  groups: { decision: 'Decision', orderflow: 'Order flow', markets: 'Markets', statistics: 'Statistics', account: 'Account' } as Record<Group, string>,
  made: { ticks: 'From the ticks of your broker', book: 'From the order book of your broker', trades: 'From your closed trades', positions: 'From your account', candles: 'From the candles of your broker', public: 'From public data: US Treasury and CFTC', provider: 'From your account at Capital.com' }, lazy: 'Only loads while the card is visible', emptyView: 'This view has no tools yet.', kinds: 'Section', categories: 'Categories', list: 'Results',
  tabs: { indicators: 'Indicators', tools: 'Analysis tools', strategies: 'Strategies', own: 'Your scripts' },
  names: { structure: 'Structure and levels', flow: 'Volume and order flow', trend: 'Trend', volatility: 'Volatility', momentum: 'Momentum', markets: 'Markets' } as Record<Category, string>,
  needs: { public: 'Needs: public data', candles: 'Needs: candles', volume: 'Needs: volume', sides: 'Needs: buyers and sellers', orders: 'Needs: single orders', book: 'Needs: order book, several steps' }, near: 'Approximation', noSource: 'No source',
  sources: (symbol: string) => `Your sources for ${symbol}`, broker: 'Your broker', brokerHas: 'Prices, ticks', exchange: 'Exchange', notConnected: 'not connected',
  whyOrders: 'For this the source has to send every single order. Only exchanges do that, for example for futures.', unlocks: 'Unlocks by itself',
  favorites: 'Favourites', all: 'All',
  noFavorites: 'No favourites yet. Choose an entry and click the star on the right.',
  toChart: 'Add to chart', off: 'Remove from chart',
  star: (name: string) => `Add ${name} to the favourites`, unstar: (name: string) => `Remove ${name} from the favourites`,
  fromCandles: 'From the candles of your broker', profile: 'Tick volume of the candles, spread over their prices',
  ticks: 'Tick volume, not exchange volume', noReplay: 'Not in the replay', script: 'Pine script, can be edited as a copy', ownScript: 'Your own Pine script', toSources: 'See the sources', notAi: 'Only for you, the AI does not get it', ai: 'Readable for the AI',
})
