import assert from 'node:assert/strict'
import { test } from 'node:test'
import { asExpected, askAll, chosen, type EventLog, fileOfLines, type Happened, linesOf } from './eventLog'

const one = (part: Partial<Happened>): Happened => ({
  time: 1000, known: 2000, kind: 'bos', timeframe: 'M15', level: null, high: null, of: null, direction: 'up', price: 1.1, strength: 3, scale: 5, later: null, outcome: null, ...part,
})
const log = (events: Happened[], symbol = 'EURUSD'): EventLog => ({ symbol, digits: 5, unit: 'pips', from: 0, clock: true, events })
const wanted = { groups: ['bos', 'setup', 'divergence'] as const, timeframe: null, from: 0, to: 9000, strength: 1 }

test('the strength counts in fives, and what has none stays', () => {
  const lines = linesOf(log([
    one({ time: 1, strength: 2 }), one({ time: 2, strength: 3 }), one({ time: 3, kind: 'setupActive', strength: 5, scale: 10 }),
    one({ time: 4, kind: 'setupActive', strength: 6, scale: 10 }), one({ time: 5, kind: 'divergence', of: 'rsi', strength: null }), one({ time: 6, kind: 'spreadHigh' }),
  ]))
  const times = (part: object) => chosen(lines, { ...wanted, ...part }).map((l) => l.time)
  assert.deepEqual(times({}), [5, 4, 3, 2, 1])
  assert.deepEqual(times({ strength: 3 }), [5, 4, 2])
  assert.deepEqual(times({ groups: ['setup'] }), [4, 3])
  assert.deepEqual(times({ timeframe: 'H1' }), [])
  assert.deepEqual(times({ from: 2, to: 4 }), [4, 3, 2])
})

test('only a move or an end tells whether it went as expected', () => {
  assert.equal(asExpected(one({})), null)
  assert.equal(asExpected(one({ later: 0 })), null)
  assert.equal(asExpected(one({ later: 4, direction: null })), null)
  assert.equal(asExpected(one({ later: 4 })), true)
  assert.equal(asExpected(one({ later: 4, direction: 'down' })), false)
  assert.equal(asExpected(one({ later: 4, outcome: 'stop' })), false)
  assert.equal(asExpected(one({ outcome: 'running' })), true)
})

test('a file leaves empty what is not known', () => {
  const [head, first, second] = fileOfLines(linesOf(log([one({}), one({ kind: 'swept', level: 'asia', high: true, direction: 'down', later: -2.5 })])), 'csv').split('\n')
  assert.equal(head, 'time,known,symbol,timeframe,kind,level,side,of,direction,price,strength,scale,after_1h,unit,outcome,text')
  assert.equal(first, '1970-01-01T00:00:01,1970-01-01T00:00:02,EURUSD,M15,bos,,,,up,1.1,3,5,,,,')
  assert.equal(second, '1970-01-01T00:00:01,1970-01-01T00:00:02,EURUSD,M15,swept,asia,high,,down,1.1,3,5,-2.5,pips,,')
})

test('one symbol that fails does not stop the others, and only a few are asked at once', async () => {
  let [now, most] = [0, 0]
  const got: [string, number | null][] = []
  await askAll(['a', 'b', 'c', 'd', 'e'], async (k) => {
    most = Math.max(most, ++now)
    await new Promise((r) => setTimeout(r, 1))
    now--
    if (k === 'b') throw new Error()
    return 1
  }, (k, x) => got.push([k, x]), () => true)
  assert.equal(most, 3)
  assert.deepEqual(got.sort(), [['a', 1], ['b', null], ['c', 1], ['d', 1], ['e', 1]])
})
