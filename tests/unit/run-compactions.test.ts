import assert from 'node:assert/strict'
import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server.edge'
import { RunCompactions } from '../../src/renderer/src/components/RunCompactions.js'
import type { JournalEvent } from '@shared/coding.js'

// The test bundler uses classic JSX; the renderer builds with automatic JSX.
Object.assign(globalThis, { React })

const event = (seq: number, extra: object): JournalEvent => ({ v: 1, run: 'r', seq, ts: seq, ...extra }) as JournalEvent
const render = (...events: JournalEvent[]): string => renderToStaticMarkup(React.createElement(RunCompactions, { events }))

assert.equal(render(event(1, { type: 'snapshot.started', trigger: 'occupancy' })), '')

const kept = render(event(2, { type: 'snapshot', accepted: true, reason: null, summary: 'Goal: fix <b>it</b>', replaced: 6 }))
assert.ok(kept.includes('6 earlier messages replaced by a summary'))
assert.ok(kept.includes('Goal: fix &lt;b&gt;it&lt;/b&gt;'), 'the summary is text, never markup')

const refused = render(event(3, { type: 'snapshot', accepted: false, reason: 'The snapshot had no goal.' }))
assert.ok(refused.includes('Could not compact, nothing was changed'))
assert.ok(refused.includes('The snapshot had no goal.'))

const old = render(event(4, { type: 'snapshot', accepted: true, reason: null }))
assert.ok(old.includes('Earlier messages replaced by a summary') && old.includes('was not saved'))

console.log('6 assertions passed')
