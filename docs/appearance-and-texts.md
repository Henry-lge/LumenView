# Look and texts

There is a dark and a light theme, the user can change colors in the chart, and everything exists in English and German.
For new code to fit:

## Colors

- **CSS:** only variables from the `:root` block of `web/src/styles.css`, for example `var(--up)`. No color like `#fff` or
  `rgb(...)` in a rule. Text on blue is `--on-accent`, on orange `--on-warn`.
- **If a color is missing,** it gets a variable in the dark and in the light block. `theme.test.ts` checks that.
- **Canvas** (chart, drawings, lines): `theme` from `web/src/chart/view.ts`, read only while drawing.
  `const color = theme.up` at the top of a file keeps the old theme.
- **Half transparent** on the canvas works with two digits after it: `` `${theme.up}52` ``. The colors need six digits
  for that.
- **Drawing again after a change:** whatever copies colors into lines or contents registers with `themed.add(...)` and
  then draws again. The chart itself does so already.
- **Colors from the palette** (drawings, Fibonacci, comparison) are saved as they look in the dark theme. When drawing,
  `visible(color)` turns them into one that can be seen on white, too.
- In the chart use `theme.up` and `theme.down`, outside `var(--up)` and `var(--down)`. The user only changes those in the
  chart, so that errors and profits keep their color everywhere.

## Texts

- Never write them directly into a component, `title`, `aria-label` and error messages included. They go into
  `web/src/strings.ts` or into a file of the area, as in `practice/words.ts`.
- A new file of its own has both languages from the start. TypeScript reports what is missing in English:

  ```ts
  import { pick } from '../lang'

  export const w = pick(
    { title: 'Alarme', count: (n: number) => (n === 1 ? '1 Alarm' : `${n} Alarme`) },
    { title: 'Alerts', count: (n: number) => (n === 1 ? '1 alert' : `${n} alerts`) },
  )
  ```

- A new text in `strings.ts` also goes into `strings.en.ts` with the same key. `english.test.ts` finds German that was
  left there.
- Percent with `withPercent` from `format.ts`: in English there is no space before it.
- **Supplied Pine scripts** are in German in `pine/library.ts`, their translation is in `english` above them. The titles of
  the settings (`input...`) stay German in the script, because the engine makes the key from them under which the value is
  saved. They are only translated for display.
- Do not put sentences together from pieces, write them as a function with values.
- Format numbers, date and time with `locale` from `web/src/lang.ts`, not with `'de-DE'`.
- What is saved, compared or sent must never be a translated text.

The language is fixed once the page has loaded. Texts may therefore also be in constants. `main.tsx` sets it and only then
loads `begin.tsx` with everything else. That is why `main.tsx` itself must not import anything with texts. Without a
choice of the user the interface is in English.
