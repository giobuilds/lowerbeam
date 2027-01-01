import assert from 'node:assert/strict'
import { DEFAULT_TERMS, groupCodingConversations, askedWhere, shownArgs, waitingFor, type CodingRunSummary, type CodingStartRequest, type JournalEvent } from '../../src/shared/coding.js'
import { readCollapsedProjects, readRunOptions, subscribeToCoding, useCodingStore } from '../../src/renderer/src/state/codingStore.js'

const saved: CodingRunSummary[] = []
const requests: CodingStartRequest[] = []
const cancelled: string[] = []
let onRuns: (runs: CodingRunSummary[]) => void = () => {}
let onEvent: (event: JournalEvent) => void = () => {}
let chosen = '/other'
let counter = 0

const makeRun = (req: CodingStartRequest): CodingRunSummary => {
  const id = 'run-' + ++counter
  return {
    id, conversationId: req.conversationId ?? id, projectRoot: req.projectRoot,
    task: req.task, mode: req.mode, model: 'fixture', grant: req.grant ?? DEFAULT_TERMS,
    startedAt: counter, finishedAt: counter + 1, outcome: 'answered', answer: 'reply ' + counter,
    appliedAt: null, denials: 0, rounds: 1
  }
}
Object.assign(globalThis, {
  window: { llama: { coding: {
    list: async () => ({ runs: [...saved], lastProject: '/project' }),
    sandbox: async () => ({ ok: false, reason: 'Fixture', toolchain: '' }),
    measureState: async () => null,
    pickProject: async () => chosen,
    get: async (id: string) => [{ run: id, seq: 1 }],
    start: async (req: CodingStartRequest) => {
      requests.push(req)
      const run = makeRun(req)
      saved.push(run)
      onEvent({ v: 1, run: run.id, seq: 2, ts: run.finishedAt!, type: 'run.finished',
        outcome: 'answered', answer: run.answer, rounds: 1, ms: 1,
        tokens: { promptTokens: 10, predictedTokens: 2 }, denials: 0 })
      // The backend summary event arrives before the invocation resolves.
      onRuns([...saved])
      return { ...run, finishedAt: null, outcome: 'running' as const, answer: '' }
    },
    cancel: async (id: string) => { cancelled.push(id) },
    remove: async (id: string) => { saved.splice(saved.findIndex((r) => r.id === id), 1); onRuns([...saved]) },
    onRunsChanged: (fn: typeof onRuns) => { onRuns = fn; return () => {} },
    onEvent: (fn: typeof onEvent) => { onEvent = fn; return () => {} },
    onMeasure: () => () => {}
  } } }
})
const settings = new Map<string, string>()
Object.defineProperty(globalThis, 'localStorage', {
  configurable: true,
  value: {
    getItem: (key: string) => settings.get(key) ?? null,
    setItem: (key: string, value: string) => settings.set(key, value)
  }
})
const stop = subscribeToCoding()
const state = () => useCodingStore.getState()
await state().init()
assert.equal(state().project, '/project')
state().setTask('First question')
await state().start()
const firstId = state().activeConversationId
assert.equal(firstId, 'run-1')
assert.equal(requests[0]!.conversationId, undefined)
assert.equal(state().runs.length, 1)
assert.equal(state().runs[0]!.outcome, 'answered')
// Folding a project changes neither the selected conversation nor its draft or permissions.
state().setTask('unsent draft')
state().setTerms({ alsoRead: ['/extra'] })
const beforeCollapse = state()
state().toggleProjectCollapsed('/project')
assert.deepEqual(state().collapsedProjects, ['/project'])
assert.deepEqual(readCollapsedProjects(), ['/project'])
assert.equal(state().activeConversationId, beforeCollapse.activeConversationId)
assert.equal(state().project, beforeCollapse.project)
assert.equal(state().task, beforeCollapse.task)
assert.equal(state().terms, beforeCollapse.terms)
assert.equal(state().runs, beforeCollapse.runs)
state().toggleProjectCollapsed('/project')
assert.deepEqual(state().collapsedProjects, [])
assert.deepEqual(readCollapsedProjects(), [])
assert.deepEqual(state().events['run-1']!.map((e) => e.seq), [1, 2])
state().setTask('Second question')
await state().start()
assert.equal(requests[1]!.conversationId, firstId)
assert.equal(groupCodingConversations(state().runs).length, 1)
assert.equal(groupCodingConversations(state().runs)[0]!.title, 'First question')
assert.equal(groupCodingConversations(state().runs)[0]!.runs.length, 2)
state().toggleProjectCollapsed('/project')
state().newConversation()
assert.equal(state().activeConversationId, null)
assert.ok(!state().collapsedProjects.includes('/project'))
state().setTask('Independent question')
await state().start()
assert.equal(requests[2]!.conversationId, undefined)
assert.equal(groupCodingConversations(state().runs).length, 2)
await state().open(firstId!)
assert.equal(state().project, '/project')
assert.equal(state().activeConversationId, firstId)
state().setTerms({ network: true, alsoRead: ['/extra'] })
state().toggleProjectCollapsed('/project')
state().toggleProjectCollapsed('/other')
await state().pickProject()
assert.deepEqual(state().collapsedProjects, ['/project'])
assert.equal(state().project, '/other')
assert.equal(state().activeConversationId, null)
assert.deepEqual(state().terms, DEFAULT_TERMS)
state().setTask('Other project')
await state().start()
assert.equal(requests[3]!.projectRoot, '/other')
assert.equal(requests[3]!.conversationId, undefined)

