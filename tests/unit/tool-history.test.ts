import assert from 'node:assert/strict'
import { projectConversation as buildTurns } from '@context/project.js'
import type { ConversationView } from '@shared/types.js'

let n = 0
const ok = (m: string): void => { n++; console.log('  ok', m) }
const approxTokens = (turns: { content: string }[]): number =>
  Math.ceil(turns.reduce((t, x) => t + x.content.length, 0) / 4)

/** A fetched page, at the size one really is. */
const PAGE = 'Extracted page text. '.repeat(260) // ~5.5k chars, ~1.3k tokens

function conversationWith(rounds: number): ConversationView {
  const messages = []
  for (let i = 0; i < rounds; i++) {
    messages.push({ id: `u${i}`, role: 'user' as const, content: `question ${i}`, createdAt: i })
    messages.push({
      id: `a${i}`,
      role: 'assistant' as const,
      content: `answer ${i}`,
      createdAt: i,
      toolCalls: [
        {
          id: `c${i}`,
          name: 'fetch_page',
          argumentsJson: '{"url":"https://example.com"}',
          summary: `Read example.com`,
          ok: true,
          content: PAGE,
          approxTokens: Math.ceil(PAGE.length / 4)
        }
      ]
    })
  }
  return {
    id: 'c', title: 't', createdAt: 0, updatedAt: 0, systemPrompt: '', messages,
    settings: { temperature: 0.8, topP: 0.95, topK: 40, minP: 0.05, repeatPenalty: 1.1, maxTokens: -1 }
  }
}

console.log('the newest tool result is sent in full')
const one0 = (): ConversationView => conversationWith(1)
const one = buildTurns({ ...one0(), messages: [...one0().messages, { id: 'next', role: 'user', content: 'more', createdAt: 9 }] })
assert.ok(one.some((t) => t.content.includes('Extracted page text')))
ok('the model can still read what was just fetched')

console.log('older results are replaced by their summary')
const five = conversationWith(5)
five.messages.push({ id: 'next', role: 'user', content: 'more', createdAt: 9 })
const turns = buildTurns(five, undefined, new Set(['fetch_page']))
const full = turns.filter((t) => t.content.includes('Extracted page text')).length
assert.equal(full, 1, `${full} turns still carry full page text`)
ok('exactly one turn carries page text, however many rounds happened')
assert.equal(turns.filter((t) => t.content.includes('Read example.com')).length, 4)
assert.equal(turns.filter((t) => t.toolCalls).length, 1)
ok('older rounds are recorded by their summary, the newest by its call')
assert.ok(buildTurns(five).slice(0, -1).every((t) => !t.content.includes('Read example.com')))
ok('except while the tool is off')

console.log('what that saves')
const compacted = approxTokens(turns)
const naive = approxTokens(
  five.messages.map((m) => ({
    content: m.content + (m.toolCalls?.map((c) => c.content ?? '').join('') ?? '')
  }))
)
console.log(`   five fetches: ~${naive} tokens kept in full, ~${compacted} tokens compacted`)
console.log(`   saving: ${Math.round((1 - compacted / naive) * 100)}% of the conversation's context`)
assert.ok(compacted < naive / 3)
ok('a conversation with five fetches costs a third or less')
assert.ok(compacted < 2500)
ok('and stays small enough to keep chatting in a 32k context')

console.log('\nresults of a tool that is off are not in the reply, where they would be copied')
const asked = { ...one0(), messages: [...one0().messages, { id: 'u', role: 'user' as const, content: 'and yesterday?', createdAt: 9 }] }
const offNow = buildTurns(asked)
assert.equal(offNow.at(-2)!.content, 'answer 0')
assert.match(offNow.at(-1)!.content, /^and yesterday\?\n\n\[Lowerbeam:.*fetch_page cannot be used[^]*Read example\.com\nExtracted page text/)
ok('they go with the question')
assert.deepEqual(buildTurns(asked, undefined, new Set(['fetch_page'])).map((t) => t.role), ['user', 'assistant', 'tool', 'assistant', 'user'])
ok('and as the call itself while the tool is on')

console.log('\nno orphaned tool turns are produced')
const plainTurns = buildTurns(five)
assert.ok(!plainTurns.some((t) => t.role === 'tool'))
ok('with no tools offered, none are sent')
assert.ok(plainTurns.every((t) => t.role === 'user' || t.role === 'assistant' || t.role === 'system'))
ok('the transcript stays a plain alternation')

console.log('\na conversation without tools is unchanged')
const plain = buildTurns({
  ...conversationWith(0),
  systemPrompt: 'be brief',
  messages: [
    { id: 'u', role: 'user', content: 'hello', createdAt: 0 },
    { id: 'a', role: 'assistant', content: 'hi', createdAt: 0 }
  ]
})
assert.deepEqual(plain.map((t) => t.content), ['be brief', 'hello', 'hi'])
ok('ordinary chats are untouched by any of this')

console.log(`\n${n} assertions passed`)
