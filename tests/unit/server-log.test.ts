import assert from 'node:assert/strict'
import { addLogLines } from '../../src/shared/serverLog.js'
import type { LogLine } from '../../src/shared/types.js'

const line = (seq: number): LogLine => ({ seq, ts: 0, stream: 'stderr', text: `line ${seq}` })
const seqs = (logs: LogLine[]): number[] => logs.map((l) => l.seq)

console.log('answers that overlap')
{
  // Five lines at once: each asks, and each is told about all of them.
  let state = { logs: [line(1)], lastSeq: 1 }
  for (const answer of [[line(2), line(3)], [line(2), line(3), line(4)], [line(2)]]) {
    state = addLogLines(state.logs, state.lastSeq, answer, 100)
  }
  assert.deepEqual(seqs(state.logs), [1, 2, 3, 4])
  assert.equal(state.lastSeq, 4)
  console.log('  ok   show each line once')
}

console.log('a long log')
{
  const state = addLogLines([line(1), line(2)], 2, [line(3)], 2)
  assert.deepEqual(seqs(state.logs), [2, 3])
  console.log('  ok   keeps the newest lines')
}
