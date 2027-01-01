import assert from 'node:assert/strict'
import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server.edge'
import { RunCompactions, summaryOf } from '../../src/renderer/src/components/RunCompactions.js'
import type { JournalEvent } from '@shared/coding.js'

// The test bundler uses classic JSX; the renderer builds with automatic JSX.
Object.assign(globalThis, { React })

type Snapshot = Extract<JournalEvent, { type: 'snapshot' }>
const event = (seq: number, extra: object): Snapshot => ({ v: 1, run: 'r', seq, ts: seq, ...extra }) as Snapshot
const render = (...events: JournalEvent[]): string => renderToStaticMarkup(React.createElement(RunCompactions, { events }))

assert.equal(render(event(1, { type: 'snapshot.started', trigger: 'occupancy' })), '')

const kept = event(2, { type: 'snapshot', accepted: true, reason: null, summary: 'Goal: fix it', replaced: 6 })
assert.ok(render(kept).includes('Earlier messages summarised'))
assert.equal(summaryOf(kept), 'Goal: fix it')

const refused = event(3, { type: 'snapshot', accepted: false, reason: 'The snapshot had no goal.' })
assert.ok(render(refused).includes('Could not compact, nothing was changed'))
assert.equal(summaryOf(refused), 'The snapshot had no goal.')

// A run from before the summary was kept says so.
assert.ok(summaryOf(event(4, { type: 'snapshot', accepted: true, reason: null })).includes('was not saved'))

console.log('6 assertions passed')
