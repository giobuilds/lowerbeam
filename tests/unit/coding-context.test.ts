import assert from 'node:assert/strict'
import { codingContext, compactTokens, compactWaits } from '@shared/codingContext.js'
import type { JournalEvent } from '@shared/coding.js'

const event = (seq: number, extra: object): JournalEvent =>
  ({ v: 1, run: 'r', seq, ts: seq, ...extra } as JournalEvent)
const start = event(1, { type: 'run.started', model: 'm', contextWindow: 52_000, snapshotEnabled: true })
const round = (seq: number, input: number, output: number) =>
  event(seq, { type: 'model.response', usage: { promptTokens: input, predictedTokens: output } })
const begin = event(3, { type: 'snapshot.started', trigger: 'occupancy' })
const accepted = event(4, { type: 'snapshot', accepted: true, reason: null })
const refused = event(4, { type: 'snapshot', accepted: false, reason: 'No verified savings.' })

let result = codingContext([])
assert.equal(result.latest, null)
assert.equal(result.window, null)
assert.equal(result.snapshotEnabled, null)
result = codingContext([start])
assert.equal(result.window, 52_000)
assert.equal(result.snapshotEnabled, true)
assert.equal(result.latest, null)

const oldRound = round(2, 30_000, 100)
result = codingContext([start, oldRound, begin])
assert.equal(result.compacting, true)
assert.equal(result.compacted, 0)
assert.equal(result.latest!.promptTokens, 30_000)

result = codingContext([start, oldRound, begin, accepted])
assert.equal(result.compacting, false)
assert.equal(result.compacted, 1)
assert.equal(result.lastSnapshot, 'accepted')
assert.equal(result.beforeCompaction, true)
assert.equal(result.latest!.promptTokens + result.latest!.predictedTokens, 30_100)

const newRound = round(5, 6400, 120)
// Out-of-order or replayed events from the bridge must not double-count.
result = codingContext([newRound, start, oldRound, begin, accepted, newRound])
assert.equal(result.beforeCompaction, false)
assert.equal(result.latest!.promptTokens + result.latest!.predictedTokens, 6520)
assert.equal(result.input, 36_400)
assert.equal(result.output, 220)
assert.equal(result.reportedRounds, 2)
assert.equal(result.compacted, 1)
assert.equal(result.window, 52_000)

result = codingContext([start, oldRound, begin, refused])
assert.equal(result.compacted, 0)
assert.equal(result.refused, 1)
assert.equal(result.lastSnapshot, 'refused')
assert.equal(result.lastSnapshotReason, 'No verified savings.')
assert.equal(result.latest!.promptTokens, 30_000)
assert.equal(result.beforeCompaction, false)

const missing = event(6, { type: 'model.response', usage: null })
result = codingContext([start, oldRound, begin, accepted, missing])
assert.equal(result.beforeCompaction, true, 'A missing reading cannot claim that compaction freed space')
assert.equal(result.reportedRounds, 1)
assert.equal(result.missingRounds, 1)
assert.equal(result.latest!.promptTokens, 30_000)

result = codingContext([event(1, { type: 'run.started', model: 'historical' }), round(2, 100, 10)])
assert.equal(result.window, null, 'Never combine a legacy turn with a different current model capacity')
assert.equal(result.latest!.promptTokens, 100)
result = codingContext([start, missing])
assert.equal(result.latest, null)
assert.equal(result.reportedRounds, 0)

const finish = event(7, { type: 'run.finished', tokens: { promptTokens: 30_000, predictedTokens: 100 } })
result = codingContext([start, oldRound, begin, finish])
assert.equal(result.compacting, false)
assert.equal(result.input, 30_000, 'Run totals are not counted twice')
assert.equal(result.reportedRounds, 1)
assert.equal(compactTokens(52_000), '52k')
assert.equal(compactTokens(3200), '3.2k')
assert.equal(compactTokens(20), '20')

// What tools return is in the next request, before any reply has measured it.
const read = (seq: number, chars: number) => event(seq, { type: 'tool.result', callId: 'c', ok: true, denied: false, summary: '', chars })
result = codingContext([start, oldRound, read(3, 6000), read(4, 301)])
assert.equal(result.added, 2101)
assert.equal(result.latest!.promptTokens, 30_000, 'the measured number stays what it was')
assert.equal(codingContext([start, oldRound, read(3, 6000), round(5, 32_000, 50)]).added, 0, 'a reply measures it')
assert.equal(codingContext([start, oldRound, read(3, 6000), missing]).added, 2000, 'a reply without usage measures nothing')
assert.equal(codingContext([start, read(2, 6000)]).added, 0, 'nothing to add it to')
assert.equal(codingContext([start, oldRound, read(3, 6000), event(4, { type: 'snapshot', accepted: true, reason: null }), read(5, 300)]).added, 100)
assert.equal(codingContext([start, oldRound, read(3, 6000), event(4, { type: 'snapshot', accepted: false, reason: 'no' })]).added, 2000)

// A press of Compact now waits until a compaction starts, whatever started it.
assert.equal(compactWaits([start, oldRound], undefined), false)
assert.equal(compactWaits([start, oldRound], 2), true)
assert.equal(compactWaits([start, oldRound, begin], 2), false)
assert.equal(compactWaits([start, oldRound, begin, accepted], 4), true, 'an earlier compaction is not the answer')

console.log('52 assertions passed')
