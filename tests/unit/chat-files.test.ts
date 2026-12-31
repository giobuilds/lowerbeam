import assert from 'node:assert/strict'
import { chatFile, fileSize, isMarkdown, pdfName, replyFileName, safeFileName, savedNote } from '@shared/chatFiles.js'
import { declaredToolsForReply, readableArguments, sendableCalls, toolsForNewChat } from '@shared/chatTools.js'
import { projectConversation } from '@context/project.js'
import type { ConversationView, ToolCallView, ToolDefinition } from '@shared/types.js'

let n = 0
const ok = (m: string): void => { n++; console.log('  ok', m) }

const call = (name: unknown, content: unknown, extra: Partial<ToolCallView> = {}): ToolCallView => ({
  id: 'c', name: 'create_file', ok: true, summary: 'Wrote it', argumentsJson: JSON.stringify({ name, content }), ...extra
})

console.log('a file name is a name, whatever the model wrote')
{
  for (const [given, name] of [
    ['comparison.md', 'comparison.md'], ['../../.ssh/authorized_keys', 'authorized_keys.md'], ['/etc/passwd', 'passwd.md'],
    ['C:\\Users\\me\\notes.txt', 'notes.txt'], ['.bashrc', 'bashrc.md'], ['a:b?.csv', 'a b.csv'], ['notes', 'notes.md'],
    ['Makefile', 'Makefile'], ['invoice\u202Efdp.md', 'invoice fdp.md'], ['', 'document.md'], ['..', 'document.md'], ['été.md', 'été.md']
  ] as const) assert.equal(safeFileName(given), name)
  ok('folders, leading dots and awkward characters are dropped, and an extension is added')
  assert.equal(safeFileName(`${'é'.repeat(300)}.md`), `${'é'.repeat(80)}.md`); ok('a long name keeps its extension')
}

console.log('\na save names the folder, not the whole path')
{
  assert.equal(savedNote('/home/me/Downloads/A long name.pdf'), 'Saved to Downloads')
  assert.equal(savedNote('/plan.md'), 'Saved'); ok('the folder, or none at the top of the disk')
}

console.log('\na call that made a file is a file')
{
  assert.deepEqual(chatFile(call('dir/a.md', '# A')), { name: 'a.md', content: '# A' }); ok('its name and content come from the call')
  assert.equal(chatFile(call('a.md', '# A', { ok: false })), null)
  assert.equal(chatFile(call('a.md', '# A', { ok: undefined })), null)
  assert.equal(chatFile(call('a.md', '# A', { name: 'web_search' })), null)
  assert.equal(chatFile(call('a.md', undefined)), null)
  assert.equal(chatFile(call('', '', { argumentsJson: '{"name":"a.md","content":"# A' })), null)
  ok('one that failed, is still running, is another tool or is cut off is not')
  assert.equal(isMarkdown('A.MD') && !isMarkdown('a.html'), true); ok('only Markdown is previewed as Markdown')
  assert.equal(isMarkdown('cats.pdf'), true); ok('and a PDF is Markdown until it is downloaded')
  assert.deepEqual([pdfName('a.b.md'), pdfName('README')], ['a.b.pdf', 'README.pdf']); ok('a file keeps its name as a PDF')
  assert.deepEqual([fileSize('é'), fileSize('x'.repeat(1536))], ['2 B', '1.5 KB']); ok('the size is in bytes')
}

console.log('\na reply saved as it is gets a name from its text')
{
  assert.equal(replyFileName('Sure!\n\n# 💻 Tauri vs. Electron: **2026**\n\ntext'), 'Tauri vs Electron 2026.md'); ok('its first heading')
  assert.equal(replyFileName('---\nThe answer is that it depends on a great many things.'), 'The answer is that it depends on a.md'); ok('or its first words')
  assert.equal(replyFileName('***'), 'reply.md'); ok('or a plain one')
}

