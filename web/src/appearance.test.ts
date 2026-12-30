import assert from 'node:assert/strict'
import { test } from 'node:test'
import { fits, flawsOf, plain, readAppearance } from './appearance'
import { readTheme, theme, visible } from './chart/view'

test('a stored look keeps only what is understood', () => {
  assert.deepEqual(readAppearance(undefined), plain)
  assert.deepEqual(readAppearance({ theme: 'pink', colors: [] }), plain)
  assert.deepEqual(readAppearance({ theme: 'light', colors: { dark: { up: 'red', down: '#AA0000', nope: '#000000' }, light: null } }),
    { theme: 'light', colors: { dark: { down: '#AA0000' }, light: {} } })
})

test('a background that hides the numbers is refused', () => {
  assert.ok(fits('#0c1012', '#98989d') && fits('#ffffff', '#585f66'))
  assert.ok(!fits('#ffffff', '#98989d') && !fits('#808080', '#98989d'))
})

test('colours that hide the stop or the target are noticed', () => {
  const [dark, light] = [{ background: '#0c1012', text: '#98989d', up: '#089981', down: '#f23645' }, { background: '#ffffff', text: '#585f66', up: '#067a67', down: '#cf1f30' }]
  for (const usual of [dark, light, { ...dark, up: '#2962ff', down: '#ff9800' }, { ...dark, up: '#ffffff', down: '#787b86' }, { ...light, up: '#26a69a', down: '#ef5350' }]) assert.deepEqual(flawsOf(usual), [])
  assert.deepEqual(flawsOf({ ...dark, up: '#101416' }), ['up'])
  assert.deepEqual(flawsOf({ ...light, down: '#f8f8f8' }), ['down'])
  assert.deepEqual(flawsOf({ ...dark, up: '#f03040' }), ['same'])
  assert.deepEqual(flawsOf({ ...dark, up: '#ffffff', background: '#d02c3a' }), ['numbers', 'down'])
})

test('colours of the palette get darker on a light chart, others stay', () => {
  const { background } = theme
  assert.equal(visible('#ebebf0'), '#ebebf0')
  // As the build writes it.
  readTheme((name) => (name === '--chart' ? '#fff' : ''))
  assert.equal(theme.background, '#ffffff')
  assert.deepEqual([visible('#EBEBF0'), visible('#123456')], ['#15191c', '#123456'])
  readTheme((name) => (name === '--chart' ? background : ''))
})
