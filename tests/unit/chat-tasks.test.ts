/**
 * One chat, one task at a time: what is sent, what is saved, what Stop stops.
 *
 * The real store against a bridge and a model that answer when the test says
 * so, because each of these went wrong only when something else happened while
 * a save, a model or a tool was still on its way.
 */
import assert from 'node:assert/strict'
import { chatDay } from '@shared/chatDay.js'
import type { ChatMessageView, ConversationView, ServedModel, ServerStatus, ToolDefinition } from '@shared/types.js'
import { DEFAULT_LAUNCH_CONFIG } from '@shared/types.js'
import { mcpDecisions } from '@shared/mcpConfirm.js'
import { useChatStore } from '../../src/renderer/src/state/chatStore.js'
import { useServerStore } from '../../src/renderer/src/state/serverStore.js'
import { createLlamaMock } from '../../src/renderer/src/tauri/llamaMock.js'

type Request = { messages: Array<{ role: string; content: string }>; tools?: unknown[]; id_slot?: number }
type Call = { id: string; name: string; args?: unknown }
type Answer = { text?: string; calls?: Call[] }

const bridge = createLlamaMock()
Object.assign(globalThis, { window: { llama: bridge } })
const store = useChatStore.getState

const status: ServerStatus = {
  ...(await bridge.server.status()), phase: 'ready', pid: 1, port: 18080, apiKey: null,
  config: { ...DEFAULT_LAUNCH_CONFIG, modelPath: '/models/mock.gguf' }, contextPerSlot: 1000, supportsTools: true
}
const served: ServedModel = {
  id: 'mock', modelPath: '/models/mock.gguf', state: 'loaded', contextPerSlot: 1000, supportsTools: true, modalities: null
}
const tool = (name: string, source: 'builtin' | 'mcp'): ToolDefinition => ({
  name, label: name, source, description: name, parameters: { type: 'object', properties: {} }
})

const gate = (): { wait: Promise<void>; open: () => void } => {
  let open = (): void => {}
  const wait = new Promise<void>((done) => (open = done))
  return { wait, open }
}
const settle = async (): Promise<void> => {
  for (let i = 0; i < 5; i++) await new Promise((done) => setTimeout(done, 0))
}
const within = <T,>(work: Promise<T>, what: string): Promise<T> =>
  Promise.race([work, new Promise<T>((_, fail) => setTimeout(() => fail(new Error(`${what} never finished`)), 1500))])

let chats = 0
let requests: Request[] = []
let ran: string[] = []
let disk = new Map<string, ConversationView>()
/** What the model does with each request. */
let model: (request: Request, nth: number, signal: AbortSignal) => Promise<Answer>

globalThis.fetch = async (_url, init) => {
  const request = JSON.parse(String(init?.body)) as Request
  requests.push(request)
  const signal = init!.signal!
  const stopped = new Promise<never>((_, fail) => {
    const stop = (): void => fail(new DOMException('stopped', 'AbortError'))
    if (signal.aborted) stop()
    else signal.addEventListener('abort', stop)
  })
  stopped.catch(() => {})
  const answer = await Promise.race([model(request, requests.length, signal), stopped])
  const delta = {
    ...(answer.text ? { content: answer.text } : {}),
    ...(answer.calls
      ? { tool_calls: answer.calls.map((c, index) => ({ index, id: c.id, function: { name: c.name, arguments: JSON.stringify(c.args ?? {}) } })) }
      : {})
  }
  const chunk = JSON.stringify({ model: 'mock', choices: [{ delta, finish_reason: 'stop' }] })
  return new Response(`data: ${chunk}\n\ndata: [DONE]\n\n`, { status: 200 })
}

/** What was asked in the newest message, without the day a chat from before is told with it. */
const asked = (request: Request): string => String(request.messages.at(-1)!.content).replace(/\n\n\[Today is [^\]]*\]/, '')

const say = (role: 'user' | 'assistant', content: string): ChatMessageView => ({ id: `${role}:${content}`, role, content, createdAt: 1 })

