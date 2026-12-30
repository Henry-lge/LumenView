// Builds the Pine engine (crates/pine-wasm) for the page.
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { copyFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'

const root = fileURLToPath(new URL('..', import.meta.url))
const target = 'wasm32-unknown-unknown'
const { status } = spawnSync('cargo', ['build', '--release', '--locked', '--target', target, '-p', 'lumenview-pine-wasm'], {
  cwd: root, stdio: 'inherit',
})
if (status !== 0) {
  console.error(`The Pine engine cannot be built. Is the target missing? rustup target add ${target}`)
  process.exit(1)
}
const built = process.env.CARGO_TARGET_DIR ?? `${root}target`
mkdirSync(`${root}web/src/pine/generated`, { recursive: true })
copyFileSync(`${built}/${target}/release/lumenview_pine_wasm.wasm`, `${root}web/src/pine/generated/pine.wasm`)

// The licences of everything in the module, for licenses.txt.
const { stdout } = spawnSync('cargo', ['metadata', '--format-version', '1', '--locked', '--filter-platform', target], {
  cwd: root, encoding: 'utf8', maxBuffer: 2 ** 27,
})
const { packages, resolve } = JSON.parse(stdout)
const byId = new Map(packages.map((p) => [p.id, p]))
const nodes = new Map(resolve.nodes.map((n) => [n.id, n]))
const used = new Set()
function visit(id) {
  // Macros run while building and are not part of the module.
  if (used.has(id) || byId.get(id).targets.some((t) => t.kind.includes('proc-macro'))) return
  used.add(id)
  for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) visit(d.pkg)
}
visit(packages.find((p) => p.name === 'lumenview-pine-wasm').id)

const parts = [...used].map((id) => byId.get(id)).filter((p) => p.source).sort((a, b) => a.name.localeCompare(b.name)).map((p) => {
  const folder = dirname(p.manifest_path)
  const files = readdirSync(folder).filter((f) => /^(licen[cs]e|copying|unlicense)/i.test(f))
  const file = files.find((f) => /mit/i.test(f)) ?? files[0]
  if (!file) throw new Error(`${p.name} ${p.version}: no licence file`)
  const title = `${p.name} ${p.version} (${p.repository ?? ''})`
  return `${title}\n${'-'.repeat(title.length)}\n\n${readFileSync(join(folder, file), 'utf8').trim()}`
})
writeFileSync(`${root}web/src/pine/generated/licenses.txt`, `${parts.join('\n\n\n')}\n`)
