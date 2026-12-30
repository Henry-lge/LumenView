import { execFileSync } from 'node:child_process'
import { readdirSync, readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import react from '@vitejs/plugin-react'
import { defineConfig, type Plugin } from 'vite'

// Everything else that ends up in the program, with its license.
const licenses = {
  React: ['node_modules/react/LICENSE'],
  'Lucide (icons)': ['licenses/lucide.txt'],
  'Inter (font)': ['licenses/inter.txt'],
  'JetBrains Mono (font)': ['licenses/jetbrains-mono.txt'],
  'mtapi (github.com/voorz/mtapi, ported to Rust)': ['../crates/sim/LICENSE-mtapi'],
  'Opentern (github.com/ahaan-shah/opentern, modified)': ['../third_party/opentern/LICENSE', 'licenses/opentern-libs.txt'],
  'Rust packages of the Pine engine': ['src/pine/generated/licenses.txt'],
}

type Package = { id: string; name: string; version: string; license: string | null; source: string | null; manifest_path: string }
type Node = { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }

/** The licenses of all Rust packages in the program. Equal texts appear once. */
function rustLicenses(): [string, string][] {
  const out = execFileSync('cargo', ['metadata', '--format-version', '1', '--locked'], { cwd: '..', maxBuffer: 1 << 28, encoding: 'utf8' })
  const { packages, resolve } = JSON.parse(out) as { packages: Package[]; resolve: { nodes: Node[] } }
  const nodes = new Map(resolve.nodes.map((n) => [n.id, n]))
  const used = new Set(packages.filter((p) => !p.source && p.name === 'lumenview-desktop').map((p) => p.id))
  for (const id of used) for (const d of nodes.get(id)!.deps) if (d.dep_kinds.some((k) => k.kind === null)) used.add(d.pkg)
  const texts = new Map<string, string[]>()
  for (const p of packages.filter((p) => p.source && used.has(p.id))) {
    const dir = dirname(p.manifest_path)
    const files = readdirSync(dir, { withFileTypes: true }).filter((f) => f.isFile() && /^(licen[sc]e|copying|notice|unlicense)/i.test(f.name))
    const all = files.length ? files.map((f) => readFileSync(join(dir, f.name), 'utf8').trim()) : [`License: ${p.license}`]
    for (const text of all) texts.set(text, [...(texts.get(text) ?? []), `${p.name} ${p.version}`])
  }
  return [...texts].map(([text, names]) => [`Rust: ${names.join(', ')}`, text])
}

function licenseFile(): Plugin {
  return {
    name: 'license-file',
    generateBundle() {
      const own = Object.entries(licenses).map(([name, files]) => [name, files.map((f) => readFileSync(f, 'utf8')).join('\n\n')])
      const source = [...own, ...rustLicenses()]
        .map(([name, text]) => `${name}\n${'='.repeat(Math.min(name!.length, 100))}\n\n${text}`)
        .join('\n\n\n')
      this.emitFile({ type: 'asset', fileName: 'licenses.txt', source })
    },
  }
}

export default defineConfig({
  plugins: [react(), licenseFile()],
  build: { target: 'es2023', assetsInlineLimit: 0 },
})
