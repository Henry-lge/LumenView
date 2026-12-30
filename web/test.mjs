// Runs every src/**/*.test.ts, or only those whose path contains one of the arguments.
import { spawnSync } from 'node:child_process'
import { globSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { basename } from 'node:path'

const wanted = process.argv.slice(2)
const tests = globSync('src/**/*.test.ts').sort().filter((f) => wanted.length === 0 || wanted.some((w) => f.includes(w)))
const names = tests.map((f) => basename(f, '.ts'))
if (tests.length === 0 || new Set(names).size < names.length) {
  console.error(tests.length === 0 ? 'No test found.' : 'Two test files have the same name.')
  process.exit(1)
}
rmSync('.test', { recursive: true, force: true })
const run = (command, args) => {
  const { status } = spawnSync(command, args, { stdio: 'inherit' })
  if (status !== 0) process.exit(status ?? 1)
}
run('node_modules/.bin/rolldown', [...tests, '--platform', 'node', '--dir', '.test', '--log-level', 'warn'])
const [begun, seen] = ['.test/begun.txt', '.test/seen.txt']
writeFileSync(begun, '')
process.env.TESTS_BEGUN = begun
run(process.execPath, [
  '--test', '--import', './test-setup.mjs', '--test-timeout', '120000',
  '--test-reporter', 'spec', '--test-reporter-destination', 'stdout',
  '--test-reporter', './test-names.mjs', '--test-reporter-destination', seen,
  ...names.map((n) => `.test/${n}.js`),
])

// A result that got lost must not look like a success.
const lines = (file) => readFileSync(file, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l))
const left = new Map()
for (const name of lines(seen)) left.set(name, (left.get(name) ?? 0) + 1)
const missing = []
const ended = new Set()
for (const { test, end } of lines(begun)) {
  if (end) ended.add(end)
  else if (left.get(test)) left.set(test, left.get(test) - 1)
  else missing.push(`Without a result: ${test}`)
}
missing.push(...names.filter((n) => !ended.has(`${n}.js`)).map((n) => `Did not finish: ${n}`))
if (missing.length > 0) {
  console.error(missing.join('\n'))
  process.exit(1)
}