/** A fresh chat on screen, with everything answering at once. */
function start(extra: Partial<ConversationView> = {}): string {
  const id = `aaaaaaaa-0000-4000-8000-${String(++chats).padStart(12, '0')}`
  const conversation: ConversationView = {
    id, title: 'Chat', createdAt: 1, updatedAt: 1, messages: [], systemPrompt: '', tools: [], autoCompact: false, compaction: null,
    settings: { temperature: 0.8, topP: 0.95, topK: 40, minP: 0.05, repeatPenalty: 1.1, maxTokens: -1 }, ...extra
  }
  requests = []
  ran = []
  disk = new Map([[id, structuredClone(conversation)]])
  model = async () => ({ text: 'Fine.' })
  bridge.server.ensureModel = async () => served
  bridge.server.status = async () => status
  bridge.slots.prepare = async () => ({ slot: 0, restored: null })
  bridge.chat.save = async (value) => {
    const saved = { ...structuredClone(value), updatedAt: value.updatedAt + 1 }
    disk.set(value.id, saved)
    return saved
  }
  bridge.chat.get = async (wanted) => structuredClone(disk.get(wanted) ?? null)
  bridge.chat.list = async () => [...disk.values()].map((c) => ({ id: c.id, title: c.title, createdAt: 1, updatedAt: c.updatedAt, messageCount: c.messages.length }) as never)
  bridge.chat.remove = async (gone) => { disk.delete(gone) }
  bridge.tools.run = async (name) => {
    ran.push(name)
    return { ok: true, summary: name, content: `${name} result` }
  }
  useServerStore.setState({ status })
  useChatStore.setState({
    activeId: id, byId: { [id]: conversation }, conversations: [], streams: {}, compacting: {}, error: null,
    availableTools: [tool('web_search', 'builtin'), tool('fetch_page', 'builtin'), tool('notes__add', 'mcp')]
  })
  return id
}
const chat = (id: string): ConversationView => store().byId[id]!
const said = (id: string): string[] => chat(id).messages.map((m) => m.content)
const calls = (id: string) => chat(id).messages.flatMap((m) => m.toolCalls ?? [])

let passed = 0
const failures: string[] = []
async function check(what: string, body: () => Promise<void>): Promise<void> {
  try {
    await within(body(), what)
    passed++
    console.log('  ok', what)
  } catch (err) {
    failures.push(what)
    console.log(`  FAIL ${what}: ${(err as Error).message.split('\n').slice(0, 12).join(' | ')}`)
  }
}

console.log('one reply at a time')
await check('a second send while the first is being saved is not a second reply', async () => {
  const id = start()
  await Promise.all([store().send('one'), store().send('two')])
  assert.equal(requests.length, 1)
  assert.deepEqual(said(id), ['one', 'Fine.'])
})
await check('regenerating twice asks once', async () => {
  const id = start({ messages: [say('user', 'q'), say('assistant', 'old')] })
  await Promise.all([store().regenerate(), store().regenerate()])
  assert.equal(requests.length, 1)
  assert.deepEqual(said(id), ['q', 'Fine.'])
})
await check('editing a message mid-reply replaces the reply, and Stop still works on the new one', async () => {
  const id = start()
  model = () => new Promise(() => {})
  const first = store().send('old wording')
  await settle()
  const edit = store().editUserMessage(chat(id).messages[0]!.id, 'new wording')
  await settle()
  assert.equal(requests.length, 2)
  assert.equal(asked(requests[1]!), 'new wording')
  assert.ok(String(requests[1]!.messages[0]!.content).endsWith(`This chat began on ${chatDay()}.`))
  assert.ok(store().streams[id], 'the new reply can be stopped')
  store().stop(id)
  await Promise.all([first, edit])
  assert.deepEqual(said(id), ['new wording'])
  assert.deepEqual(store().streams, {})
})

console.log('\nsaving')
await check('a slow save does not put an older chat back', async () => {
  const id = start()
  const slow = gate()
  const save = bridge.chat.save
  let saves = 0
  bridge.chat.save = async (value) => {
    if (++saves === 1) await slow.wait
    return save(value)
  }
  const first = store().setSystemPrompt('first')
  const second = store().setSystemPrompt('second')
  await settle()
  slow.open()
  await Promise.all([first, second])
  assert.equal(chat(id).systemPrompt, 'second')
  assert.equal(disk.get(id)!.systemPrompt, 'second')
})
await check('a change made while the model loads is kept', async () => {
  const id = start({ messages: [say('user', 'a'), say('assistant', 'b')] })
  const loading = gate()
  bridge.server.ensureModel = async () => { await loading.wait; return served }
  const sent = store().send('c')
  await settle()
  await store().deleteMessage('user:a')
  await store().setSystemPrompt('be brief')
  loading.open()
  await sent
  assert.deepEqual(said(id), ['b', 'c', 'Fine.'])
  assert.equal(chat(id).systemPrompt, 'be brief')
  assert.ok(!JSON.stringify(requests[0]).includes('"a"'))
})
await check('a deleted chat is not saved again by its unfinished reply', async () => {
  const id = start()
  model = () => new Promise(() => {})
  const remove = bridge.chat.remove
  bridge.chat.remove = async (gone) => { await remove(gone); await settle() }
  bridge.chat.create = async () => ({ ...structuredClone(disk.get(id) ?? chat(id) ?? ({} as ConversationView)), id: 'bbbbbbbb-0000-4000-8000-000000000001', messages: [] })
  const sent = store().send('forget this')
  await settle()
  await store().remove(id)
  await sent
  await settle()
  assert.equal(disk.has(id), false)
  assert.equal(store().byId[id], undefined)
})

