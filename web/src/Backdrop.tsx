const count = 110
const [width, height] = [1600, 1000]

/** Invented candles, the same ones every time. */
function candles() {
  let seed = 7
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647
  const paths = { rising: '', falling: '' }
  let [close, trend] = [430, 0]
  for (let i = 0; i < count; i++) {
    const x = ((i + 0.5) * width) / count
    const open = close
    trend = trend * 0.9 + (random() - 0.5) * 24 + (430 - close) * 0.006
    close = open + trend + (random() - 0.5) * 34
    const [top, bottom] = [Math.min(open, close), Math.max(open, close) + 1]
    const volume = 15 + random() * 60
    paths[close <= open ? 'rising' : 'falling'] +=
      `M${x} ${top - random() * 28}V${bottom + random() * 28}M${x - 4.5} ${top}h9V${bottom}h-9zM${x - 4.5} ${height}v${-volume}h9v${volume}z`
  }
  return paths
}

const paths = candles()

/** Only decoration behind the login. */
export function Backdrop() {
  return (
    <svg className="backdrop" viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="xMidYMid slice" aria-hidden="true">
      {[1, 2, 3, 4, 5, 6, 7].map((i) => <path key={i} className="grid" d={`M0 ${i * 125}H${width}M${i * 200} 0V${height}`} />)}
      <path className="rising" d={paths.rising} />
      <path className="falling" d={paths.falling} />
    </svg>
  )
}
