import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { readTheme, theme } from './chart/view'

const css = readFileSync('src/styles.css', 'utf8')
const colors = (selector: string) => {
  const from = css.indexOf(`${selector} {`)
  return new Map([...css.slice(from, css.indexOf('\n}', from)).matchAll(/^ {2}(--[\w-]+): (.+);$/gm)].map((m) => [m[1]!, m[2]!]))
}
const [dark, light] = [colors(':root'), colors(":root[data-theme='light']")]
/** Follows `var(--other)`, as a browser does. */
const of = (all: Map<string, string>) => (name: string): string => {
  const value = all.get(name) ?? ''
  const other = /^var\((--[\w-]+)\)$/.exec(value)
  return other ? of(all)(other[1]!) : value
}

test('the light theme has every colour of the dark one', () => {
  assert.deepEqual([...light.keys()].sort(), [...dark.keys()].filter((k) => k !== '--mono').sort())
})

test('the chart takes its colours from the page', () => {
  const before = { ...theme }
  readTheme(of(dark))
  assert.deepEqual(theme, before)
  readTheme(of(light))
  assert.deepEqual([theme.background, theme.upVolume], [light.get('--chart'), `${light.get('--up')}52`])
  // Letters can follow for how solid it is, so these have to be written out.
  for (const key of ['up', 'down', 'accent', 'warn', 'bright', 'mark', 'text', 'background', 'buy', 'sell'] as const) assert.match(theme[key], /^#[0-9a-f]{6}$/)
  readTheme(of(dark))
})

test('text is readable in both themes', () => {
  const luminance = (hex: string) => {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4))
    return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!
  }
  const contrast = (a: string, b: string) => {
    const [low, high] = [luminance(a), luminance(b)].sort((x, y) => x - y)
    return (high! + 0.05) / (low! + 0.05)
  }
  for (const [name, all] of [['dark', dark], ['light', light]] as const) {
    for (const on of ['--bg', '--panel', '--surface']) {
      for (const [text, least] of [['--text', 7], ['--muted', 4.5], ['--blue', 4.5], ['--up', 4.5], ['--down', 4.2]] as const) {
        const got = contrast(all.get(text)!, all.get(on)!)
        assert.ok(got >= least, `${name}: ${text} on ${on} is ${got.toFixed(1)}`)
      }
    }
  }
})
