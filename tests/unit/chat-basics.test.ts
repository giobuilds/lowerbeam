import assert from 'node:assert/strict'
import { conversationMarkdown, exportFileName, matchConversation } from '@shared/chatExport.js'
import type { ConversationView } from '@shared/types.js'

let n = 0; const ok = (m: string) => { n++; console.log('  ok', m) }

const msg = (role: 'user' | 'assistant' | 'system', content: string, extra: object = {}) => ({ id: crypto.randomUUID(), role, content, createdAt: 0, ...extra })
const convo: ConversationView = {
  id: crypto.randomUUID(), title: 'Rivers and haiku', createdAt: Date.UTC(2026, 9, 2, 18, 5), updatedAt: 0,
  systemPrompt: 'Answer briefly.\nUse British spelling.', tools: [], settings: { temperature: 0.8, topP: 0.95, topK: 40, minP: 0.05, repeatPenalty: 1.1, maxTokens: -1 },
  compaction: null, autoCompact: true,
  messages: [
    msg('system', 'internal'),
    msg('user', 'Write a haiku about the river Thames.', { images: ['data:image/png;base64,AAAA'] }),
    msg('assistant', 'Grey water turning\nunder bridges, slow and old —\nLondon breathes the tide.', { model: 'ornith-9b', reasoning: 'Five, seven, five.', toolCalls: [{ id: 't', name: 'web_search', argumentsJson: '{}', summary: 'Searched "Thames" — 5 results' }] }),
    msg('assistant', 'And anoth', { stopped: true })
  ]
} as unknown as ConversationView

console.log('a conversation exports as Markdown a person can read')
{
  const md = conversationMarkdown(convo)
  assert.ok(md.startsWith('# Rivers and haiku\n')); assert.match(md, /2026-10-02 18:05 UTC/); ok('titled and dated')
  assert.ok(md.includes('> Answer briefly.\n> Use British spelling.')); ok('the system prompt quoted')
  assert.ok(md.includes('## You') && md.includes('## Model (ornith-9b)')); ok('who said what, and with which model')
  assert.ok(!md.includes('internal')); ok('system messages are not part of the transcript')
  assert.ok(md.includes('*[1 image attached]*') && !md.includes('base64')); ok('images are noted, not embedded')
  assert.ok(md.includes('<details><summary>Reasoning</summary>') && md.includes('- `web_search`: Searched "Thames" — 5 results')); ok('reasoning collapsed, tool calls one line each')
  assert.ok(md.includes('*[stopped before the end]*')); ok('a cut-off reply says so')
  assert.equal(exportFileName('A/B: "notes"?', 'md'), 'A B notes.md'); assert.equal(exportFileName('   ', 'json'), 'conversation.json'); ok('the file name is safe and never empty')
}

console.log('\nsearch matches every word, in titles and messages')
{
  assert.deepEqual(matchConversation(convo, 'HAIKU rivers'), { where: 'title', snippet: 'Rivers and haiku' }); ok('the title, in any case and order')
  const hit = matchConversation(convo, 'bridges tide')!
  assert.equal(hit.where, 'message'); assert.match(hit.snippet, /bridges/); ok('a message, with the stretch around the first word')
  assert.equal(matchConversation(convo, 'bridges volcano'), null); ok('every word has to be somewhere')
  assert.equal(matchConversation(convo, 'internal'), null); ok('system messages are not searched')
  assert.equal(matchConversation(convo, '   '), null); ok('an empty query matches nothing')
}

console.log(`\n${n} assertions passed`)
