// The indicators and strategies that come with LumenView. Written for it from the usual
// textbook formulas, so they are under the project's own licence.

import { lang } from '../lang'
import type { InputSpec } from './protocol'

export interface Script {
  id: string
  name: string
  source: string
  /** What it shows, only for supplied ones. */
  hint?: string
}

/** Whether a script has anything to report. */
export const reports = (source = '') => /\b(alert|alertcondition|strategy)\s*\(/.test(source)
export const isStrategy = (source: string) => /^\s*strategy\s*\(/m.test(source)

/** Every text of the scripts below in English. What stays the same is not listed. */
const english: Record<string, string> = {
  'Gleitender Durchschnitt': 'Moving average', 'Gleitender Durchschnitt, reagiert schneller': 'Moving average, reacts faster',
  'Bollinger-Bänder': 'Bollinger Bands', 'Schwankungsbreite um den Durchschnitt': 'Range of movement around the average',
  'Momentum, 0 bis 100': 'Momentum, 0 to 100', 'Momentum aus zwei Durchschnitten': 'Momentum from two averages',
  Stochastik: 'Stochastic', 'Lage des Kurses in seiner Spanne': 'Where the price is in its range', 'Durchschnittliche Schwankung': 'Average movement',
  'Trendfolge mit ATR, mit Alarm': 'Trend following with ATR, with alert', 'VWAP (mit Tick-Volumen)': 'VWAP (with tick volume)', 'Durchschnittspreis des Tages': 'Average price of the day',
  'Kreuzung zweier Durchschnitte': 'Cross of two averages', 'Dreht die Position, wenn sich die Linien kreuzen': 'Turns the position when the lines cross', Kreuzung: 'Cross',
  'RSI-Umkehr': 'RSI reversal', 'Mit Stop und Ziel in ATR': 'With stop and target in ATR', 'Mein Indikator': 'My indicator',
  'Länge': 'Length', Quelle: 'Source', Abweichung: 'Deviation', Mitte: 'Middle', Oben: 'Upper', Unten: 'Lower', 'Überkauft': 'Overbought', 'Überverkauft': 'Oversold',
  Schnell: 'Fast', Langsam: 'Slow', Histogramm: 'Histogram', 'Glättung K': 'Smoothing K', 'Glättung D': 'Smoothing D', 'ATR-Länge': 'ATR length', Faktor: 'Factor',
  'Aufwärts': 'Up', 'Abwärts': 'Down', 'Dreht nach oben': 'Turns up', 'Dreht nach unten': 'Turns down',
  'Supertrend dreht nach oben: {{ticker}} bei {{close}}': 'Supertrend turns up: {{ticker}} at {{close}}',
  'Supertrend dreht nach unten: {{ticker}} bei {{close}}': 'Supertrend turns down: {{ticker}} at {{close}}',
  'RSI-Länge': 'RSI length', 'Kaufen, wenn der RSI darüber steigt': 'Buy when the RSI rises above', 'Verkaufen, wenn der RSI darunter fällt': 'Sell when the RSI falls below',
  'Stop in ATR': 'Stop in ATR', 'Ziel in ATR': 'Target in ATR', Ende: 'End', Linie: 'Line',
}
/** A text of the scripts below in English, whatever the language. */
export const inEnglish = (text: string) => english[text] ?? text
const said = (text: string) => (lang === 'en' ? english[text] ?? text : text)
// Settings are stored under a key that the engine makes from their title, so those stay as
// they are here and are only shown translated. The user's own copy can have all in English.
const translated = (source: string, all = false) =>
  source.replace(/(input\.\w+\([^"\n]*)?"([^"\n]*)"/g, (whole, input: string | undefined, text: string) => (input && !all ? whole : `${input ?? ''}"${said(text)}"`))

/** The source for a copy that belongs to the user. */
export const forCopy = (s: Script) => translated(s.source, true)
/** The settings as they are shown. */
export const withTitles = (id: string, inputs: InputSpec[]) => (suppliedName(id) === undefined ? inputs : inputs.map((i) => ({ ...i, title: said(i.title) })))

const script = (id: string, name: string, hint: string, source: string): Script =>
  ({ id: `builtin:${id}`, name: said(name), hint: said(hint), source: `//@version=6\n${translated(source.trim())}\n` })

export const library: Script[] = [
  script('sma', 'SMA', 'Gleitender Durchschnitt', `
indicator("SMA", overlay = true)
length = input.int(20, "Länge", minval = 1)
src = input.source(close, "Quelle")
plot(ta.sma(src, length), "SMA", color.blue, 2)`),
  script('ema', 'EMA', 'Gleitender Durchschnitt, reagiert schneller', `
indicator("EMA", overlay = true)
length = input.int(20, "Länge", minval = 1)
src = input.source(close, "Quelle")
plot(ta.ema(src, length), "EMA", color.orange, 2)`),
  script('bb', 'Bollinger-Bänder', 'Schwankungsbreite um den Durchschnitt', `
indicator("Bollinger-Bänder", "BB", overlay = true)
length = input.int(20, "Länge", minval = 1)
mult = input.float(2.0, "Abweichung", minval = 0.1, step = 0.1)
[middle, upper, lower] = ta.bb(close, length, mult)
plot(middle, "Mitte", color.orange)
top = plot(upper, "Oben", color.blue)
bottom = plot(lower, "Unten", color.blue)
fill(top, bottom, color.new(color.blue, 92), "Band")`),
  script('rsi', 'RSI', 'Momentum, 0 bis 100', `
indicator("RSI")
length = input.int(14, "Länge", minval = 1)
plot(ta.rsi(close, length), "RSI", color.purple)
upper = hline(70, "Überkauft")
lower = hline(30, "Überverkauft")
fill(upper, lower, color.new(color.purple, 92))`),
  script('macd', 'MACD', 'Momentum aus zwei Durchschnitten', `
indicator("MACD")
fast = input.int(12, "Schnell", minval = 1)
slow = input.int(26, "Langsam", minval = 1)
smooth = input.int(9, "Signal", minval = 1)
[line, signal, hist] = ta.macd(close, fast, slow, smooth)
plot(hist, "Histogramm", hist >= 0 ? color.teal : color.red, style = plot.style_columns)
plot(line, "MACD", color.blue)
plot(signal, "Signal", color.orange)`),
  script('stoch', 'Stochastik', 'Lage des Kurses in seiner Spanne', `
indicator("Stochastik", "Stoch")
length = input.int(14, "Länge", minval = 1)
smoothK = input.int(3, "Glättung K", minval = 1)
smoothD = input.int(3, "Glättung D", minval = 1)
k = ta.sma(ta.stoch(close, high, low, length), smoothK)
plot(k, "K", color.blue)
plot(ta.sma(k, smoothD), "D", color.orange)
hline(80, "Oben")
hline(20, "Unten")`),
  script('atr', 'ATR', 'Durchschnittliche Schwankung', `
indicator("ATR")
length = input.int(14, "Länge", minval = 1)
plot(ta.atr(length), "ATR", color.red)`),
  script('supertrend', 'Supertrend', 'Trendfolge mit ATR, mit Alarm', `
indicator("Supertrend", overlay = true)
length = input.int(10, "ATR-Länge", minval = 1)
factor = input.float(3.0, "Faktor", minval = 0.1, step = 0.1)
[line, direction] = ta.supertrend(factor, length)
ready = not na(ta.atr(length))
plot(ready and direction < 0 ? line : na, "Aufwärts", color.green, 2, plot.style_linebr)
plot(ready and direction > 0 ? line : na, "Abwärts", color.red, 2, plot.style_linebr)
turn = ta.change(direction)
plotshape(turn < 0, "Dreht nach oben", shape.triangleup, location.belowbar, color.green, size = size.small)
plotshape(turn > 0, "Dreht nach unten", shape.triangledown, location.abovebar, color.red, size = size.small)
alertcondition(turn < 0, "Dreht nach oben", "Supertrend dreht nach oben: {{ticker}} bei {{close}}")
alertcondition(turn > 0, "Dreht nach unten", "Supertrend dreht nach unten: {{ticker}} bei {{close}}")`),
  script('vwap', 'VWAP (mit Tick-Volumen)', 'Durchschnittspreis des Tages', `
indicator("VWAP", overlay = true)
plot(ta.vwap(hlc3), "VWAP", color.aqua, 2)`),
  script('cross', 'Kreuzung zweier Durchschnitte', 'Dreht die Position, wenn sich die Linien kreuzen', `
strategy("Kreuzung", overlay = true, initial_capital = 10000, default_qty_type = strategy.percent_of_equity, default_qty_value = 50)
fast = input.int(10, "Schnell", minval = 1)
slow = input.int(30, "Langsam", minval = 1)
a = ta.sma(close, fast)
b = ta.sma(close, slow)
if ta.crossover(a, b)
    strategy.entry("Long", strategy.long)
if ta.crossunder(a, b)
    strategy.entry("Short", strategy.short)
plot(a, "Schnell", color.orange)
plot(b, "Langsam", color.blue)`),
  script('rsi-turn', 'RSI-Umkehr', 'Mit Stop und Ziel in ATR', `
strategy("RSI-Umkehr", overlay = true, initial_capital = 10000, default_qty_type = strategy.percent_of_equity, default_qty_value = 50)
length = input.int(14, "RSI-Länge", minval = 1)
low_ = input.int(30, "Kaufen, wenn der RSI darüber steigt", minval = 1, maxval = 99)
high_ = input.int(70, "Verkaufen, wenn der RSI darunter fällt", minval = 1, maxval = 99)
stop = input.float(2.0, "Stop in ATR", minval = 0.1, step = 0.1)
target = input.float(3.0, "Ziel in ATR", minval = 0.1, step = 0.1)
rsi = ta.rsi(close, length)
atr = ta.atr(14)
var float risk = na
if ta.crossover(rsi, low_) and strategy.position_size == 0
    risk := atr
    strategy.entry("Long", strategy.long)
if ta.crossunder(rsi, high_) and strategy.position_size == 0
    risk := atr
    strategy.entry("Short", strategy.short)
price = strategy.position_avg_price
if strategy.position_size > 0
    strategy.exit("Ende", "Long", stop = price - stop * risk, limit = price + target * risk)
if strategy.position_size < 0
    strategy.exit("Ende", "Short", stop = price + stop * risk, limit = price - target * risk)`),
]

export const template = translated(`//@version=6
indicator("Mein Indikator", overlay = true)
length = input.int(20, "Länge", minval = 1)
plot(ta.sma(close, length), "Linie", color.yellow)
`, true)

/** The name of a supplied script. One that was kept can be in the other language. */
export const suppliedName = (id: string) => library.find((s) => s.id === id)?.name

const german = Object.fromEntries(Object.entries(english).map(([de, en]) => [en, de]))
/** The title that a line of a supplied script has now, if it was kept in the other language. */
export const titleNow = (id: string, title: string) =>
  suppliedName(id) === undefined ? title : lang === 'en' ? said(title) : german[title] ?? title
