import assert from 'node:assert/strict'
import { chatFile, fileSize, isMarkdown, pdfName, replyFileName, safeFileName } from '@shared/chatFiles.js'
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

console.log('\nwriting files is on in a new chat, for a model that can')
{
  assert.deepEqual(toolsForNewChat([]), ['create_file'])
  assert.deepEqual(toolsForNewChat(['web_search', 'create_file']), ['web_search', 'create_file']); ok('added once, beside the tools of the last chat')
  const tools = ['create_file', 'web_search'].map((name): ToolDefinition => ({ name, label: name, source: 'builtin', description: '', parameters: {} }))
  const names = (constrained: boolean, can: boolean): string[] => declaredToolsForReply(tools, ['create_file', 'web_search'], constrained, can).map((t) => t.name)
  assert.deepEqual(names(false, true), ['create_file', 'web_search'])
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
  const turns = projectConversation(chat(2)).filter((t) => t.role === 'assistant').map((t) => t.content)
  assert.ok(turns[1]!.includes('text of 1') && turns[1]!.endsWith('Done.')); ok('the last file goes with it')
  assert.ok(!turns[0]!.includes('text of 0') && turns[0]!.includes('Wrote v0.md')); ok('an older one is named only')
}

console.log(`\n${n} assertions passed`)
