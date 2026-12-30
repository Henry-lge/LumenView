import { locale, pick } from '../lang'
import { unitName } from './words'
import type { Absorbed, Caveat, Correlations, DayRanges, Exposure, ExpectedMove, Lag, LeadLag, Pulse, PulseWindow, Regime, Smt, SmtDivergence, Strengths, SweepEvent } from './studies'

// What the cards with studies say.

export const num = (v: number, digits = 1, least = 0) => v.toLocaleString(locale, { maximumFractionDigits: digits, minimumFractionDigits: least }).replace('-', '−')
export const signed = (v: number, digits = 1, least = 0) => (v > 0 ? '+' : '') + num(v, digits, least)

export const s = pick({
  reasons: {
    tickVolume: 'Volumen zählt Preisänderungen, nicht gehandelte Lots.', spreadOverRange: 'Das Volumen ist gleichmäßig über jede Kerze verteilt.',
    tickRule: 'Käufer und Verkäufer sind aus der Richtung des Preises geschätzt.', candleRule: 'Vor der Aufzeichnung ist es aus dem Schlusskurs der Kerzen geschätzt.',
    recordedOnly: 'Es zählt nur, was LumenView selbst mitgeschrieben hat.', gaps: 'In der Aufzeichnung fehlt etwas.', clockShift: 'Ältere Sessions können um eine Stunde versetzt sein.',
    estimate: 'Geschätzt aus der Vergangenheit.', fewSamples: 'Es sind wenige Fälle, verlass dich nicht darauf.', bidOnly: 'Aus Bid-Kursen, ohne Spread.', coarseEdges: 'Anfang und Ende eines Trades sind nur kerzengenau.',
    noFloatingLoss: 'Es zählen nur geschlossene Ergebnisse. Das echte Risiko ist eher höher.', fromName: 'Die Währungen sind aus dem Namen des Symbols gelesen.',
  } as Record<Caveat, string>,
  near: 'Näherung', fromBid: 'Aus Bid-Kursen', estimate: 'Schätzung', few: 'Zu wenig Daten', unavailable: 'Nicht verfügbar', stale: 'Veraltet', collecting: 'Sammelt',
  staleSince: (time: string) => `Stand ${time}. LumenView verbindet sich neu.`,
  noAnswer: 'Zurzeit keine Antwort. Ein neuer Versuch läuft.', offline: 'Keine Verbindung zum Konto.', noSymbol: 'Dieses Symbol gibt es bei deinem Broker nicht.',
  fewCandles: 'Der Broker liefert dafür zu wenig Kerzen.', recording: 'Die Aufzeichnung hat gerade begonnen. Die ersten Werte kommen in wenigen Minuten.',
  noPartner: 'Dafür braucht es ein zweites Symbol.', against: 'Vergleichen mit',
  missing: (names: string) => `Es fehlt: ${names}.`,

  candles: (tf: string, n: number) => `${tf}, ${num(n, 0)} Kerzen`, hours: (n: number) => `${n} Stunden`, sameWay: 'gleiche Richtung', otherWay: 'Gegenrichtung',
  flipped: (name: string) => `${name}, umgekehrt gezeichnet`, perLag: 'Zusammenhang je Versatz in Minuten', lead: 'Vorlauf', leadOf: (n: number, r: string) => `${n} ${n === 1 ? 'Minute' : 'Minuten'}, Stärke ${r}`,
  noLead: 'keiner erkennbar', higherHigh: 'höheres Hoch', lowerHigh: 'tieferes Hoch', higherLow: 'höheres Tief', lowerLow: 'tieferes Tief',
  bearishSign: (time: string) => `Bärisches Zeichen, ${time}`, bullishSign: (time: string) => `Bullisches Zeichen, ${time}`,

  dayRanges: (n: number) => `Tagesrange, letzte ${n} Tage`, middle: (v: string) => `Mitte ${v}`, todayRange: (v: string) => `Heute ${v}`,
  asiaSweeps: 'Sweep der Asian Range nach Uhrzeit, in %', high: 'Hoch', low: 'Tief', calm: 'Ruhig', volatile: 'Hochvolatil', twoStates: 'Modell mit zwei Zuständen', threeStates: 'Modell mit drei Zuständen', since: 'Seit', before: (name: string) => `davor ${name}`, notDistinct: 'Der Unterschied zum Zufall ist hier nicht belegt.',
  inChart: 'Im Chart zeigen', phases: { trend: 'Trend', range: 'Range', highVolatility: 'Hochvolatil' }, weekdays: ['Mo', 'Di', 'Mi', 'Do', 'Fr'], ofDays: (n: number) => `Aus den letzten ${n} Tagen`, perYear: (v: string) => `${v} im Jahr`, whatIsR: 'R ist dein Risiko bis zum ersten Stop. Trades ohne bekannten Stop fehlen.',
  hurst: 'Hurst-Exponent', variance: 'Varianz-Ratio', ratherTrend: 'eher Trend', ratherRange: 'eher Range', chance: 'wie Zufall', in68: 'in 68 % der Fälle', in90: 'in 90 % der Fälle',
  until: (time: string) => `Bis ${time}`, range: (a: string, b: string) => `${a} bis ${b}`, now: 'jetzt', median: 'Mitte', tenth: 'höchste und niedrigste 10 %', daysShort: (n: number) => `${n} T`,
  yearly: (a: string, b: string) => `${a} % / ${b} % im Jahr`, today: 'heute', usualThen: 'üblich um diese Zeit',

  source: 'Welche Trades', sources: { broker: 'Echte Trades', paper: 'Papierkonto', replay: 'Replay' },
  withRules: 'Rechnet mit deinen Kontoregeln.', reached: 'Ziel erreicht', brokenBefore: 'Vorher Grenze gerissen', stillOpen: 'Noch offen',
  dailyBroken: 'Tageslimit reißen', maxBroken: 'Max Drawdown reißen', inDays: (n: number) => `in ${n} Handelstagen`, notSet: 'nicht gesetzt', rules: 'Regeln', days: (n: number) => `${n} Tage`,
  tradesPerDay: (n: number, day: string) => `${num(n, 0)} Trades, ${day} am Tag`, simNote: 'Näherung aus vergangenen Trades. Das echte Risiko ist eher höher.', fan: 'Kontostand am Ende: Mitte, die Hälfte und 90 % der Läufe',
  ofTrades: (n: number) => `${n} von 30 Trades.`, ofStops: (n: number) => `${n} von 30 Trades mit bekanntem Stop.`,
  inR: (risk: string) => `Jeder Trade riskiert ${risk} % und zählt in R, nur aus den Kursen, ohne Kommission und Swap.`, loadsSymbols: (n: number) => `Lädt Kerzen für ${n} Symbole …`,
  needTrades: 'Braucht mindestens 30 abgeschlossene Trades an mehreren Tagen.', stillTrades: (n: number) => `Noch ${n} ${n === 1 ? 'Trade' : 'Trades'} bis zum ersten Ergebnis.`,
  winners: 'Gewinner', losers: 'Verlierer', axes: 'Quer: größtes Minus im Trade. Hoch: größter Gewinn im Trade.', ofWinners: '90 % der Gewinner', neverBelow: (v: string) => `nie tiefer als −${v}`,
  noTrades: 'Noch keine abgeschlossenen Trades.', noPositions: 'Keine offenen Positionen.', brokerAccount: 'Brokerkonto', stopRisk: 'Verlust, wenn alle Stops greifen',
  notComputable: (names: string) => `${names} nicht berechenbar: Der Broker nennt keine Währung.`, noStop: (names: string) => `Ohne Stop oder mit unbekanntem Stop: ${names}.`,

  gauges: { pressure: 'Kaufdruck', deviation: 'Abweichung', speed: 'Tempo', sweeps: 'Sweeps', absorption: 'Absorption', book: 'Orderbuch' }, perQuarter: (n: number) => `${n} je 15 min`, high2: 'erhöht', low2: 'niedrig',
  paperWorks: 'Mit dem Papierkonto geht es schon jetzt.', takePaper: 'Papierkonto nehmen', absent: 'fehlt',
  orange: 'Orange heißt: über deiner Schwelle', ofMinutes: (n: number) => (n === 1 ? 'Letzte Minute' : `Letzte ${n} Minuten`), tempo: 'Tick-Tempo', perSecond: (v: string) => `${v} je s`, timesNormal: (v: string) => `${v}× normal`,
  spreadSince: (time: string) => `Spread seit ${time}`, most: (v: string) => `max. ${v}`, noSpots: 'Zurzeit nichts Auffälliges.',
}, {
  reasons: {
    tickVolume: 'Volume counts price changes, not traded lots.', spreadOverRange: 'The volume is spread evenly over each candle.',
    tickRule: 'Buyers and sellers are guessed from the direction of the price.', candleRule: 'Before the recording it is guessed from the close of the candles.',
    recordedOnly: 'Only what LumenView recorded itself counts.', gaps: 'Some of the recording is missing.', clockShift: 'Older sessions can be off by an hour.',
    estimate: 'Estimated from the past.', fewSamples: 'There are few cases, do not rely on it.', bidOnly: 'From bid prices, without the spread.', coarseEdges: 'Begin and end of a trade are only as exact as a candle.',
    noFloatingLoss: 'Only closed results count. The real risk is rather higher.', fromName: 'The currencies are read from the name of the symbol.',
  } as Record<Caveat, string>,
  near: 'Approximation', fromBid: 'From bid prices', estimate: 'Estimate', few: 'Too little data', unavailable: 'Not available', stale: 'Outdated', collecting: 'Collecting',
  staleSince: (time: string) => `As of ${time}. LumenView is reconnecting.`,
  noAnswer: 'No answer right now. Trying again.', offline: 'No connection to the account.', noSymbol: 'Your broker does not have this symbol.',
  fewCandles: 'The broker has too few candles for this.', recording: 'The recording has just begun. The first values come within a few minutes.',
  noPartner: 'This needs a second symbol.', against: 'Compare with',
  missing: (names: string) => `Missing: ${names}.`,

  candles: (tf: string, n: number) => `${tf}, ${num(n, 0)} candles`, hours: (n: number) => `${n} hours`, sameWay: 'same direction', otherWay: 'opposite',
  flipped: (name: string) => `${name}, drawn upside down`, perLag: 'Connection by shift in minutes', lead: 'Lead', leadOf: (n: number, r: string) => `${n} ${n === 1 ? 'minute' : 'minutes'}, strength ${r}`,
  noLead: 'none to be seen', higherHigh: 'higher high', lowerHigh: 'lower high', higherLow: 'higher low', lowerLow: 'lower low',
  bearishSign: (time: string) => `Bearish sign, ${time}`, bullishSign: (time: string) => `Bullish sign, ${time}`,

  dayRanges: (n: number) => `Daily range, last ${n} days`, middle: (v: string) => `Median ${v}`, todayRange: (v: string) => `Today ${v}`,
  asiaSweeps: 'Sweep of the Asian range by hour, in %', high: 'High', low: 'Low', calm: 'Calm', volatile: 'Volatile', twoStates: 'Model with two states', threeStates: 'Model with three states', since: 'Since', before: (name: string) => `${name} before`, notDistinct: 'It cannot be told apart from chance here.',
  inChart: 'Show in chart', phases: { trend: 'Trend', range: 'Range', highVolatility: 'Volatile' }, weekdays: ['Mon', 'Tue', 'Wed', 'Thu', 'Fri'], ofDays: (n: number) => `From the last ${n} days`, perYear: (v: string) => `${v} per year`, whatIsR: 'R is your risk up to the first stop. Trades without a known stop are left out.',
  hurst: 'Hurst exponent', variance: 'Variance ratio', ratherTrend: 'rather trend', ratherRange: 'rather range', chance: 'like chance', in68: 'in 68% of cases', in90: 'in 90% of cases',
  until: (time: string) => `Until ${time}`, range: (a: string, b: string) => `${a} to ${b}`, now: 'now', median: 'median', tenth: 'highest and lowest 10%', daysShort: (n: number) => `${n} d`,
  yearly: (a: string, b: string) => `${a}% / ${b}% a year`, today: 'today', usualThen: 'usual at this time',

  source: 'Which trades', sources: { broker: 'Real trades', paper: 'Paper account', replay: 'Replay' },
  withRules: 'Counts with your account rules.', reached: 'Target reached', brokenBefore: 'Limit broken before', stillOpen: 'Still open',
  dailyBroken: 'Break the daily limit', maxBroken: 'Break the max drawdown', inDays: (n: number) => `in ${n} trading days`, notSet: 'not set', rules: 'Rules', days: (n: number) => `${n} days`,
  tradesPerDay: (n: number, day: string) => `${num(n, 0)} trades, ${day} a day`, simNote: 'An approximation from past trades. The real risk is rather higher.', fan: 'Balance at the end: median, half and 90% of the runs',
  ofTrades: (n: number) => `${n} of 30 trades.`, ofStops: (n: number) => `${n} of 30 trades with a known stop.`,
  inR: (risk: string) => `Every trade risks ${risk}% and counts in R, only from the prices, without commission and swap.`, loadsSymbols: (n: number) => `Loading candles of ${n} symbols …`,
  needTrades: 'Needs at least 30 closed trades on several days.', stillTrades: (n: number) => `${n} more ${n === 1 ? 'trade' : 'trades'} until the first result.`,
  winners: 'Winners', losers: 'Losers', axes: 'Across: largest loss during the trade. Up: largest gain during the trade.', ofWinners: '90% of the winners', neverBelow: (v: string) => `never below −${v}`,
  noTrades: 'No closed trades yet.', noPositions: 'No open positions.', brokerAccount: 'Broker account', stopRisk: 'Loss if every stop is hit',
  notComputable: (names: string) => `${names} cannot be computed: the broker tells no currency.`, noStop: (names: string) => `Without a stop, or with an unknown one: ${names}.`,

  gauges: { pressure: 'Buying', deviation: 'Deviation', speed: 'Speed', sweeps: 'Sweeps', absorption: 'Absorption', book: 'Order book' }, perQuarter: (n: number) => `${n} per 15 min`, high2: 'raised', low2: 'low',
  paperWorks: 'With the paper account it works already.', takePaper: 'Use the paper account', absent: 'missing',
  orange: 'Orange means: above your level', ofMinutes: (n: number) => (n === 1 ? 'Last minute' : `Last ${n} minutes`), tempo: 'Tick speed', perSecond: (v: string) => `${v} per s`, timesNormal: (v: string) => `${v}× normal`,
  spreadSince: (time: string) => `Spread since ${time}`, most: (v: string) => `max. ${v}`, noSpots: 'Nothing unusual right now.',
})

