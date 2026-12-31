import assert from 'node:assert/strict'
import { chatDay } from '@shared/chatDay.js'
import { projectConversation } from '@context/project.js'
import type { ChatMessageView, ConversationView } from '@shared/types.js'

let n = 0
const ok = (m: string): void => { n++; console.log('  ok', m) }

console.log('the day is the one where the person is')
const late = new Date('2026-12-31T23:30:00Z')
assert.equal(chatDay(late, 'Europe/London'), 'Thursday 31 December 2026, time zone Europe/London')
assert.equal(chatDay(late, 'Asia/Tokyo'), 'Friday 1 January 2027, time zone Asia/Tokyo'); ok('a new year has begun in Tokyo')
assert.match(chatDay(), /^\w+ \d{1,2} \w+ \d{4}, time zone \S+$/); ok('no clock time, which would change')

const THU = 'Thursday 31 December 2026, time zone Europe/London'
const FRI = 'Friday 1 January 2027, time zone Europe/London'
const user = (id: string, day?: string): ChatMessageView => ({ id, role: 'user', content: id, createdAt: 1, ...(day ? { day } : {}) })
const reply = (id: string): ChatMessageView => ({ id, role: 'assistant', content: id, createdAt: 1 })
const chat = (messages: ChatMessageView[], extra: Partial<ConversationView> = {}): ConversationView => ({
  id: 'c', title: 't', createdAt: 0, updatedAt: 0, systemPrompt: 'Be brief.', messages, tools: [], autoCompact: false, compaction: null,
  settings: { temperature: 0.8, topP: 0.95, topK: 40, minP: 0.05, repeatPenalty: 1.1, maxTokens: -1 }, ...extra
})
const sent = (c: ConversationView): string[] => projectConversation(c).map((t) => t.content)

console.log('\nthe model is told when the chat began, and with a message on another day')
const messages = [user('one', THU), reply('a'), user('two', THU), reply('b'), user('three', FRI), reply('c'), user('four', FRI)]
const START = `Be brief.\n\nThis chat began on ${THU}.`
assert.deepEqual(sent(chat(messages)), [START, 'one', 'a', 'two', 'b', `three\n\n[Today is ${FRI}.]`, 'c', 'four']); ok('not with every message')
assert.equal(sent(chat(messages, { systemPrompt: '' }))[0], `This chat began on ${THU}.`); ok('also in a chat without instructions')

console.log('\nwhat was sent stays as it was, so it stays cached')
for (let i = 1; i < messages.length; i += 2) {
  const before = sent(chat(messages.slice(0, i)))
  assert.deepEqual(sent(chat(messages)).slice(0, before.length), before)
}
ok('each request starts with the one before')

console.log('\na summary does not take the day with it')
const compacted = (throughMessageId: string): string[] =>
  sent(chat(messages, { compaction: { summary: 's', throughMessageId, messageCount: 2, userMessages: ['one'], at: 1 } as unknown as ConversationView['compaction'] }))
assert.deepEqual([compacted('a')[0], ...compacted('a').slice(2, 4)], [START, 'two', 'b'])
assert.equal(compacted('c').at(-1), `four\n\n[Today is ${FRI}.]`); ok('the first message after it says the new day once more')

console.log('\na chat from before this is told with the next message, and its start does not change')
assert.deepEqual(sent(chat([user('old'), reply('a'), user('new', FRI)])), ['Be brief.', 'old', 'a', `new\n\n[Today is ${FRI}.]`]); ok('the old messages say nothing')
assert.equal(projectConversation(chat([user('old'), reply('a'), { ...user('', FRI), images: ['data:'] }])).at(-1)!.content, `[Today is ${FRI}.]`); ok('an image on its own')

console.log(`\n${n} assertions passed`)
