import assert from 'node:assert/strict'
import type { ConversationView, ToolDefinition } from '@shared/types.js'
import { useChatStore } from '../../src/renderer/src/state/chatStore.js'
import { createLlamaMock } from '../../src/renderer/src/tauri/llamaMock.js'

const bridge = createLlamaMock()
Object.assign(globalThis, { window: { llama: bridge } })
const store = useChatStore
const settled = (): Promise<void> => new Promise((done) => setTimeout(done, 5))
const tool = (name: string): ToolDefinition => ({ name, label: name, description: '', parameters: {}, leavesMachine: false })
const names = (): string[] => store.getState().availableTools.map((one) => one.name)
const chat = (id: string, tools: string[] = []): ConversationView => ({
  id, title: 'New chat', createdAt: 1, updatedAt: 1, messages: [], systemPrompt: '', tools, autoCompact: false, compaction: null,
  settings: { temperature: 0.8, topP: 0.95, topK: 40, minP: 0.05, repeatPenalty: 1.1, maxTokens: -1 }
})
let assertions = 0
const ok = (what: string): void => {
  assertions++
  console.log('  ok', what)
}

// An MCP server can become ready at any moment while the app opens.
const asked: string[] = []
bridge.chat.list = async () => (asked.push('chats'), [])
bridge.tools.list = async () => (asked.push('tools'), [])
bridge.mcp.onChanged = () => (asked.push('listens'), () => {})
await store.getState().load()
assert.ok(asked.indexOf('listens') < asked.indexOf('chats') && asked.includes('tools'), asked.join())
ok('listens for changes of the tools before it asks for them')

const answers: ((tools: ToolDefinition[]) => void)[] = []
bridge.tools.list = () => new Promise((answer) => answers.push(answer))
const first = store.getState().loadTools()
const second = store.getState().loadTools()
answers[1]!([tool('calculate'), tool('notes__add')])
answers[0]!([tool('calculate')])
await Promise.all([first, second])
assert.deepEqual(names(), ['calculate', 'notes__add'])
ok('an older list that comes in late does not replace a newer one')

// A new chat is a file first. What is pressed meanwhile is meant for it.
const during = async (act: () => Promise<void>): Promise<{ old: ConversationView; made: ConversationView }> => {
  store.setState({ activeId: 'old', byId: { old: chat('old') }, streams: {} })
  let made = (_: ConversationView): void => {}
  bridge.chat.create = () => new Promise((done) => (made = done))
  bridge.chat.save = async (value) => value
  const creating = store.getState().create()
  const acting = act()
  await settled()
  made(chat('new'))
  await Promise.all([creating, acting])
  const { byId } = store.getState()
  return { old: byId['old']!, made: byId['new']! }
}
const press = async (act: () => Promise<void>): Promise<{ old: string[]; made: string[] }> => {
  const { old, made } = await during(act)
  return { old: old.tools ?? [], made: made.tools ?? [] }
}
assert.deepEqual(await press(() => store.getState().toggleServer('notes')), { old: [], made: ['notes__add'] })
assert.deepEqual(await press(() => store.getState().toggleTool('calculate')), { old: [], made: ['calculate'] })
const searching = await press(() => store.getState().setSearchMode('on'))
assert.ok(searching.old.length === 0 && searching.made.includes('web_search'), JSON.stringify(searching))
ok('a tool switched on while a chat is being made is on in that chat')

const sent = await during(() => store.getState().send('hello'))
assert.deepEqual([sent.old.messages.length, sent.made.messages[0]?.content], [0, 'hello'])
ok('a message sent while a chat is being made is in that chat')

console.log(`${assertions} assertions passed`)