// The plus beside a project starts a task there, with nothing of the one that was open.
state().setTerms({ network: true, alsoRead: ['/extra'] })
state().newConversation('/project')
assert.equal(state().project, '/project')
assert.equal(state().activeConversationId, null)
assert.deepEqual(state().terms, DEFAULT_TERMS)
assert.ok(!state().collapsedProjects.includes('/project'))
state().toggleProjectCollapsed('/project')
await state().open(firstId!)
assert.equal(state().project, '/project')
assert.equal(state().activeConversationId, firstId)
// Simulate restart: only the durable list remains.
useCodingStore.setState({ runs: [], events: {}, initialized: false, activeConversationId: null, project: null, collapsedProjects: readCollapsedProjects() })
await state().init()
assert.ok(groupCodingConversations(state().runs).some((group) => group.id === firstId && group.runs.length === 2))
assert.equal(state().project, '/project')
assert.deepEqual(state().collapsedProjects, ['/project'])
await state().open(firstId!)
state().setTask('After restart')
await state().start()
assert.equal(requests[4]!.conversationId, firstId)
assert.equal(groupCodingConversations(state().runs).find((c) => c.id === firstId)!.runs.length, 3)
assert.deepEqual(state().collapsedProjects, ['/project'])
// A running turn in another conversation must still be the Stop target.
const running = { ...saved[2]!, outcome: 'running' as const }
onRuns(saved.map((r) => r.id === running.id ? running : r))
await state().cancel()
assert.deepEqual(cancelled, [running.id])
onRuns([...saved])
await state().removeConversation(firstId!)
assert.equal(groupCodingConversations(state().runs).length, 2)
assert.ok(!state().runs.some((run) => run.conversationId === firstId))
const legacy = { ...saved[0]!, id: 'legacy', conversationId: undefined }
assert.equal(groupCodingConversations([legacy])[0]!.id, 'legacy')
// A malformed or stale preference must not stop the app from opening a project.
settings.set('coding.collapsedProjects', 'invalid json')
assert.deepEqual(readCollapsedProjects(), [])
settings.set('coding.collapsedProjects', '[true, null, "", "/valid", "/valid"]')
assert.deepEqual(readCollapsedProjects(), ['/valid'])
// The map and compaction stay as they were chosen, and nonsense is not taken over.
state().setRepoMap(true)
state().setSnapshotShare('trigger', 0.8)
assert.deepEqual(readRunOptions(), { repoMap: true, snapshot: false, snapshotTriggerShare: 0.8, snapshotKeepShare: 0.3 })
settings.set('coding.options', '{"snapshot":"yes","snapshotTriggerShare":7}')
assert.deepEqual(readRunOptions(), { repoMap: false, snapshot: false, snapshotTriggerShare: 0.5, snapshotKeepShare: 0.3 })
settings.set('coding.options', 'null')
assert.equal(readRunOptions().repoMap, false)
// A folder in the project is readable already, however its path is written.
Object.assign(window.llama.coding, { pickReadRoot: async () => 'C:\\work\\src' })
useCodingStore.setState({ project: 'C:\\work', terms: DEFAULT_TERMS })
await state().addReadRoot()
assert.deepEqual(state().terms.alsoRead, [])
stop()

// The question a run is waiting on.
const base = { seq: 1, at: 0 }
const question = { ...base, type: 'approval.asked' as const, approval: 1, callId: 'c', server: 'Tracker', web: true, tool: 'add', about: '', args: {} }
const reply = { ...base, seq: 2, type: 'approval.answered' as const, approval: 1, allowed: true }
assert.equal(waitingFor({ outcome: 'running' }, []), null)
assert.equal(waitingFor({ outcome: 'running' }, [question])?.approval, 1)
assert.equal(waitingFor({ outcome: 'running' }, [question, reply]), null)
assert.equal(waitingFor({ outcome: 'running' }, [question, reply, { ...question, seq: 3, approval: 2 }])?.approval, 2)
// A run that was stopped while it waited has no answer, and waits no more.
assert.equal(waitingFor({ outcome: 'cancelled' }, [question]), null)
assert.deepEqual(shownArgs({ title: 'One\ntwo', count: 2, API_KEY: 'k', accessToken: 't', list: ['a'] }), [
  ['title', 'One\ntwo'],
  ['count', '2'],
  ['API_KEY', '(hidden: it looks like a secret)'],
  ['accessToken', '(hidden: it looks like a secret)'],
  ['list', '[\n  "a"\n]']
])
assert.equal(askedWhere({ web: true }), 'an online service')
assert.equal(askedWhere({ web: false, sandbox: null }), 'a program on this computer that runs outside the sandbox')
const lent = { internet: true, folders: [{ path: '/notes', write: true }, { path: '/read', write: false }] }
assert.equal(askedWhere({ web: false, sandbox: lent }), 'a program in the sandbox that can reach the internet and change /notes')
assert.equal(askedWhere({ web: false, sandbox: { internet: false, folders: [] } }), 'a program in the sandbox')
console.log('59 assertions passed')
