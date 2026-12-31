import assert from 'node:assert/strict'
import React from 'react'
import { renderToString } from 'react-dom/server.edge'
import { CodingContextMeter } from '../../src/renderer/src/components/CodingContextMeter.js'
import { useCodingStore } from '../../src/renderer/src/state/codingStore.js'
import type { CodingRunSummary, JournalEvent } from '@shared/coding.js'

// The test bundler uses classic JSX; the renderer builds with automatic JSX.
Object.assign(globalThis, { React })

const event = (seq: number, extra: object): JournalEvent => ({ v: 1, run: 'r', seq, ts: seq, ...extra }) as JournalEvent
const events = [
  event(1, { type: 'run.started', model: 'm', contextWindow: 52_000 }),
  event(2, { type: 'model.response', usage: { promptTokens: 20_000, predictedTokens: 0 } }),
  event(3, { type: 'tool.result', callId: 'c', ok: true, denied: false, summary: '', chars: 30_000 })
]
// A server render reads the store as it was first made.
Object.assign(useCodingStore.getInitialState().events, { r: events })
const label = (outcome: string): string => {
  const run = { id: 'r', outcome } as CodingRunSummary
  return /aria-label="([^"]*)"/.exec(renderToString(React.createElement(CodingContextMeter, { run, currentLimit: null })))![1]!
}

assert.ok(label('running').startsWith('Context (estimate): about 30k/52k'), label('running'))
assert.ok(label('cancelled').startsWith('Last turn context: 20k/52k'), 'a run that is over shows what was measured')

console.log('2 assertions passed')
