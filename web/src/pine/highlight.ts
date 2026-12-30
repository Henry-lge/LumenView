/** The words of the language itself, for the offers of the editor. */
export const words = [
  'if', 'else', 'for', 'to', 'by', 'in', 'while', 'switch', 'var', 'varip', 'and', 'or', 'not', 'import', 'export', 'as', 'type', 'enum', 'method', 'break', 'continue',
  'const', 'simple', 'series', 'true', 'false',
]

/** The kind of a piece of code, empty for what stays plain. */
export type Piece = ['' | 'comment' | 'string' | 'number' | 'word' | 'call', string]

const pattern = new RegExp([
  /(?<comment>\/\/.*)/, /(?<string>"(?:\\.|[^"\\\n])*"?|'(?:\\.|[^'\\\n])*'?|#[0-9a-fA-F]{6,8}\b)/,
  /(?<number>\b(?:\d+\.?\d*(?:[eE][+-]?\d+)?|true|false|na)\b(?!\s*\())/,
  /(?<word>\b(?:if|else|for|to|by|in|while|switch|var|varip|and|or|not|import|export|as|type|enum|method|break|continue|const|input|simple|series|int|float|bool|string|color)\b(?![.(]|\s*=[^=]))/,
  /(?<call>\b[A-Za-z_][\w.]*(?=\s*\())/, /\b[A-Za-z_][\w.]*/,
].map((r) => r.source).join('|'), 'g')

/** Longer code stays plain, or every key would take too long. */
const longest = 60_000

/** Colours for Pine code. Only a help for the eye: the engine alone knows what is right. */
export function highlight(source: string): Piece[] {
  if (source.length > longest) return [['', source]]
  const pieces: Piece[] = []
  const add = (kind: Piece[0], text: string) => {
    const last = pieces[pieces.length - 1]
    if (last && last[0] === kind) last[1] += text
    else if (text) pieces.push([kind, text])
  }
  let end = 0
  for (const m of source.matchAll(pattern)) {
    add('', source.slice(end, m.index))
    add((Object.entries(m.groups!).find(([, text]) => text !== undefined)?.[0] ?? '') as Piece[0], m[0])
    end = m.index + m[0].length
  }
  add('', source.slice(end))
  return pieces
}
