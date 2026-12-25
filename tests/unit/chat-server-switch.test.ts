import assert from 'node:assert/strict'
import type { ConversationView, ServedModel, ServerStatus } from '@shared/types.js'
import { DEFAULT_LAUNCH_CONFIG } from '@shared/types.js'
import { useChatStore } from '../../src/renderer/src/state/chatStore.js'
import { useServerStore } from '../../src/renderer/src/state/serverStore.js'
import { createLlamaMock } from '../../src/renderer/src/tauri/llamaMock.js'

const bridge = createLlamaMock()
const oldStatus: ServerStatus = {
  ...(await bridge.server.status()), phase: 'ready', pid: 100, port: 18080,
  apiKey: 'old-key', config: { ...DEFAULT_LAUNCH_CONFIG, modelPath: '/models/mock.gguf' },
  contextPerSlot: 8192
}
const newStatus: ServerStatus = { ...oldStatus, pid: 200, port: 28080, apiKey: 'new-key' }
const served: ServedModel = {
  id: 'mock', modelPath: '/models/mock.gguf', state: 'loaded',
  contextPerSlot: 8192, supportsTools: true, modalities: null
}
const id = 'aaaaaaaa-0000-4000-8000-000000000001'
const conversation: ConversationView = {
  id, title: 'New chat', createdAt: 1, updatedAt: 1, messages: [],
  systemPrompt: '', tools: [], autoCompact: false, compaction: null,
  settings: { temperature: 0.8, topP: 0.95, topK: 40, minP: 0.05, repeatPenalty: 1.1, maxTokens: -1 }
}
let entered = false
let statusReads = 0
let placementCalls = 0
let fetches = 0
let requestedUrl = ''
let auth = ''
let requestBody: Record<string, unknown> = {}
// A Coding edit left the renderer showing the old launch. Preparing Chat
// may switch Auto speculation and relaunch on another port with a new key.
// Status events can arrive after the invocation returns.
bridge.server.ensureModel = async () => {
  entered = true
  return served
}
bridge.server.status = async () => {
  statusReads++
  assert.equal(entered, true)
  return newStatus
}
bridge.slots.prepare = async () => {
  placementCalls++
  assert.equal(statusReads, 1)
  return { slot: 0, restored: null }
}
bridge.chat.save = async (value) => value
bridge.chat.list = async () => []
Object.assign(globalThis, { window: { llama: bridge } })
useServerStore.setState({ status: oldStatus })
useChatStore.setState({ activeId: id, byId: { [id]: conversation }, conversations: [], streams: {}, error: null })
const originalFetch = globalThis.fetch
globalThis.fetch = async (input, init) => {
  fetches++
  requestedUrl = String(input)
  auth = new Headers(init?.headers).get('Authorization') ?? ''
  requestBody = JSON.parse(String(init?.body))
  const chunk = JSON.stringify({ choices: [{ delta: { content: 'Chat is back.' }, finish_reason: 'stop' }], model: 'mock' })
  return new Response(`data: ${chunk}\n\ndata: [DONE]\n\n`, {
    status: 200, headers: { 'Content-Type': 'text/event-stream' }
  })
}
try {
  await useChatStore.getState().send('Hello after Coding')
  assert.equal(fetches, 1)
  assert.equal(requestedUrl, 'http://127.0.0.1:28080/v1/chat/completions')
  assert.equal(auth, 'Bearer new-key')
  assert.equal(requestBody.id_slot, 0)
  assert.equal(requestBody.model, 'mock')
  assert.equal(placementCalls, 1)
  assert.equal(useChatStore.getState().byId[id]!.messages.at(-1)?.content, 'Chat is back.')
  assert.equal(useChatStore.getState().error, null)
  assert.deepEqual(useChatStore.getState().streams, {})
} finally {
  globalThis.fetch = originalFetch
}
console.log('11 assertions passed')
