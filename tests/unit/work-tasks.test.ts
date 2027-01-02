import assert from 'node:assert/strict'
import { groupCodingConversations, type CodingRunSummary, type JournalEvent } from '@shared/coding.js'
import { findTasks, taskFileName, taskMarkdown } from '@shared/workTasks.js'

let n = 0
const ok = (what: string): void => {
  n++
  console.log('  ok', what)
}

const run = (id: string, more: Partial<CodingRunSummary>): CodingRunSummary => ({ id, task: 'x', projectRoot: '/home/you/chevron', mode: 'edit', model: 'Qwen', startedAt: 0, outcome: 'answered', answer: '', ...more }) as CodingRunSummary
const tasks = groupCodingConversations([
  run('a', { conversationId: 'one', task: 'Fix the settings file not saving: src/main/settings.ts', answer: 'The folder was never created.' }),
  run('b', { conversationId: 'one', startedAt: 60_000, task: 'And now the tests', answer: 'They pass.', outcome: 'cancelled' }),
  run('c', { projectRoot: 'C:\\Users\\you\\greeting', startedAt: 120_000, task: 'Say hello in İstanbul', answer: `${'long '.repeat(30)}before the lantern ${'after '.repeat(30)}` })
])
const find = (query: string): [string, string][] => [...(findTasks(tasks, query) ?? [])]

assert.equal(findTasks(tasks, '  '), null)
assert.deepEqual(find('SETTINGS fix'), [['one', '']])
assert.deepEqual(find('greeting'), [['c', '']], 'by its project')
assert.deepEqual(find('nowhere'), [])
ok('a task is found by its name and its project, in any order and either case')

assert.deepEqual(find('settings pass'), [['one', 'They pass.']], 'one word in the name, one in a later answer')
const [[, far]] = find('lantern') as [[string, string]]
assert.ok(far.startsWith('…') && far.endsWith('…') && far.includes('before the lantern after') && far.length < 140, far)
assert.deepEqual(find('hello stanbul').map(([id]) => id), ['c'])
ok('what was asked and answered is searched too, and the place is shown')

const journal = [
  { type: 'tool.call', seq: 1, callId: '1', name: 'read', args: { path: 'src/main/settings.ts' } },
  { type: 'tool.result', seq: 2, callId: '1', ok: true, denied: false, summary: '', chars: 1 },
  { type: 'tool.call', seq: 3, callId: '2', name: 'run_command', args: { command: 'npm\n test' } },
  { type: 'command.finished', seq: 4, command: 'npm test', exitCode: 1, ms: 1, timedOut: false, outputBytes: 1, truncated: false }
] as unknown as JournalEvent[]
const one = tasks.find((task) => task.id === 'one')!
assert.equal(taskMarkdown(one, { a: journal }), `# Fix the settings file not saving: src/main/settings.ts

*1970-01-01 00:00 UTC, in chevron, exported from Lowerbeam*

## You

Fix the settings file not saving: src/main/settings.ts

## Model (Qwen)

- Read \`src/main/settings.ts\`
- Ran \`npm test\`: exit 1

The folder was never created.

## You

And now the tests

## Model (Qwen)

They pass.

*[stopped before the end]*
`)
assert.equal(taskFileName(one), 'Fix the settings file not saving src main.md')
ok('a task is written down as what was asked, done and answered')

console.log(`\n${n} assertions passed`)