console.log('\nwriting files, calculating and dates are on in a new chat, for a model that can')
{
  assert.deepEqual(toolsForNewChat([]), ['create_file', 'calculate', 'date_time'])
  assert.deepEqual(toolsForNewChat(['calculate', 'web_search', 'create_file']), ['calculate', 'web_search', 'create_file', 'date_time']); ok('added once, beside the tools of the last chat')
  const tools = ['create_file', 'calculate', 'date_time', 'web_search'].map((name): ToolDefinition => ({ name, label: name, source: 'builtin', description: '', parameters: {} }))
  const names = (constrained: boolean, can: boolean): string[] => declaredToolsForReply(tools, ['create_file', 'calculate', 'date_time', 'web_search'], constrained, can).map((t) => t.name)
  assert.deepEqual(names(false, true), ['create_file', 'calculate', 'date_time', 'web_search'])
  assert.deepEqual(names(false, false), ['web_search']); ok('not offered to a model without tools, where a tool the person chose still is')
  assert.deepEqual(names(true, true), []); ok('nor beside a reply format')
}

console.log('\na call cut off half way is not sent back')
{
  const calls = ['{"name":"a.md","content":"# Long', '{"name":"a.md"}', '', '[1]'].map((argumentsJson, i) => ({ id: `${i}`, name: 'create_file', argumentsJson }))
  assert.deepEqual(calls.map((c) => readableArguments(c.argumentsJson)), [false, true, true, false])
  assert.deepEqual(sendableCalls(calls).map((c) => c.argumentsJson), ['{}', '{"name":"a.md"}', '{}', '{}']); ok('the server would refuse the whole chat over it')
}

console.log('\nthe next message can ask to change the file')
{
  const chat = (files: number): ConversationView => ({
    id: 'c', title: 't', createdAt: 0, updatedAt: 0, systemPrompt: '', tools: [], compaction: null, autoCompact: true,
    settings: { temperature: 0.8, topP: 0.95, topK: 40, minP: 0.05, repeatPenalty: 1.1, maxTokens: -1 },
    messages: Array.from({ length: files }, (_, i) => [
      { id: `u${i}`, role: 'user' as const, content: 'write it', createdAt: i },
      { id: `a${i}`, role: 'assistant' as const, content: 'Done.', createdAt: i, toolCalls: [call(`v${i}.md`, `text of ${i}`, { summary: `Wrote v${i}.md` })] }
    ]).flat()
  })
  const next = { ...chat(2), messages: [...chat(2).messages, { id: 'u2', role: 'user' as const, content: 'shorter', createdAt: 2 }] }
  next.messages[1] = { ...next.messages[1]!, toolCalls: undefined }
  const on = projectConversation(next, undefined, new Set(['create_file']))
  assert.deepEqual(on.map((t) => t.role), ['user', 'assistant', 'user', 'assistant', 'tool', 'assistant', 'user'])
  assert.deepEqual(on[3]!.toolCalls!.map((c) => [c.name, JSON.parse(c.argumentsJson).content]), [['create_file', 'text of 1']])
  assert.equal(on[4]!.toolCallId, on[3]!.toolCalls![0]!.id)
  assert.deepEqual([on[5]!.content, on[6]!.content], ['Done.', 'shorter']); ok('the last file goes as the call that made it, not as text to copy')

  const off = projectConversation(next)
  assert.deepEqual(off.map((t) => t.role), ['user', 'assistant', 'user', 'assistant', 'user'])
  assert.equal(off[3]!.content, 'Done.')
  assert.match(off[4]!.content, /^shorter\n\n\[Lowerbeam:.*create_file cannot be used for this message[^]*v1\.md holds:\ntext of 1\]$/); ok('with files switched off it goes with the message')

  const two = structuredClone(next)
  two.messages[3]!.toolCalls!.push({ id: 's', name: 'web_search', argumentsJson: '{"query', ok: false, summary: 'Failed' })
  two.messages[3]!.content = ''
  const both = projectConversation(two, undefined, new Set(['create_file', 'web_search']))
  assert.deepEqual(both.slice(3).map((t) => t.role), ['assistant', 'tool', 'assistant', 'tool', 'assistant', 'user'])
  assert.deepEqual([both[5]!.toolCalls![0]!.argumentsJson, both[6]!.content, both[7]!.content], ['{}', 'Failed', 'Failed']); ok('calls go one at a time, and a reply is never empty')
  const mixed = projectConversation(two, undefined, new Set(['create_file']))
  assert.ok(mixed.every((t) => !t.toolCalls) && mixed[3]!.content === 'Done.')
  assert.match(mixed[4]!.content, /\. web_search cannot be used[^]*text of 1\n\nFailed\]$/); ok('with one of its tools switched off, none of a reply is sent as calls')
}

