import assert from 'node:assert/strict'
import { globSync, readFileSync } from 'node:fs'
import { test } from 'node:test'
import { languageOf } from './language'

// The files with texts read the language when they load, so they are imported after this.
Object.assign(globalThis, { document: { documentElement: { lang: 'en' } } })
const [{ de, t }, { en }, format, numbers, pips, library, ...words] = await Promise.all([
  import('./strings'), import('./strings.en'), import('./format'), import('./trading/numbers'), import('./trading/pips'), import('./pine/library'),
  import('./analysis/words'), import('./alarms/texts'), import('./calendar/words'), import('./feeds/words'), import('./journal/tagWords'), import('./journal/words'), import('./RiskNotice'), import('./market/words'), import('./plugins/words'), import('./notify/words'), import('./practice/words'), import('./quick/words'), import('./screener/words'), import('./watchlists/words'), import('./data/words'), import('./markets/words'),
])

/** Every text in it with its path. Functions are called with something harmless, once with one and once with many. */
function* texts(value: unknown, path = ''): Generator<[string, string]> {
  if (typeof value === 'string') yield [path, value]
  else if (typeof value === 'function') {
    for (const n of [1, 3]) {
      let said: unknown
      // Not everything takes a number.
      try { said = value(n, n, n, n) } catch { continue }
      if (typeof said === 'string') yield [`${path}()`, said]
    }
    yield [`${path} in the source`, (String(value).match(/(["'`])(?:\\.|(?!\1).)*\1/gs) ?? []).join(' ')]
  } else if (typeof value === 'object' && value !== null) for (const [k, v] of Object.entries(value)) yield* texts(v, `${path}.${k}`)
}
const german = /[äöüß„]|\b(?:und|oder|nicht|ist|sind|der|die|das|den|dem|ein|eine|einen|kein|keine|mit|für|von|vom|zum|zur|auf|aus|bei|bis|nach|noch|wird|wurde|Kauf|Verkauf|Kerzen?|Alarme?|Zeitrahmen|Uhr|Strg|Umschalt|Entf)\b/

test('the interface is English in English', () => {
  assert.equal(t, en)
  assert.notEqual(t, de)
})

test('nothing German is left', () => {
  assert.ok([...texts(de)].filter(([, text]) => german.test(text)).length > 300, 'the search finds German')
  const found = [en, ...words].flatMap((w) => [...texts(w)]).filter(([, text]) => german.test(text))
  // Functions that hold both languages are told apart by what they say.
  assert.deepEqual(found.filter(([path]) => !path.endsWith('in the source')), [])
  assert.deepEqual([...texts(en)].filter(([, text]) => german.test(text)), [])
})

test('no text is empty that is not empty in German', () => {
  const before = new Map(texts(de))
  assert.deepEqual([...texts(en)].filter(([path, text]) => text === '' && before.get(path)), [])
})

test('the supplied scripts are English but for the titles of their settings', () => {
  for (const s of library.library) {
    assert.doesNotMatch(`${s.name} ${s.hint}`, german, s.id)
    assert.doesNotMatch(s.source.replace(/input\.\w+\(.*/g, ''), german, s.id)
    assert.doesNotMatch(library.forCopy(s), german, s.id)
  }
  assert.doesNotMatch(library.template, german)
  // Their stored values are found by these titles.
  assert.match(library.library.find((s) => s.id === 'builtin:ema')!.source, /"Länge"/)
  const input = { key: 'länge', title: 'Länge' } as Parameters<typeof library.withTitles>[1][number]
  assert.deepEqual(library.withTitles('builtin:ema', [input]), [{ key: 'länge', title: 'Length' }])
  assert.deepEqual(library.withTitles('own', [input]), [input])
})

test('an alarm on a line finds it under its English title', () => {
  assert.equal(library.titleNow('builtin:bb', 'Oben'), 'Upper')
  assert.equal(library.titleNow('builtin:bb', 'Upper'), 'Upper')
  assert.equal(library.titleNow('own', 'Oben'), 'Oben')
})

test('numbers are written the English way', () => {
  assert.equal(format.price(1234.5, 2), '1,234.50')
  assert.equal(format.percent(12.3), '12.30%')
  assert.equal(pips.distance(0.0001, 'EURUSD', 5), '1 pip')
  assert.equal(numbers.shown(1.5), '1.5')
  assert.deepEqual([numbers.parse('1.0855', 5), numbers.parse('0,5', 2), numbers.parse('2,718', 3), numbers.parse('1,234.5', 2)], [1.0855, 0.5, NaN, NaN])
})

test('without a choice the language is English', () => {
  assert.deepEqual([languageOf(null), languageOf({ theme: 'light' }), languageOf({ language: 'de' }), languageOf({ language: 'xx' })], ['en', 'en', 'de', 'en'])
})

test('no number is written the German way in the code', () => {
  const files = globSync('src/**/*.{ts,tsx}').filter((f) => !f.endsWith('.test.ts') && f !== 'src/strings.ts')
  assert.ok(files.length > 100)
  assert.deepEqual(files.filter((f) => /'\d+,\d+'|'de-DE'/.test(readFileSync(f, 'utf8').replace(/^export const locale.*$/m, ''))), [])
})
