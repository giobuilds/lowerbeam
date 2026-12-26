import assert from 'node:assert/strict'
import React from 'react'
// The edge renderer avoids Node's dynamic require and the browser renderer's
// MessageChannel, which otherwise keep the bundled test from finishing.
import { renderToStaticMarkup } from 'react-dom/server.edge'
import type { DownloadJob } from '../../src/shared/types.js'
import { useDownloadStore } from '../../src/renderer/src/state/downloadStore.js'
import { JobRow } from '../../src/renderer/src/views/Downloads.js'

// The test bundler uses classic JSX; the renderer builds with automatic JSX.
Object.assign(globalThis, { React })

const missing: DownloadJob = {
  id: 'missing',
  repo: 'fixture/models',
  file: 'removed.gguf',
  expectedBytes: 100,
  receivedBytes: 100,
  state: 'done',
  error: null,
  modelPath: '/fixture/removed.gguf',
  startedAt: 0,
  finishedAt: 1,
  onDisk: false
}
const present = { ...missing, id: 'present', file: 'present.gguf', onDisk: true }
const unknown = { ...missing, id: 'unknown', file: 'unknown.gguf', onDisk: undefined }
const running = { ...missing, id: 'running', state: 'running' as const, onDisk: false }
const queued = { ...running, id: 'queued', state: 'queued' as const }
const failed = { ...missing, id: 'failed', error: 'Failed', state: 'failed' as const }
const cancelled = { ...missing, id: 'cancelled', state: 'cancelled' as const }
const jobs = [missing, present, unknown, running, queued, failed, cancelled]
useDownloadStore.setState({ jobs })

const renderRow = (job: DownloadJob): string => renderToStaticMarkup(React.createElement(JobRow, {
  job, onCancel: () => {}, onForget: () => {}
}))
const missingHtml = renderRow(missing)
const html = jobs.map(renderRow).join('')
assert.match(missingHtml, /class="[^"]*text-muted[^"]*">Downloaded, but the file is no longer on disk<\/p>/)
assert.equal((html.match(/class="[^"]*text-emerald-300[^"]*">Ready to use/g) ?? []).length, 2)
assert.match(html, /class="[^"]*text-rose-300[^"]*">Failed<\/p>/)
assert.match(html, /class="[^"]*text-amber-300[^"]*">Cancelled/)
assert.match(missingHtml, /<button[^>]*title="Remove from this list\. The downloaded file is not deleted\."[^>]*>✕<\/button>/)

// Exercise the actual sidebar's store action with a bridge stub, rather than
// treating a missing file as active or requiring that it be downloaded again.
let clearCalls = 0
Object.assign(globalThis, {
  window: { llama: { downloads: { clearFinished: async () => { clearCalls++ } } } }
})
await useDownloadStore.getState().clearFinished()
assert.equal(clearCalls, 1)
assert.deepEqual(useDownloadStore.getState().jobs.map((job) => job.id), ['running', 'queued'])

// A download that was still waiting ends without an event, so the list is read again.
Object.assign(window.llama.downloads, { cancel: async () => {}, list: async () => [{ ...queued, state: 'cancelled' }] })
await useDownloadStore.getState().cancel('queued')
assert.deepEqual(useDownloadStore.getState().jobs.map((job) => job.state), ['cancelled'])
console.log('8 assertions passed')
