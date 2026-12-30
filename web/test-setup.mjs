// Loaded into every test file before its tests.
import { appendFileSync } from 'node:fs'
import { basename } from 'node:path'
import { after, beforeEach } from 'node:test'

// The runner itself loads this file as well, it has no tests of its own.
if (process.env.NODE_TEST_CONTEXT) {
  // The page has timers that never end. They must not keep the process once its
  // tests are done, and ending it by force can cut off its last results.
  const timers = new Set()
  let done = false
  for (const name of ['setInterval', 'setTimeout']) {
    const real = globalThis[name]
    globalThis[name] = Object.assign((...args) => {
      const timer = real(...args)
      if (done) timer.unref()
      else timers.add(timer)
      return timer
    }, real)
  }
  // test.mjs looks whether all of these arrived in the results.
  const tell = (line) => appendFileSync(process.env.TESTS_BEGUN, `${JSON.stringify(line)}\n`)
  beforeEach((t) => tell({ test: t.name }))
  after(() => {
    done = true
    timers.forEach((timer) => timer.unref())
    tell({ end: basename(process.argv[1]) })
  })
}
