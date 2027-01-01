import { create } from 'zustand'
import { DEFAULT_TERMS, type ApplyOptions, type ApplyResult, type ChangeSet, type CodingMode, type CodingRunSummary, type GrantTerms, type JournalEvent } from '@shared/coding.js'
import type { CapabilityStatus, MeasureProgress } from '@shared/capability.js'
import type { Evidence } from '@shared/evidence.js'
import { useServerStore } from './serverStore.js'
import { conversationId, groupCodingConversations } from '@shared/coding.js'

/**
 * A projection of the coding supervisor's state — never a second engine.
 *
 * Runs and their events come from the main process; the store holds what has
 * arrived and asks for the rest on demand. After a reload it rebuilds from
 * the journal rather than from anything it remembered, because the journal
 * is the record and this is a view of it.
 */
interface CodingState {
  project: string | null
  /** Sidebar-only preference, restored independently from project/run selection. */
  collapsedProjects: string[]
  runs: CodingRunSummary[]
  activeConversationId: string | null
  initialized: boolean
  starting: boolean
  /** Events per run, in sequence order, for the runs that have been opened. */
  events: Record<string, JournalEvent[]>
  /** The last event a run had when *Compact now* was pressed for it. */
  compactAsked: Record<string, number>
  task: string
  mode: CodingMode
  /** The terms the next run will have beyond its mode: a visible change to the grant, made before the run. */
  terms: GrantTerms
  /** A repo map with the task and the tool. Off until asked, so a measurement keeps its tools. */
  repoMap: boolean
  /** Checked snapshot compaction. Off until asked. */
  snapshot: boolean
  snapshotTriggerShare: number
  snapshotKeepShare: number
  /** Whether "edit and run" can be offered, and why not when it cannot. */
  sandbox: { ok: boolean; reason: string | null; toolchain: string } | null
  /** What the capability record says about the loaded model; null while it is being identified. */
  capability: CapabilityStatus | null
  /** The test of a model for Work: the one running, or the last one this session. */
  measure: MeasureProgress | null
  /** An edit run's changes, once fetched; the last apply or undo result beside them. */
  changes: Record<string, ChangeSet | null>
  /** What a run's commands show, once fetched. */
  evidence: Record<string, Evidence>
  applyResults: Record<string, ApplyResult>
  busy: Record<string, boolean>
  error: string | null

  init: () => Promise<void>
  setMode: (mode: CodingMode) => void
  setTerms: (patch: Partial<GrantTerms>) => void
  setRepoMap: (on: boolean) => void
  setSnapshot: (on: boolean) => void
  setSnapshotShare: (which: 'trigger' | 'keep', value: number) => void
  addReadRoot: () => Promise<void>
  removeReadRoot: (dir: string) => void
  loadCapability: () => Promise<void>
  /** Test a model for Work: one that is running, by the name it is asked with. */
  startMeasure: (model: string) => Promise<void>
  cancelMeasure: () => Promise<void>
  loadChanges: (runId: string) => Promise<void>
  loadEvidence: (runId: string) => Promise<void>
  checkBaseline: (runId: string) => Promise<void>
  apply: (runId: string, options?: ApplyOptions) => Promise<void>
  undo: (runId: string) => Promise<void>
  discard: (runId: string) => Promise<void>
  /** Remove one run from the list. A run that is still going is refused. */
  remove: (runId: string) => Promise<void>
  removeConversation: (id: string) => Promise<void>
  /** In the current project, or in another one, which becomes the current. */
  newConversation: (root?: string) => void
  pickProject: () => Promise<void>
  toggleProjectCollapsed: (root: string) => void
  expandProject: (root: string) => void
  setTask: (task: string) => void
  start: () => Promise<void>
  cancel: (runId?: string) => Promise<void>
  /** Compact a run before the model's next step. */
  compact: (runId: string) => Promise<void>
  /** Allow or refuse the call a run is waiting to make. False when the answer was not taken. */
  decide: (runId: string, approval: number, allow: boolean) => Promise<boolean>
  open: (id: string) => Promise<void>
  loadEvents: (runId: string) => Promise<void>
  clearError: () => void
}

const COLLAPSED_PROJECTS = 'coding.collapsedProjects'
const OPTIONS = 'coding.options'

/** The sidebar preference is local to this app; a malformed or inaccessible
 * preference shouldn't affect any coding run or conversation. */