console.log('\ntools that are switched off')
await check('a call to a tool that is off is not run', async () => {
  const id = start({ tools: ['fetch_page'] })
  model = async (_r, nth) => (nth === 1 ? { calls: [{ id: 'c1', name: 'web_search' }, { id: 'c2', name: 'fetch_page' }] } : { text: 'Done.' })
  await store().send('go')
  assert.deepEqual(ran, ['fetch_page'])
  assert.equal(calls(id)[0]!.ok, false)
  assert.equal(said(id).at(-1), 'Done.')
})
await check('nor does an MCP tool that is off ask to be allowed', async () => {
  const id = start()
  model = async (_r, nth) => (nth === 1 ? { calls: [{ id: 'c1', name: 'notes__add' }] } : { text: 'Done.' })
  await store().send('go')
  assert.deepEqual(ran, [])
  assert.equal(calls(id)[0]!.awaiting ?? false, false)
})
await check('nor any tool when the reply has a fixed format', async () => {
  start({ tools: ['web_search'], output: { mode: 'json', schema: '{"type":"object"}', grammar: '' } } as Partial<ConversationView>)
  model = async (_r, nth) => (nth === 1 ? { calls: [{ id: 'c1', name: 'web_search' }] } : { text: '{}' })
  await store().send('go')
  assert.deepEqual(ran, [])
})
await check('a call id used again in a later round keeps its own result', async () => {
  const id = start({ tools: ['web_search', 'fetch_page'] })
  model = async (_r, nth) =>
    nth === 1 ? { calls: [{ id: 'call_0', name: 'web_search' }] } : nth === 2 ? { calls: [{ id: 'call_0', name: 'fetch_page' }] } : { text: 'Done.' }
  await store().send('go')
  assert.deepEqual(calls(id).map((c) => c.content), ['web_search result', 'fetch_page result'])
})

console.log('\nwriting files')
await check('a new chat offers it, and the file stays in the chat', async () => {
  const id = start({ tools: ['create_file'] })
  useChatStore.setState({ availableTools: [tool('create_file', 'builtin')] })
  const seen: Array<string | undefined> = []
  const stop = useChatStore.subscribe((s) => seen.push(s.byId[id]?.messages.at(-1)?.toolCalls?.at(-1)?.id))
  model = async (_request, nth) => nth === 1 ? { calls: [{ id: 'c1', name: 'create_file', args: { name: 'a.md', content: '# A' } }] } : { text: 'It holds A.' }
  await store().send('write it in a file')
  stop()
  assert.deepEqual(ran, ['create_file'])
  assert.ok(seen.includes('starting-0-0'), 'it is shown while it is being written')
  assert.deepEqual(calls(id).map((c) => [c.id, c.ok, c.argumentsJson]), [['c1', true, '{"name":"a.md","content":"# A"}']])
  assert.deepEqual(disk.get(id)!.messages.at(-1)!.content, 'It holds A.')
})
await check('a model that cannot call tools is not offered it', async () => {
  start({ tools: ['create_file'] })
  useChatStore.setState({ availableTools: [tool('create_file', 'builtin')] })
  bridge.server.ensureModel = async () => ({ ...served, supportsTools: false })
  await store().send('hello')
  assert.equal(requests[0]!.tools, undefined)
})

