// Lists as files for other programs. Free of state.

export type Value = string | number | boolean | null

/** Text that a spreadsheet would run as a formula begins with a quote mark there. */
const safe = (text: string) => (/^[=+\-@\t\r]/.test(text) ? `'${text}` : text)

const cellOf = (value: Value) => {
  if (typeof value !== 'string') return value === null ? '' : String(value)
  const text = safe(value)
  return /[",\r\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text
}

/** With a row of names, also if there is nothing else. */
export const csv = <K extends string>(names: readonly K[], rows: readonly Record<K, Value>[]): string =>
  [names.join(','), ...rows.map((r) => names.map((n) => cellOf(r[n])).join(','))].join('\n') + '\n'

/** `2026-07-01T10:00:00`, without a zone, as it is the clock of the server. */
export const stampOf = (time: number) => new Date(time).toISOString().slice(0, 19)