console.log('\nfiles from before the last reply')
{
  const tools = new Set(['create_file', 'web_search'])
  type Step = [name: string, content: string] | null
  const chat = (steps: Step[], extra: Partial<ConversationView> = {}): ConversationView => ({
    id: 'c', title: 't', createdAt: 0, updatedAt: 0, systemPrompt: '', tools: [], compaction: null, autoCompact: true,
    settings: { temperature: 0.8, topP: 0.95, topK: 40, minP: 0.05, repeatPenalty: 1.1, maxTokens: -1 },
    messages: [...steps.flatMap((step, i) => [
      { id: `u${i}`, role: 'user' as const, content: `ask ${i}`, createdAt: i },
      { id: `a${i}`, role: 'assistant' as const, content: `reply ${i}`, createdAt: i, ...(step ? { toolCalls: [call(step[0], step[1], { id: `c${i}`, summary: `Wrote ${step[0]}` })] } : {}) }
    ]), { id: 'last', role: 'user' as const, content: 'make it shorter', createdAt: 99 }],
    ...extra
  })
  const sent = (c: ConversationView, window: number | null = 32768): string[] =>
    projectConversation(c, undefined, tools, window).flatMap((t) => (t.toolCalls ?? []).map((k) => JSON.parse(k.argumentsJson).content as string))

  assert.deepEqual(sent(chat([['a.md', 'one'], null, null, null])), ['one']); ok('one is still there after a change of subject')
  assert.deepEqual(sent(chat([['a.md', 'one'], ['b.md', 'two'], ['a.md', 'three'], null])), ['two', 'three']); ok('the newest version of each')
  const big = 'x'.repeat(7000)
  assert.deepEqual(sent(chat([['a.md', 'one'], ['b.md', big], ['c.md', big], null])).map((t) => t.length), [3, 7000]); ok('as many as fit')
  assert.deepEqual(sent(chat([['a.md', big.repeat(3)], null])).map((t) => t.length), [21000]); ok('the newest one whatever its size')
  assert.deepEqual(sent(chat([['a.md', 'x'.repeat(2000)], ['b.md', 'x'.repeat(2000)], null]), 4096).length, 1); ok('fewer in a small window')

  const before = projectConversation(chat([['a.md', 'one'], null]), undefined, tools)
  const after = projectConversation(chat([['a.md', 'one'], null, null]), undefined, tools)
  assert.deepEqual(after.slice(0, before.length - 1), before.slice(0, -1)); ok('it stays where it was, so the server does not read the chat again')
  const off = projectConversation(chat([['a.md', 'one'], null, null]))
  assert.ok(off.every((t) => !t.toolCalls) && /^ask 1\n\n\[Lowerbeam:[^]*a\.md holds:\none\]$/.test(off[2]!.content) && off.at(-1)!.content === 'make it shorter')
  ok('with files switched off it stays with the message after it')

  const searched = chat([['a.md', 'one'], null])
  searched.messages[1]!.toolCalls!.unshift({ id: 's', name: 'web_search', argumentsJson: '{"query":"q"}', ok: true, summary: 'Searched q', content: 'a long page' })
  const kept = projectConversation(searched, undefined, tools)
  assert.ok(!JSON.stringify(kept).includes('a long page') && kept.filter((t) => t.toolCalls).length === 1); ok('without what the same reply searched for')

  const compaction = { summary: 'Notes.', throughMessageId: 'a0', userMessages: [], messageCount: 2, at: 0 }
  const summed = projectConversation(chat([['a.md', 'one'], null], { compaction }), undefined, tools, 32768)
  assert.match(summed[0]!.content, /Notes\.\n\nA file you made earlier: a\.md holds:\none$/); ok('a summary carries it')
  const huge = projectConversation(chat([['a.md', big.repeat(3)], null], { compaction }), undefined, tools, 32768)
  assert.ok(huge[0]!.content.endsWith('Notes.')); ok('unless it is too big to carry')
}

console.log(`\n${n} assertions passed`)