export function readCollapsedProjects(): string[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(COLLAPSED_PROJECTS) ?? '[]')
    if (Array.isArray(value)) {
      return [...new Set(value.filter((root): root is string => typeof root === 'string' && root.length > 0))]
    }
  } catch {
    /* storage is optional */
  }
  return []
}

function saveCollapsedProjects(roots: string[]): void {
  try {
    localStorage.setItem(COLLAPSED_PROJECTS, JSON.stringify(roots))
  } catch {
    /* the sidebar still works for this session */
  }
}

/** How runs start until it is changed: what was chosen last, where it can be read. */
interface RunOptions {
  repoMap: boolean
  snapshot: boolean
  snapshotTriggerShare: number
  snapshotKeepShare: number
}

const isShare = (value: unknown): value is number => typeof value === 'number' && value > 0 && value < 1

export function readRunOptions(): RunOptions {
  let saved: Partial<Record<keyof RunOptions, unknown>> = {}
  try {
    saved = Object(JSON.parse(localStorage.getItem(OPTIONS) ?? '{}')) as typeof saved
  } catch {
    /* storage is optional */
  }
  return {
    repoMap: saved.repoMap === true,
    snapshot: saved.snapshot === true,
    snapshotTriggerShare: isShare(saved.snapshotTriggerShare) ? saved.snapshotTriggerShare : 0.5,
    snapshotKeepShare: isShare(saved.snapshotKeepShare) ? saved.snapshotKeepShare : 0.3
  }
}

function saveRunOptions({ repoMap, snapshot, snapshotTriggerShare, snapshotKeepShare }: RunOptions): void {
  try {
    localStorage.setItem(OPTIONS, JSON.stringify({ repoMap, snapshot, snapshotTriggerShare, snapshotKeepShare }))
  } catch {
    /* they still hold for this session */
  }
}

