import assert from 'node:assert/strict'
import { thoughtLabel } from '@shared/thought.js'

const cases: [number | undefined, boolean, string][] = [
  [undefined, true, 'Thinking…'],
  // A chat from before the time was kept.
  [undefined, false, 'Thought'],
  [40, false, 'Thought for 1 s'],
  [6200, false, 'Thought for 6 s'],
  [59_700, false, 'Thought for 1 min'],
  [65_000, false, 'Thought for 1 min 5 s']
]
for (const [ms, thinking, said] of cases) assert.equal(thoughtLabel(ms, thinking), said)

console.log(`${cases.length} assertions passed`)
