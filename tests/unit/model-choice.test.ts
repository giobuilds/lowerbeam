import assert from 'node:assert/strict'
import type { ModelEntryView, ServerStatus } from '../../src/shared/types.js'
import { createLlamaMock } from '../../src/renderer/src/tauri/llamaMock.js'

let n = 0
const ok = (m: string): void => {
  n++
  console.log('  ok', m)
}

const llama = createLlamaMock()
Object.assign(globalThis, { window: { llama } })
const { chatModels, useServerStore } = await import('../../src/renderer/src/state/serverStore.js')

const model = (name: string, more: Partial<ModelEntryView> = {}): ModelEntryView =>
  ({ path: `/models/${name}.gguf`, fileName: `${name}.gguf`, fileSize: 1, name, hasChatTemplate: true, isProjector: false, mtimeMs: 1, ...more }) as ModelEntryView
const stopped = { ...((await llama.server.status()) as ServerStatus), phase: 'stopped', pid: null } as ServerStatus
const server = (): ReturnType<typeof useServerStore.getState> => useServerStore.getState()

let asked: string[] = []
let cannotStop = false
llama.server.start = async (config) => {
  asked.push(`start ${config.modelPath}`)
  return { ...stopped, phase: 'starting', pid: 7 }
}
llama.server.stop = async () => {
  asked.push('stop')
  if (cannotStop) throw new Error('It does not stop.')
  return stopped
}
const begin = (status: Partial<ServerStatus> = {}): void => {
  asked = []
  cannotStop = false
  useServerStore.setState((s) => ({ status: { ...stopped, ...status }, models: [model('a'), model('b')], busy: false, error: null, launchMode: 'router', draft: { ...s.draft, modelPath: '' } }))
}

console.log('picking a model in the message box')
begin()
await server().runModel('/models/a.gguf')
assert.deepEqual([asked, server().draft.modelPath, server().launchMode, server().busy], [['start /models/a.gguf'], '/models/a.gguf', 'single', false])
ok('starts it, as one model')

begin({ phase: 'ready', pid: 3 })
await server().runModel('/models/b.gguf')
assert.deepEqual(asked, ['stop', 'start /models/b.gguf'])
ok('the one that runs stops first: both may not fit')

begin()
const first = server().runModel('/models/a.gguf')
assert.ok(server().busy, 'it is on its way from the first moment')
await Promise.all([first, server().runModel('/models/b.gguf')])
assert.deepEqual(asked, ['start /models/a.gguf'])
ok('a second pick waits its turn')

begin({ phase: 'ready', pid: 3 })
cannotStop = true
await server().runModel('/models/b.gguf')
assert.deepEqual([asked, server().error, server().busy], [['stop'], 'It does not stop.', false])
ok('if that one does not stop, nothing is started beside it')

const list = [model('old', { lastUsedAt: 1 }), model('mmproj', { isProjector: true }), model('new', { mtimeMs: 9 }), model('bert', { hasChatTemplate: false }), model('last', { lastUsedAt: 5 }), model('broken', { error: 'cut short' })]
assert.deepEqual(chatModels(list).map((m) => m.name), ['last', 'old', 'new'])
assert.equal(list[0]!.name, 'old')
ok('the list has what can chat, the last used first')

console.log(`\n${n} assertions passed`)