console.log('\nsearching because the person asked')
await check('Search stops the reply, searches, and leaves the chat as it was set', async () => {
  const id = start()
  model = async (_request, nth, signal) => {
    if (nth === 1) await new Promise((_, fail) => signal.addEventListener('abort', () => fail(new DOMException('stopped', 'AbortError'))))
    return nth === 2 ? { calls: [{ id: 's1', name: 'web_search', args: { query: 'UNO Q' } }] } : { text: 'Found.' }
  }
  const first = store().send('Arduino UNO Q ideas')
  await settle()
  await store().searchAndAnswer()
  await first
  assert.deepEqual(said(id), ['Arduino UNO Q ideas', 'Found.'])
  assert.deepEqual(ran, ['web_search'])
  assert.match(asked(requests[1]!), /^Arduino UNO Q ideas\n\n\[The user asked for a web search/)
  assert.deepEqual([requests[0]!.tools, requests[1]!.tools?.length, chat(id).tools], [undefined, 1, []])
})
await check('a model that answers without searching has the search made for it, once', async () => {
  const id = start()
  model = async () => ({ text: 'From memory.' })
  await store().send('Arduino  UNO Q ideas', undefined, true)
  assert.equal(requests.length, 2)
  assert.deepEqual(calls(id).map((c) => c.argumentsJson), ['{"query":"Arduino UNO Q ideas"}'])
  assert.equal(said(id).length, 2)
})
await check('Search while offline says so and stops nothing', async () => {
  const id = start({ messages: [say('user', 'q'), say('assistant', 'old')] })
  const get = bridge.network.get
  bridge.network.get = async () => ({ ...(await get()), offline: true })
  await store().searchAndAnswer()
  bridge.network.get = get
  assert.match(store().error ?? '', /offline/)
  assert.deepEqual([said(id), requests.length], [['q', 'old'], 0])
})

console.log('\nweb search on Auto')
const searchesOnce = async (_request: Request, nth: number): Promise<Answer> =>
  nth === 1 ? { calls: [{ id: 's1', name: 'web_search', args: { query: 'q' } }] } : { text: 'Answer.' }
await check('a message that needs it is sent with the nudge, and the search says why', async () => {
  const id = start({ tools: ['web_search:auto'] })
  model = searchesOnce
  await store().send('Arduino UNO Q ideas')
  assert.match(requests[0]!.messages.at(-1)!.content, /Call web_search before you answer/)
  assert.equal(requests[0]!.tools?.length, 2)
  assert.deepEqual(ran, ['web_search'])
  assert.match(calls(id)[0]!.reason ?? '', /version or model/)
  assert.equal(said(id)[0], 'Arduino UNO Q ideas')
})
await check('a message that does not is left alone, and a search the model tries is not sent', async () => {
  const id = start({ tools: ['web_search:auto'] })
  model = searchesOnce
  await store().send('Who was Napoleon?')
  assert.equal(asked(requests[0]!), 'Who was Napoleon?')
  assert.equal(requests[0]!.tools?.length, 2)
  assert.deepEqual([ran, calls(id).map((c) => c.ok)], [[], [false]])
})
await check('after a question on a one-slot server the request names no slot, so the chat is found in memory', async () => {
  const config = { ...status.config!, parallel: 1 }
  start({ tools: ['web_search:auto'] })
  bridge.server.status = async () => ({ ...status, config })
  await store().send('Who was Napoleon?')
  assert.equal(requests[0]!.id_slot, undefined)
  start()
  bridge.server.status = async () => ({ ...status, config })
  await store().send('Who was Napoleon?')
  assert.equal(requests[0]!.id_slot, 0)
})
await check('when the question cannot be put, the model decides', async () => {
  start({ tools: ['web_search:auto'] })
  const ask = bridge.chat.ask
  bridge.chat.ask = async () => { throw new Error('busy') }
  model = searchesOnce
  await store().send('Who was Napoleon?')
  bridge.chat.ask = ask
  assert.deepEqual(ran, ['web_search'])
})
await check('the Search button searches whatever Auto thinks', async () => {
  start({ tools: ['web_search:auto'] })
  model = searchesOnce
  await store().send('Who was Napoleon?', undefined, true)
  assert.deepEqual(ran, ['web_search'])
})

console.log('\nStop')
await check('Stop during the first of two tools ends the reply without the second', async () => {
  const id = start({ tools: ['web_search', 'fetch_page'] })
  model = async () => ({ calls: [{ id: 'c1', name: 'web_search' }, { id: 'c2', name: 'fetch_page' }] })
  const slow = gate()
  bridge.tools.run = async (name) => { ran.push(name); await slow.wait; return { ok: true, summary: name, content: 'late' } }
  const sent = store().send('go')
  await settle()
  store().stop(id)
  // Not after the tool: the search may take many seconds to come back.
  await within(sent, 'the stopped reply')
  slow.open()
  await settle()
  assert.deepEqual(ran, ['web_search'])
  assert.equal(requests.length, 1)
  assert.deepEqual(calls(id).map((c) => c.ok), [false, false])
  assert.equal(chat(id).messages.at(-1)!.stopped, true)
})
await check('Stop while a tool waits to be allowed does not run it later', async () => {
  const id = start({ tools: ['notes__add'] })
  model = async () => ({ calls: [{ id: 'c1', name: 'notes__add' }] })
  const sent = store().send('go')
  await settle()
  store().stop(id)
  await sent
  mcpDecisions.decide('c1', true)
  await settle()
  assert.deepEqual(ran, [])
})
await check('Stop while the model loads sends nothing', async () => {
  const id = start()
  const loading = gate()
  bridge.server.ensureModel = async () => { await loading.wait; return served }
  const sent = store().send('never mind')
  await settle()
  assert.ok(store().streams[id], 'there is something to stop')
  store().stop(id)
  await within(sent, 'the stopped send')
  loading.open()
  await settle()
  assert.equal(requests.length, 0)
  assert.deepEqual(said(id), ['never mind'])
  assert.equal(store().error, null)
})

console.log('\nsummaries')
const long = 'x'.repeat(600)
const history = (): ChatMessageView[] =>
  Array.from({ length: 8 }, (_, i) => say(i % 2 ? 'assistant' : 'user', i === 2 ? `the secret word is plover ${long}` : `turn ${i} ${long}`))
const summarised = (): Partial<ConversationView> => {
  const messages = history()
  return { messages, compaction: { summary: 'They said the secret word is plover.', throughMessageId: messages[3]!.id, userMessages: ['the secret word is plover'], messageCount: 4, at: 1 } }
}
await check('deleting a summarised message takes it out of what is sent', async () => {
  const id = start(summarised())
  await store().deleteMessage(chat(id).messages[2]!.id)
  await store().send('what was the word?')
  assert.ok(!JSON.stringify(requests).includes('plover'))
  assert.equal(disk.get(id)!.compaction, null)
})
await check('deleting a later message keeps the summary', async () => {
  const id = start(summarised())
  await store().deleteMessage(chat(id).messages[6]!.id)
  assert.ok(chat(id).compaction)
})
await check('editing a summarised message drops the summary and asks the new question', async () => {
  const id = start(summarised())
  await store().editUserMessage(chat(id).messages[2]!.id, 'a different question')
  assert.ok(!JSON.stringify(requests).includes('plover'))
  assert.equal(asked(requests[0]!), 'a different question')
  assert.equal(chat(id).compaction, null)
})
await check('a chat saved with a deleted message still in its summary is repaired when opened', async () => {
  const id = start(summarised())
  const stored = disk.get(id)!
  stored.messages.splice(2, 1)
  useChatStore.setState({ byId: {}, activeId: null })
  await store().open(id)
  await store().send('what was the word?')
  assert.ok(!JSON.stringify(requests).includes('plover'))
})
await check('a summary being written when its message is deleted is thrown away', async () => {
  const id = start({ messages: history() })
  const writing = gate()
  model = async () => { await writing.wait; return { text: JSON.stringify({ constraints: ['the secret word is plover'], decisions: [], rejected: [], artifacts: [], openQuestions: [] }) } }
  const compacting = store().compact(id)
  await settle()
  assert.ok(requests.length > 0, 'a summary is being written')
  await store().deleteMessage(chat(id).messages[2]!.id)
  writing.open()
  await compacting
  assert.equal(chat(id).compaction, null)
  assert.equal(store().error, null)
})
await check('and kept when nothing it covers changed', async () => {
  const id = start({ messages: history() })
  const writing = gate()
  model = async () => { await writing.wait; return { text: JSON.stringify({ constraints: ['the secret word is plover'], decisions: [], rejected: [], artifacts: [], openQuestions: [] }) } }
  const compacting = store().compact(id)
  await settle()
  await store().setSystemPrompt('be brief')
  writing.open()
  await compacting
  assert.ok(chat(id).compaction?.summary.includes('plover'))
  assert.equal(chat(id).systemPrompt, 'be brief')
})
await check('Stop also ends the summary a send is waiting for', async () => {
  const id = start({ messages: history(), autoCompact: true })
  model = () => new Promise(() => {})
  const sent = store().send('next')
  await settle()
  assert.ok(store().compacting[id])
  store().stop(id)
  await within(sent, 'the stopped send')
  await settle()
  assert.deepEqual(store().compacting, {})
  assert.equal(chat(id).compaction, null)
  assert.equal(store().error, null)
  assert.equal(said(id).at(-1), 'next')
})

console.log(`\n${passed} assertions passed`)
if (failures.length) {
  console.log(`${failures.length} failed`)
  process.exit(1)
}
process.exit(0)
