import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { LineOptions } from './api'
import { PriceLines } from './lines'
import { Area, type Context, type TimeView } from './view'

Object.assign(globalThis, { devicePixelRatio: 1 })
const ctx = new Proxy({}, {
  get: (_, name) => (name === 'measureText' ? (text: string) => ({ width: text.length * 6 }) : () => {}),
  set: () => true,
}) as Context

/** 1000 px wide, one unit of price per pixel, 500 at the top and 0 at the bottom. */
function board() {
  const lines = new PriceLines({ repaint() {}, round: (price) => Math.round(price) })
  const area = new Area(null, 1)
  Object.assign(area, { height: 500, min: 0, max: 500 })
  const view = { width: 1000 }
  const paint = () => lines.paint(ctx, area, view as TimeView)
  const at = (x: number, y: number, more = {}) => ({ x, y, area, ...more })
  const fields = (price: number) => {
    paint()
    return lines.find(at(10, 500 - price))!.line.fields
  }
  const middle = (price: number, text: string) => {
    const r = fields(price).find((f) => f.text === text)!.rect
    return at(r.x + r.width / 2, r.y + r.height / 2)
  }
  return { lines, view, paint, at, fields, middle, prices: () => [...lines.values()].map((v) => v.price) }
}
const options = (more: Partial<LineOptions>): LineOptions => ({ price: 300, color: '#ffffff', dash: 'solid', label: 'Kauf', ...more })
const settled = () => new Promise((r) => setTimeout(r))

test('a dragged line reports price and Shift, waits, then shows its own price', async () => {
  const b = board()
  const seen: unknown[] = []
  let agree = () => {}
  b.lines.add(options({
    drag: {
      onMove: (price, { shift }) => void seen.push([price, shift]),
      onDrop: (price, { shift }) => {
        seen.push(['drop', price, shift])
        return new Promise((r) => (agree = r))
      },
    },
  }))
  b.paint()
  const grip = b.lines.grip(b.at(10, 203))!
  grip.move!(b.at(10, 193))
  grip.move!(b.at(50, 193))
  grip.move!(b.at(50, 193, { shift: true }))
  grip.end!(true)
  assert.deepEqual(seen, [[310, false], [310, true], ['drop', 310, true]])
  assert.deepEqual(b.prices(), [310])
  b.paint()
  assert.equal(b.lines.grip(b.at(10, 190)), null, 'nobody takes it while it waits')
  agree()
  await settled()
  assert.deepEqual(b.prices(), [300])
})

test('giving up and letting go at the old price cancel', () => {
  const b = board()
  let [cancelled, dropped] = [0, 0]
  b.lines.add(options({ drag: { onDrop: () => void dropped++, onCancel: () => void cancelled++ } }))
  b.paint()
  const first = b.lines.grip(b.at(10, 200))!
  first.cancel!()
  assert.equal(cancelled, 0, 'a press alone changes nothing')
  first.move!(b.at(10, 150))
  first.cancel!()
  assert.deepEqual([cancelled, b.prices()], [1, [300]])
  const second = b.lines.grip(b.at(10, 200))!
  second.move!(b.at(10, 150))
  second.move!(b.at(10, 200))
  second.end!(true)
  assert.deepEqual([cancelled, dropped], [2, 0])
})

test('a part is clicked or pulled off as a new line', async () => {
  const b = board()
  const seen: unknown[] = []
  let agree = () => {}
  const pull = {
    color: '#ff0000',
    onMove: (price: number) => `SL ${price}`,
    onDrop: (price: number) => {
      seen.push(price)
      return new Promise<void>((r) => (agree = r))
    },
    onCancel: () => void seen.push('cancel'),
  }
  const line = b.lines.add(options({ parts: [{ id: 'sl', text: 'SL', onClick: () => void seen.push('click'), pull }], drag: { onDrop() {} } }))
  const from = b.middle(300, 'SL')
  b.lines.grip(from)!.end!(false)
  assert.deepEqual(seen, ['click'])

  const grip = b.lines.grip(from)!
  grip.move!(b.at(600, 260))
  // New texts from a tick do not end the pull.
  line.set({ parts: [{ id: 'sl', text: 'SL', pull }] })
  grip.move!(b.at(600, 280))
  assert.deepEqual(b.prices(), [300, 220])
  assert.equal(b.fields(220)[0]!.text, 'SL 220')
  grip.end!(true)
  assert.deepEqual([seen, b.prices()], [['click', 220], [300, 220]])
  agree()
  await settled()
  assert.deepEqual(b.prices(), [300])

  const back = b.lines.grip(b.middle(300, 'SL'))!
  back.move!(b.at(600, 280))
  back.move!(b.at(600, 202))
  back.end!(true)
  await settled()
  const given = b.lines.grip(b.middle(300, 'SL'))!
  given.move!(b.at(600, 280))
  given.cancel!()
  assert.deepEqual([seen, b.prices()], [['click', 220, 'cancel', 'cancel'], [300]])

  // The part goes away meanwhile, for example because the position closed.
  const late = b.lines.grip(b.middle(300, 'SL'))!
  late.move!(b.at(600, 280))
  line.set({ parts: [] })
  late.end!(true)
  assert.deepEqual([seen.length, b.prices()], [4, [300]])
})

test('labels move apart, lines stay', () => {
  const b = board()
  for (const price of [300, 302, 304]) b.lines.add(options({ price, label: `${price}`, onClose() {} }))
  const tops = [300, 302, 304].map((price) => b.fields(price)[0]!.rect.y)
  assert.ok(tops[0]! - tops[1]! >= 20 && tops[1]! - tops[2]! >= 20, String(tops))
  assert.deepEqual(b.prices(), [300, 302, 304])
})

test('what waits for the server cannot be used', () => {
  const b = board()
  let used = 0
  b.lines.add(options({ state: 'waiting', parts: [{ id: 'x', text: 'TP', onClick: () => void used++ }], drag: { onDrop() {} }, onClose: () => void used++ }))
  for (const f of b.fields(300)) b.lines.grip(b.at(f.rect.x + 5, 200))!.end?.(false)
  assert.equal(used, 0)
  assert.equal(b.lines.grip(b.at(10, 200)), null)
})

test('a finger may miss by more than a mouse', () => {
  const b = board()
  b.lines.add(options({ drag: { onDrop() {} } }))
  b.paint()
  assert.equal(b.lines.grip(b.at(10, 214)), null)
  assert.ok(b.lines.grip(b.at(10, 214, { touch: true })))
})

test('a narrow chart leaves out details, never the buttons', () => {
  const b = board()
  b.lines.add(options({ label: 'Verkauf 0,50 · +7,51 € · SL unbekannt', parts: [{ id: 'send', text: 'Senden' }], onClose() {} }))
  const shown = () => b.fields(300).map((f) => (f.close ? 'x' : f.text))
  assert.deepEqual(shown(), ['Verkauf 0,50', '+7,51 €', 'SL unbekannt', 'Senden', 'x'])
  b.view.width = 280
  assert.deepEqual(shown(), ['Verkauf 0,50', 'SL unbekannt', 'Senden', 'x'])
  b.view.width = 150
  const fields = b.fields(300)
  assert.deepEqual(fields.map((f) => f.close === true), [false, false, true])
  assert.ok(fields.at(-1)!.rect.x + fields.at(-1)!.rect.width <= 150)
})
