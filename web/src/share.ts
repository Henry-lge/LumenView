import type { Bars } from './chart/api'
import type { CandleChart } from './chart/engine'
import { price } from './format'

const stamp = (time: number) => new Date(time).toISOString().slice(0, 16).replace('T', ' ')

/** What stands above a picture: symbol, timeframe and the newest candle. */
export function headOf({ market, bars }: CandleChart): string {
  const i = bars.length - 1
  const values = [bars.open(i), bars.high(i), bars.low(i), bars.close(i)].map((v) => price(v, market.digits))
  return `${market.symbol} · ${market.timeframe} · ${stamp(bars.time(i))} · O ${values[0]}  H ${values[1]}  T ${values[2]}  S ${values[3]}`
}

/** All loaded candles, with times on the server's clock. */
export function csvOf(bars: Bars): string {
  const rows = ['time,open,high,low,close,tick_volume']
  for (let i = 0; i < bars.length; i++) rows.push([stamp(bars.time(i)), bars.open(i), bars.high(i), bars.low(i), bars.close(i), bars.volume(i)].join(','))
  return rows.join('\n') + '\n'
}

/** Symbols can have characters that no file name may have. */
export const fileName = ({ market, bars }: Pick<CandleChart, 'market' | 'bars'>, ending: string) =>
  `${market.symbol.replace(/[^\w.-]/g, '_')}_${market.timeframe}_${stamp(bars.time(bars.length - 1)).replace(' ', '_').replace(':', '')}.${ending}`

export const pngOf = (canvas: HTMLCanvasElement | null) => new Promise<Blob>((done, failed) => {
  if (!canvas) return failed(new Error('nothing to draw'))
  canvas.toBlob((blob) => (blob ? done(blob) : failed(new Error('no picture'))), 'image/png')
})

export function save(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = name
  link.click()
  setTimeout(() => URL.revokeObjectURL(url), 60_000)
}