export const strong = 0.6

/** The shift by which one goes ahead. That is never 0, even if they move together most of all. Without a leader the strongest. */
export function leadingLag({ lags, leader, by }: Pick<LeadLag, 'lags' | 'leader' | 'by'>): Lag | undefined {
  if (leader !== 'none') return lags.find((l) => l.lag === (leader === 'a' ? by : -by))
  return lags.reduce<Lag | undefined>((m, l) => (m && Math.abs(m.correlation) >= Math.abs(l.correlation) ? m : l), undefined)
}

export const tell = {
  strength({ currencies: c }: Strengths): string {
    const [first, last] = [c[0], c.at(-1)]
    if (!first || !last || first === last) return s.fewCandles
    return pick(`${first.currency} am stärksten, ${last.currency} am schwächsten.`, `${first.currency} is the strongest, ${last.currency} the weakest.`)
  },

  /** The closest partner of the first symbol. */
  correlation({ symbols, now }: Correlations): string {
    const best = symbols.map((name, i) => ({ name, r: i ? (now[0]?.[i] ?? 0) : 0 })).sort((a, b) => Math.abs(b.r) - Math.abs(a.r))[0]
    if (!best || Math.abs(best.r) < strong) return pick(`${symbols[0]} läuft gerade für sich.`, `${symbols[0]} is on its own right now.`)
    const close = Math.abs(best.r) >= 0.85
    if (best.r < 0) return pick(`${symbols[0]} läuft ${close ? 'fast ' : 'oft '}gegen ${best.name}.`, `${symbols[0]} moves ${close ? 'almost ' : 'often '}against ${best.name}.`)
    return pick(`${symbols[0]} läuft ${close ? 'fast ' : 'oft '}wie ${best.name}.`, `${symbols[0]} moves ${close ? 'almost ' : 'often '}like ${best.name}.`)
  },

  leadLag({ a, b, leader, by }: LeadLag): string {
    if (leader === 'none') return pick('Keines läuft dem anderen voraus.', 'Neither moves ahead of the other.')
    const [first, second] = leader === 'a' ? [a, b] : [b, a]
    return pick(`${first} läuft ${second} ${by} ${by === 1 ? 'Minute' : 'Minuten'} voraus.`, `${first} is ${by} ${by === 1 ? 'minute' : 'minutes'} ahead of ${second}.`)
  },

  smt({ a, b, weak, divergences: [d] }: Smt): string {
    if (weak) return pick(`${b} hängt gerade zu wenig mit ${a} zusammen.`, `${b} is too loosely connected to ${a} right now.`)
    if (!d) return pick(`${b} bestätigt die Hochs und Tiefs.`, `${b} confirms the highs and lows.`)
    const name = d.aBeyond ? b : a
    return d.direction === 'down' ? pick(`${name} bestätigt das Hoch nicht.`, `${name} does not confirm the high.`) : pick(`${name} bestätigt das Tief nicht.`, `${name} does not confirm the low.`)
  },

  /** Where today is among the days before, in one sentence and beside its number. */
  dayRange({ range: r }: DayRanges, today: number | null): [says: string, beside: string] {
    if (today === null) return [pick('So weit läuft ein Tag üblicherweise.', 'This is how far a day usually goes.'), '']
    if (today < r.low) return [pick('Die Range ist heute noch klein.', 'The range is still small today.'), pick('an fast allen Tagen mehr', 'more on almost all days')]
    if (today < r.quarter) return [pick('Die Range ist heute noch klein.', 'The range is still small today.'), pick('an den meisten Tagen mehr', 'more on most days')]
    if (today < r.median) return [pick('Der Tag hat noch Platz bis zur üblichen Range.', 'The day still has room to its usual range.'), pick('meist mehr', 'usually more')]
    if (today < r.threeQuarters) return [pick('Die übliche Range ist erreicht.', 'The usual range is reached.'), pick('meist weniger', 'usually less')]
    if (today < r.high) return [pick('Die Range ist heute groß.', 'The range is large today.'), pick('an den meisten Tagen weniger', 'less on most days')]
    return [pick('Die Range ist heute ungewöhnlich groß.', 'The range is unusually large today.'), pick('an fast allen Tagen weniger', 'less on almost all days')]
  },

  /** With the phase, and since when, if the candles really speak for it. */
  regime({ regime, phases }: Regime, now: number): string {
    if (!phases?.distinct || phases.now === 'unclear') return this.regimeOf(regime)
    const hours = (now - phases.since) / 3_600_000
    const name = s.phases[phases.now]
    if (hours < 1) return pick(`${name}, seit weniger als einer Stunde.`, `${name}, for less than an hour.`)
    const [n, one, many] = hours < 48 ? [Math.round(hours), pick('einer Stunde', 'an hour'), pick('Stunden', 'hours')] : [Math.round(hours / 24), '', pick('Tagen', 'days')]
    return pick(`${name}, seit etwa ${n === 1 ? one : `${n} ${many}`}.`, `${name}, for about ${n === 1 ? one : `${n} ${many}`}.`)
  },

  regimeOf: (regime: Regime['regime']): string => ({
    trend: pick('Trend, Bewegungen setzen sich eher fort.', 'Trend, moves tend to go on.'), range: pick('Range, Bewegungen kehren eher um.', 'Range, moves tend to turn back.'),
    highVolatility: pick('Hochvolatil, die Kerzen sind größer als sonst.', 'Volatile, the candles are larger than usual.'), unclear: pick('Kein klares Regime.', 'No clear regime.'),
  })[regime],

  expected: ({ usual }: ExpectedMove, unit: 'pips' | 'points') => pick(`Bis zum Schluss etwa ${num(usual)} ${unitName(unit, usual)}.`, `About ${num(usual)} ${unitName(unit, usual)} until the close.`),

  cone(rank: number): string {
    if (rank >= 90) return pick('Kurzfristig viel höher als üblich.', 'Much higher than usual in the short term.')
    if (rank >= 65) return pick('Kurzfristig etwas höher als üblich.', 'A little higher than usual in the short term.')
    if (rank > 35) return pick('Kurzfristig so hoch wie üblich.', 'As high as usual in the short term.')
    return rank > 10 ? pick('Kurzfristig etwas ruhiger als üblich.', 'A little calmer than usual in the short term.') : pick('Kurzfristig viel ruhiger als üblich.', 'Much calmer than usual in the short term.')
  },

  risk(share: number | null, what: 'daily' | 'max'): string {
    if (share === null) return pick('Trag deine Limits ein, um ihr Risiko zu sehen.', 'Enter your limits to see their risk.')
    const text = num(share, share < 10 ? 1 : 0)
    return what === 'daily' ? pick(`${text} % Risiko, das Tageslimit zu reißen.`, `${text}% risk of breaking the daily limit.`) : pick(`${text} % Risiko, den Max Drawdown zu reißen.`, `${text}% risk of breaking the max drawdown.`)
  },

  stop: (far: number | null, unit: 'pips' | 'points' | 'R') => (far === null ? pick('Noch zu wenige Gewinner für eine Aussage.', 'Too few winners to say anything yet.')
    : ((at: string) => pick(`Ein Stop bei ${at} hätte fast gereicht.`, `A stop at ${at} would almost have been enough.`))(unit === 'R' ? `${num(far, 2, 2)} R` : `${num(far)} ${unitName(unit, far)}`)),

  exposure({ currencies, assets, basis: { count } }: Exposure): string {
    const trades = count === 1 ? pick('Ein Trade', 'One trade') : pick(`${count} Trades`, `${count} trades`)
    const [first] = [...currencies.map((c) => ({ name: c.currency, net: c.net })), ...assets.map((x) => ({ name: x.symbol, net: x.net }))].sort((a, b) => Math.abs(b.net) - Math.abs(a.net))
    if (!first) return `${trades}.`
    return first.net >= 0 ? pick(`${trades}, vor allem auf ${first.name}.`, `${trades}, mostly on ${first.name}.`) : pick(`${trades}, vor allem gegen ${first.name}.`, `${trades}, mostly against ${first.name}.`)
  },

  pulse({ pressure }: PulseWindow): string {
    if (Math.abs(pressure) < 10) return pick('Ruhig, Käufer und Verkäufer gleichauf.', 'Calm, buyers and sellers are even.')
    const strongly = Math.abs(pressure) >= 40
    if (pressure > 0) return strongly ? pick('Käufer drücken deutlich.', 'Buyers push hard.') : pick('Leicht mehr Käufer.', 'Slightly more buyers.')
    return strongly ? pick('Verkäufer drücken deutlich.', 'Sellers push hard.') : pick('Leicht mehr Verkäufer.', 'Slightly more sellers.')
  },

  absorbed: ({ direction }: Absorbed) => (direction === 'up' ? pick('Absorption, Käufer halten', 'Absorption, buyers hold') : direction === 'down' ? pick('Absorption, Verkäufer halten', 'Absorption, sellers hold') : 'Absorption'),
  swept: (e: SweepEvent, level: string) => (e.direction === 'down' ? pick(`Sweep über ${level}`, `Sweep above ${level}`) : pick(`Sweep unter ${level}`, `Sweep below ${level}`)),
  spots: (n: number, newest: string) => pick(`${n} zuletzt, die neueste um ${newest}.`, `${n} lately, the newest at ${newest}.`),
}

/** The window that the gauges show: five minutes, or the longest there is. */
export const mainWindow = ({ windows }: Pulse): PulseWindow | undefined => windows.find((x) => x.minutes === 5) ?? windows.at(-1)

/** What each symbol did at the two swings. */
export function swingsOf(d: SmtDivergence, side: 'a' | 'b', inverse: boolean): string {
  const up = d[side][1] > d[side][0]
  // If they run against each other, the highs of one are compared with the lows of the other.
  const highs = (d.direction === 'down') !== (side === 'b' && inverse)
  return highs ? (up ? s.higherHigh : s.lowerHigh) : up ? s.higherLow : s.lowerLow
}
