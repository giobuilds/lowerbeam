import assert from 'node:assert/strict'
import type { FileChange, JournalEvent } from '@shared/coding.js'
import { readDiff, runSteps, type Step } from '@shared/codingSteps.js'

let n = 0
const ok = (what: string): void => {
  n++
  console.log('  ok', what)
}

let seq = 0
const event = (extra: object): JournalEvent => ({ v: 1, run: 'r', seq: ++seq, ts: seq, ...extra }) as JournalEvent
const call = (callId: string, name: string, args: object = {}): JournalEvent => event({ type: 'tool.call', callId, name, args })
const result = (callId: string, summary = '', more: object = {}): JournalEvent => event({ type: 'tool.result', callId, ok: true, denied: false, summary, chars: 1, ...more })
const line = (step: Step | null): string => (step ? [step.says, step.what, step.more].filter(Boolean).join(' | ') : '')
const said = (...events: JournalEvent[]): string[] => runSteps(events, false).steps.map(line)

assert.deepEqual(
  said(
    event({ type: 'run.started', task: 't', model: 'm', grantRoot: '/p' }),
    event({ type: 'model.request', round: 1, turns: 2, tools: [] }),
    event({ type: 'model.response', round: 1, contentChars: 0, reasoningChars: 0, toolCalls: 1, usage: null, finishReason: null, ms: 1 }),
    call('a', 'list_files', { path: '.' }), result('a', '.:'),
    call('b', 'read', { path: 'src/a.ts' }), result('b', 'src/a.ts (3 line(s))'),
    call('c', 'search', { query: 'total', path: 'src' }), result('c'),
    call('d', 'edit_file', { path: 'src/a.ts', find: 'x', replace: 'y' }), result('d', 'Edited src/a.ts at line 2: 1 line(s) replaced by 1.'),
    call('e', 'library_docs', { library: 'react', query: 'hooks' }), result('e'),
    event({ type: 'run.finished', outcome: 'answered', answer: '', rounds: 1, ms: 1, tokens: { promptTokens: 1, predictedTokens: 1 }, denials: 0 })
  ),
  ['Listed | the project', 'Read | src/a.ts', 'Searched for | “total” in src', 'Edited | src/a.ts', 'Looked up | react: hooks']
)
ok('only what was done is a step, each in plain words')

assert.deepEqual(
  said(
    call('a', 'run_command', { command: 'npm test' }), event({ type: 'command.finished', command: 'npm test', exitCode: 1, ms: 3100, timedOut: false, outputBytes: 1, truncated: false }), result('a', '$ npm test'),
    call('b', 'run_command', { command: 'ls' }), event({ type: 'command.finished', command: 'ls', exitCode: 0, ms: 1, timedOut: false, outputBytes: 1, truncated: false }), result('b', '$ ls'),
    call('c', 'run_command', { command: 'sleep 999' }), event({ type: 'command.finished', command: 'sleep 999', exitCode: null, ms: 1, timedOut: true, outputBytes: 1, truncated: false }), result('c', '$ sleep 999', { ok: false }),
    call('d', 'run_command', { command: 'x' }), result('d', 'Could not run it: no sandbox', { ok: false })
  ),
  ['Ran | npm test | exit 1', 'Ran | ls', 'Ran | sleep 999 | took too long', 'Run | x | Could not run it: no sandbox']
)
ok('a command says how it ended, once')

const outside = runSteps([call('a', 'read', { path: '../secret' }), result('a', 'Outside the project: ../secret. Only files inside the project can be read; do not ask for it again.', { ok: false, denied: true })], false).steps[0]!
assert.equal(line(outside), 'Read | ../secret | Outside the project')
assert.equal(outside.tone, 'ask')
ok('what was refused says why, and stands out')

const asked = (allowed: boolean): JournalEvent[] => [
  call('a', 'github__create_issue', {}),
  event({ type: 'approval.asked', approval: 1, callId: 'a', server: 'GitHub', web: true, tool: 'create issue', about: '', args: {} }),
  event({ type: 'approval.answered', approval: 1, allowed }),
  result('a', allowed ? 'Created' : 'The person did not allow this call', { ok: allowed })
]
assert.deepEqual(said(...asked(true)), ['Used | create issue on GitHub'])
assert.deepEqual(said(...asked(false)), ['Use | create issue on GitHub | you did not allow it'])
assert.deepEqual(said(call('a', 'notes__find'), result('a')), ['Used | find on notes'])
ok('a tool of a server is named with its server')

// Two calls can have the same id in different rounds.
assert.deepEqual(said(call('c1', 'read', { path: 'a' }), result('c1'), call('c1', 'read', { path: 'b' }), result('c1', 'No such path: b', { ok: false })), ['Read | a', 'Read | b | No such path'])
ok('an id that is used again is the last call with it')

const going = [event({ type: 'model.request', round: 1, turns: 2, tools: [] }), call('a', 'read', { path: 'a' }), result('a')]
assert.equal(line(runSteps([], true).now), 'Starting…')
assert.equal(line(runSteps(going.slice(0, 1), true).now), 'Thinking…')
const busy = runSteps([...going, call('b', 'run_command', { command: 'npm test' })], true)
assert.equal(line(busy.now), 'Running | npm test')
assert.deepEqual(busy.steps.map(line), ['Read | a'])
assert.deepEqual(said(...going, call('b', 'run_command', { command: 'npm test' })), ['Read | a', 'Run | npm test | stopped'])
ok('a run says what it is doing now, and what it was stopped at')

assert.deepEqual(
  said(
    event({ type: 'applied', files: [{ path: 'a', sha256: 'x' }], conflicts: [{ path: 'b', reason: 'changed' }] }),
    event({ type: 'undone', files: ['a', 'b'], conflicts: [] }),
    event({ type: 'work_check', problem: '`npm test` failed', told: false })
  ),
  ['Applied 1 file | 1 file left alone', 'Undid 2 files', 'Not confirmed | `npm test` failed']
)
ok('applying and undoing are steps too')

const change = (diff: string, kind = 'modified'): FileChange => ({ path: 'a', kind, diff }) as FileChange
// A line that starts with ++ or -- looks like the lines that name the file.
const diff = readDiff(change('--- a/a\n+++ b/a\n@@ -1,2 +1,3 @@\n same\n-old\n---x\n+new\n+++y\n+z\n'))
assert.deepEqual([diff.added, diff.removed, diff.lines[0]], [3, 2, '@@ -1,2 +1,3 @@'])
assert.deepEqual(readDiff(change('(binary)')), { lines: ['(binary)'], added: 0, removed: 0 })
assert.deepEqual(readDiff(change('', 'deleted')), { lines: [], added: 0, removed: 0 })
ok('a diff counts its lines, without the ones that name the file')

console.log(`${n} assertions passed`)