export const useCodingStore = create<CodingState>((set, get) => ({
  project: null,
  collapsedProjects: readCollapsedProjects(),
  runs: [],
  activeConversationId: null,
  initialized: false,
  starting: false,
  events: {},
  compactAsked: {},
  task: '',
  mode: 'inspect',
  terms: DEFAULT_TERMS,
  ...readRunOptions(),
  sandbox: null,
  capability: null,
  measure: null,
  changes: {},
  evidence: {},
  applyResults: {},
  busy: {},
  error: null,

  async init() {
    const { runs, lastProject } = await window.llama.coding.list()
    const state = get()
    set({ runs, initialized: true, project: state.initialized ? state.project : lastProject })
    void window.llama.coding.sandbox().then((sandbox) => set({ sandbox }))
    void window.llama.coding.measureState().then((measure) => set({ measure }))
    const conversations = groupCodingConversations(runs)
    const active = conversations.find((c) => c.id === state.activeConversationId)
    // New blank conversations are intentional; don't replace their draft on a tab switch.
    if (active) await get().open(active.id)
    else if (!state.initialized && conversations.length) {
      const recent = conversations.find((c) => c.projectRoot === lastProject) ?? conversations[0]
      if (recent) await get().open(recent.id)
    } else if (state.activeConversationId) set({ activeConversationId: null })
  },

  async pickProject() {
    if (get().starting) return
    const chosen = await window.llama.coding.pickProject()
    if (chosen && !get().starting) {
      if (chosen !== get().project) {
        set({ project: chosen, activeConversationId: null, terms: DEFAULT_TERMS, task: '', error: null })
      }
      get().expandProject(chosen)
    }
  },

  newConversation(root) {
    if (get().starting) return
    const project = root ?? get().project
    if (project) get().expandProject(project)
    set({ project, activeConversationId: null, task: '', terms: DEFAULT_TERMS, error: null })
  },

  toggleProjectCollapsed(root) {
    const collapsed = get().collapsedProjects
    const next = collapsed.includes(root) ? collapsed.filter((item) => item !== root) : [...collapsed, root]
    set({ collapsedProjects: next })
    saveCollapsedProjects(next)
  },

  expandProject(root) {
    const collapsed = get().collapsedProjects
    if (!collapsed.includes(root)) return
    const next = collapsed.filter((item) => item !== root)
    set({ collapsedProjects: next })
    saveCollapsedProjects(next)
  },

  setTask(task) {
    set({ task })
  },

  setMode(mode) {
    set({ mode })
  },

  setTerms(patch) {
    set({ terms: { ...get().terms, ...patch } })
  },

  setRepoMap(on) {
    set({ repoMap: on })
    saveRunOptions(get())
  },

  setSnapshot(on) {
    set({ snapshot: on })
    saveRunOptions(get())
  },

  setSnapshotShare(which, value) {
    if (!isShare(value)) return
    if (which === 'trigger') set({ snapshotTriggerShare: value })
    else set({ snapshotKeepShare: value })
    saveRunOptions(get())
  },

  async addReadRoot() {
    const dir = await window.llama.coding.pickReadRoot()
    if (!dir) return
    const { terms, project } = get()
    // The project is granted already; a folder inside it adds nothing.
    if (project && (dir === project || [`${project}/`, `${project}\\`].some((inside) => dir.startsWith(inside)))) return
    if (!terms.alsoRead.includes(dir)) set({ terms: { ...terms, alsoRead: [...terms.alsoRead, dir] } })
  },

  removeReadRoot(dir) {
    const { terms } = get()
    set({ terms: { ...terms, alsoRead: terms.alsoRead.filter((d) => d !== dir) } })
  },

  async loadCapability() {
    // Identifying a model hashes its file the first time, which takes a
    // while; the tab says so until this lands.
    set({ capability: null })
    try {
      const capability = await window.llama.coding.capability(useServerStore.getState().activeModel)
      set({ capability })
      // A mode the record refuses is not left selected.
      const { mode } = get()
      if (capability.state === 'measured' && capability.record.modes[mode].verdict === 'refused') set({ mode: 'inspect' })
    } catch (err) {
      set({ capability: { state: 'none' }, error: (err as Error).message })
    }
  },

  async startMeasure(model) {
    set({ error: null })
    try {
      set({ measure: await window.llama.coding.measure(model) })
    } catch (err) {
      set({ error: (err as Error).message })
    }
  },

  async cancelMeasure() {
    await window.llama.coding.cancelMeasure()
  },

  async loadChanges(runId) {
    const changes = await window.llama.coding.changes(runId)
    set({ changes: { ...get().changes, [runId]: changes } })
  },

  async loadEvidence(runId) {
    const evidence = await window.llama.coding.evidence(runId)
    if (evidence) set({ evidence: { ...get().evidence, [runId]: evidence } })
  },

  async checkBaseline(runId) {
    set({ busy: { ...get().busy, [runId]: true }, error: null })
    try {
      const evidence = await window.llama.coding.checkBaseline(runId)
      if (evidence) set({ evidence: { ...get().evidence, [runId]: evidence } })
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      const { [runId]: _done, ...rest } = get().busy
      set({ busy: rest })
    }
  },

  async apply(runId, options) {
    set({ busy: { ...get().busy, [runId]: true }, error: null })
    try {
      const result = await window.llama.coding.apply(runId, options)
      set({ applyResults: { ...get().applyResults, [runId]: result } })
      await get().loadChanges(runId)
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      const { [runId]: _done, ...rest } = get().busy
      set({ busy: rest })
    }
  },

  async undo(runId) {
    set({ busy: { ...get().busy, [runId]: true }, error: null })
    try {
      const result = await window.llama.coding.undo(runId)
      set({ applyResults: { ...get().applyResults, [runId]: result } })
      await get().loadChanges(runId)
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      const { [runId]: _done, ...rest } = get().busy
      set({ busy: rest })
    }
  },

  async discard(runId) {
    try {
      await window.llama.coding.discard(runId)
      set({ changes: { ...get().changes, [runId]: null }, error: null })
    } catch (err) {
      set({ error: (err as Error).message })
    }
  },

  async remove(runId) {
    try {
      await window.llama.coding.remove(runId)
    } catch (err) {
      set({ error: (err as Error).message })
      return
    }
    const state = get()
    const { [runId]: _events, ...events } = state.events
    const { [runId]: _changes, ...changes } = state.changes
    const { [runId]: _evidence, ...evidence } = state.evidence
    const { [runId]: _applied, ...applyResults } = state.applyResults
    const { [runId]: _busy, ...busy } = state.busy
    const runs = state.runs.filter((r) => r.id !== runId)
    const activeConversationId = runs.some((run) => conversationId(run) === state.activeConversationId) ? state.activeConversationId : null
    set({ events, changes, evidence, applyResults, busy, runs, activeConversationId, error: null })
  },

  async removeConversation(id) {
    const turns = get().runs.filter((run) => conversationId(run) === id)
    if (get().starting || turns.some((run) => run.outcome === 'running')) return
    for (const turn of turns) {
      await get().remove(turn.id)
      if (get().error) break
    }
  },

  async start() {
    const state = get()
    const { project, task, activeConversationId } = state
    if (!project || !task.trim() || state.starting || state.runs.some((r) => r.outcome === 'running') || state.measure?.state === 'running') return
    set({ starting: true, error: null })
    try {
      const run = await window.llama.coding.start({
        projectRoot: project,
        ...(activeConversationId ? { conversationId: activeConversationId } : {}),
        task: task.trim(),
        mode: state.mode,
        grant: state.terms,
        model: useServerStore.getState().activeModel ?? undefined,
        repoMap: state.repoMap,
        repoMapTool: state.repoMap,
        snapshot: state.snapshot,
        snapshotTriggerShare: state.snapshotTriggerShare,
        snapshotKeepShare: state.snapshotKeepShare
      })
      // A runs-changed event can precede the start reply (even the finished
      // event). Keep its newer summary and never insert the same run twice.
      set((current) => ({
        runs: current.runs.some((r) => r.id === run.id) ? current.runs : [...current.runs, run],
        activeConversationId: conversationId(run),
        project: run.projectRoot,
        task: '',
        error: null
      }))
      if (!activeConversationId) get().expandProject(run.projectRoot)
      await get().loadEvents(run.id)
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      set({ starting: false })
    }
  },

  async cancel(runId) {
    const id = runId ?? get().runs.find((run) => run.outcome === 'running')?.id
    if (id) await window.llama.coding.cancel(id)
  },

  async compact(runId) {
    const askedAt = get().events[runId]?.at(-1)?.seq ?? 0
    try {
      await window.llama.coding.compact(runId)
      set((current) => ({ compactAsked: { ...current.compactAsked, [runId]: askedAt } }))
    } catch (err) {
      set({ error: (err as Error).message })
    }
  },

  async decide(runId, approval, allow) {
    try {
      await window.llama.coding.decide(runId, approval, allow)
      return true
    } catch (err) {
      set({ error: (err as Error).message })
      return false
    }
  },

  async open(id) {
    if (get().starting) return
    const conversation = groupCodingConversations(get().runs).find((c) => c.id === id)
    if (!conversation) return
    const state = get()
    const switched = state.activeConversationId !== id
    set({ activeConversationId: id, project: conversation.projectRoot, ...(switched ? { task: '', terms: DEFAULT_TERMS, error: null } : {}) })
    await Promise.all(conversation.runs.map((run) => get().loadEvents(run.id)))
  },

  async loadEvents(runId) {
    // Always fetch and merge: what arrived live may be missing its head.
    const fromDisk = await window.llama.coding.get(runId)
    const live = get().events[runId] ?? []
    const bySeq = new Map<number, JournalEvent>()
    for (const e of [...fromDisk, ...live]) bySeq.set(e.seq, e)
    const merged = [...bySeq.values()].sort((a, b) => a.seq - b.seq)
    set({ events: { ...get().events, [runId]: merged } })
  },

  clearError() {
    set({ error: null })
  }
}))

/** Events and run summaries arrive from the main process; wire them in once. */
export function subscribeToCoding(): () => void {
  const offEvent = window.llama.coding.onEvent((event) => {
    const { events } = useCodingStore.getState()
    // Kept for every run, known or not: a journal is a few kilobytes, and an
    // event that arrives before the run's id does would otherwise be lost.
    const list = events[event.run] ?? []
    // Sequence numbers make a duplicate — a reconnect replaying an event
    // already applied — harmless.
    if (list.some((e) => e.seq === event.seq)) return
    useCodingStore.setState({ events: { ...events, [event.run]: [...list, event] } })
  })
  const offRuns = window.llama.coding.onRunsChanged((runs) => {
    const { activeConversationId } = useCodingStore.getState()
    const gone = activeConversationId !== null && !runs.some((r) => conversationId(r) === activeConversationId)
    useCodingStore.setState(gone ? { runs, activeConversationId: null } : { runs })
  })
  const offMeasure = window.llama.coding.onMeasure((measure) => {
    useCodingStore.setState({ measure })
    // A finished measurement is a new entry for the loaded file.
    if (measure.state === 'done') void useCodingStore.getState().loadCapability()
  })
  return () => {
    offEvent()
    offRuns()
    offMeasure()
  }
}
