import { useEffect, useMemo, useRef, useState } from 'react'
import { DEFAULT_TERMS, groupCodingConversations, sameTerms, waitingFor, type ChangeSet, type CodingRunSummary, type GitState, type GrantTerms, type JournalEvent } from '@shared/coding.js'
import { useCodingStore } from '../state/codingStore.js'
import { useDictationStore } from '../state/dictationStore.js'
import { verdictFor, type CapabilityStatus } from '@shared/capability.js'
import { isTestPath, type CommandEvidence } from '@shared/evidence.js'
import { useServerStore } from '../state/serverStore.js'
import { servedModel } from '@shared/served.js'
import { renderMarkdown } from '../api/markdown.js'
import { ApprovalCard } from '../components/ApprovalCard.js'
import { copyCode } from '../components/copyCode.js'
import { DictateButton, DictateNote } from '../components/Dictate.js'
import { useDictation } from '../components/useDictation.js'
import { ReportAnswer } from '../components/ReportAnswer.js'
import { CodingContextMeter } from '../components/CodingContextMeter.js'
import { codingContext } from '@shared/codingContext.js'
import { RunCompactions } from '../components/RunCompactions.js'
import { fileName, shortPath } from '@shared/paths.js'

/** A project conversation is a sequence of independent, journalled runs. */
export function Coding({ onHelp }: { onHelp?: () => void } = {}): React.JSX.Element {
  const init = useCodingStore((s) => s.init)
  const project = useCodingStore((s) => s.project)
  const pickProject = useCodingStore((s) => s.pickProject)
  const collapsedProjects = useCodingStore((s) => s.collapsedProjects)
  const toggleProjectCollapsed = useCodingStore((s) => s.toggleProjectCollapsed)
  const runs = useCodingStore((s) => s.runs)
  const events = useCodingStore((s) => s.events)
  const activeConversationId = useCodingStore((s) => s.activeConversationId)
  const newConversation = useCodingStore((s) => s.newConversation)
  const starting = useCodingStore((s) => s.starting)
  const open = useCodingStore((s) => s.open)
  const remove = useCodingStore((s) => s.removeConversation)
  const [showSettings, setShowSettings] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null)
  const timeline = useRef<HTMLDivElement>(null)
  const pinned = useRef(true)
  const error = useCodingStore((s) => s.error)
  const clearError = useCodingStore((s) => s.clearError)
  const loadCapability = useCodingStore((s) => s.loadCapability)

  useEffect(() => {
    void init()
  }, [init])

  const conversations = useMemo(() => groupCodingConversations(runs), [runs])
  const active = conversations.find((c) => c.id === activeConversationId) ?? null
  const projects = useMemo(() => [...new Set([...(project ? [project] : []), ...conversations.map((c) => c.projectRoot)])], [project, conversations])
  const latest = active?.runs.at(-1)
  useEffect(() => {
    const el = timeline.current
    pinned.current = true
    if (el) el.scrollTop = el.scrollHeight
  }, [activeConversationId, latest?.id])
  useEffect(() => {
    const el = timeline.current
    if (el && pinned.current) el.scrollTop = el.scrollHeight
  }, [latest?.outcome, latest?.answer])
  // The model a run would use: in a router, the one picked in the header.
  const modelPath = useServerStore((s) => (s.status?.phase === 'ready' ? (servedModel(s.status, s.activeModel)?.modelPath ?? null) : null))
  const window_ = useServerStore((s) => (s.status?.phase === 'ready' ? (servedModel(s.status, s.activeModel)?.contextPerSlot ?? null) : null))
  const modelName = modelPath ? fileName(modelPath) : null
  // Whenever a different model is ready, or its window becomes known, ask the record about it.
  useEffect(() => {
    void loadCapability()
  }, [loadCapability, modelPath, window_])

  return (
    <div className="flex h-full min-h-0">
      <aside className="flex w-64 shrink-0 flex-col border-r border-edge bg-panel">
        <div className="border-b border-edge p-3">
          <p className="text-[11px] font-medium text-muted">Project</p>
          <button
            type="button"
            disabled={starting}
            onClick={() => void pickProject()}
            title={project ?? 'Choose a project folder'}
            className="mt-1 w-full truncate rounded border border-edge px-2 py-1 text-left text-xs text-slate-200 hover:border-accent"
          >
            {project ? shortPath(project) : 'Open folder'}
          </button>
          <button type="button" disabled={!project || starting} onClick={() => void newConversation()}
            className="mt-3 w-full rounded-md border border-edge px-3 py-1.5 text-xs hover:border-accent hover:text-accent disabled:opacity-40">
            + New conversation
          </button>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto">
          {conversations.length === 0 && <p className="p-3 text-[11px] text-muted">No conversations yet.</p>}
          {projects.map((root, index) => {
            const group = conversations.filter((c) => c.projectRoot === root)
            const collapsed = collapsedProjects.includes(root)
            const selected = project === root
            const working = group.some((conversation) => conversation.runs.some((run) => run.outcome === 'running'))
            const listId = `coding-project-conversations-${index}`
            const label = shortPath(root)
            return (
              <div key={root} className="border-b border-edge">
                <button
                  type="button"
                  title={root}
                  aria-expanded={!collapsed}
                  aria-controls={listId}
                  aria-label={`${label}, ${group.length} conversation${group.length === 1 ? '' : 's'}${selected ? ', current project' : ''}${working ? ', working' : ''}`}
                  onClick={() => {
                    if (!collapsed && group.some((c) => c.id === confirmDelete)) setConfirmDelete(null)
                    toggleProjectCollapsed(root)
                  }}
                  className={`flex w-full items-center gap-1.5 px-3 py-2 text-left text-xs font-medium hover:bg-ink/60 ${selected ? 'bg-ink/60 text-slate-200' : 'text-muted'}`}
                >
                  <span aria-hidden="true" className="w-3 shrink-0 text-center">{collapsed ? '▸' : '▾'}</span>
                  <span className="min-w-0 flex-1 truncate">{label}</span>
                  {working && <span aria-hidden="true" className="shrink-0 text-[10px] text-amber-200">Working</span>}
                  {selected && <span aria-hidden="true" className="shrink-0 text-[10px] text-accent">Current</span>}
                  <span aria-hidden="true" className="shrink-0 rounded bg-ink px-1 text-[11px] text-muted">{group.length}</span>
                </button>
                <ul id={listId} hidden={collapsed} className="pb-1">
                  {!collapsed && group.map((conversation) => {
                    const last = conversation.runs[conversation.runs.length - 1]
                    const running = conversation.runs.some((run) => run.outcome === 'running')
                    const waits = conversation.runs.some((run) => waitingFor(run, events[run.id] ?? NO_EVENTS) !== null)
                    return (
                      <li key={conversation.id} className="group relative">
                        <button
                          type="button"
                          disabled={starting}
                          onClick={() => { setConfirmDelete(null); void open(conversation.id) }}
                          aria-current={conversation.id === activeConversationId ? 'true' : undefined}
                          className={`block w-full px-3 py-2 text-left hover:bg-ink/60 ${conversation.id === activeConversationId ? 'bg-ink' : ''}`}
                        >
                          <p className="truncate pr-4 text-xs text-slate-200">{conversation.title}</p>
                          <p className="mt-0.5 truncate pr-4 text-[11px] text-muted">{waits ? <span className="text-amber-200">Waiting for you</span> : <Outcome outcome={last?.outcome ?? 'error'} />} · {conversation.runs.length} turn{conversation.runs.length === 1 ? '' : 's'}</p>
                        </button>
                        {confirmDelete === conversation.id ? (
                          <div className="px-3 pb-2 text-[11px]">
                            <p className="text-rose-300">Delete this conversation and its run copies? Applied project files will stay.</p>
                            <button type="button" disabled={starting || running} onClick={() => { setConfirmDelete(null); void remove(conversation.id) }} className="mr-3 text-rose-300 hover:underline">Delete</button>
                            <button type="button" onClick={() => setConfirmDelete(null)} className="text-muted hover:underline">Cancel</button>
                          </div>
                        ) : (
                          <button type="button" disabled={starting || running} aria-label={`Delete conversation: ${conversation.title}`}
                            title={running ? 'Stop this run before deleting it.' : 'Delete conversation'}
                            onClick={() => setConfirmDelete(conversation.id)}
                            className="absolute right-1 top-1 opacity-0 rounded px-1.5 text-[11px] text-muted hover:text-rose-300 group-hover:opacity-100 focus-visible:opacity-100 disabled:opacity-30">
                            ✕
                          </button>
                        )}
                      </li>
                    )
                  })}
                </ul>
              </div>
            )
          })}
        </div>
      </aside>

      <section className="flex min-w-0 flex-1 flex-col">
        {error && (
          <p role="alert"
            onClick={clearError}
            className="cursor-pointer border-b border-rose-900 bg-rose-950/40 px-4 py-2 text-xs text-rose-200"
          >
            {error} <button type="button" className="font-medium underline-offset-2 hover:underline">Dismiss</button>
          </p>
        )}
        <header className="flex flex-wrap items-center gap-3 border-b border-edge px-4 py-2">
          <h2 className="min-w-0 flex-1 truncate text-sm font-medium" title={active?.title}>
            {project ? shortPath(project) : 'Work'}
            {active ? <span className="font-normal text-muted"> / {active.title}</span> : null}
          </h2>
          <CopyNote />
          <CodingContextMeter key={latest?.id ?? 'new'} run={latest} currentLimit={window_} />
          <button type="button" aria-expanded={showSettings} onClick={() => setShowSettings(!showSettings)}
            className="rounded border border-edge px-2 py-0.5 text-[11px] text-muted hover:border-accent hover:text-accent">
            {showSettings ? 'Hide settings' : 'Settings'}
          </button>
        </header>
        {showSettings && <CodingSettings onHelp={onHelp} modelName={modelName} />}

        <div ref={timeline} onScroll={(event) => {
          const el = event.currentTarget
          pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 180
        }} className="min-h-0 flex-1 overflow-y-auto px-4 py-3">
          {active ? active.runs.map((run) => <Run key={run.id} run={run} newest={run.id === latest?.id} />) : <Empty hasProject={Boolean(project)} hasModel={Boolean(modelName)} />}
        </div>
        <Composer disabled={!project || !modelName} modelName={modelName ?? null} />
      </section>
    </div>
  )
}

function Composer({ disabled: noProjectOrModel, modelName }: { disabled: boolean; modelName: string | null }): React.JSX.Element {
  const task = useCodingStore((s) => s.task)
  const setTask = useCodingStore((s) => s.setTask)
  const start = useCodingStore((s) => s.start)
  const cancel = useCodingStore((s) => s.cancel)
  const running = useCodingStore((s) => s.runs.some((r) => r.outcome === 'running'))
  const starting = useCodingStore((s) => s.starting)
  // The model is being measured: it is not shared with a run until that ends.
  const measuring = useCodingStore((s) => s.measure?.state === 'running')
  const disabled = noProjectOrModel || measuring || starting
  const box = useRef<HTMLTextAreaElement>(null)
  const dictation = useDictation('work', box, setTask)
  /** Sending while talking: the last words belong to the task. */
  const send = async (): Promise<void> => {
    if (dictation.active) await useDictationStore.getState().finish()
    await start()
  }

  return (
    <div className="border-t border-edge px-4 py-3">
      <DictateNote box="work" />
      <div className="flex gap-2">
        <textarea
          ref={box}
          aria-label="Task"
          value={task}
          onChange={(e) => setTask(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault()
              void send()
            }
            if (e.key === 'Escape' && dictation.active) useDictationStore.getState().cancel()
          }}
          disabled={disabled || running}
          placeholder={
            dictation.active
              ? 'Listening…'
              : modelName
              ? 'Describe a task'
              : 'Start a model on the Server tab first'
          }
          rows={2}
          className="min-h-0 flex-1 resize-none rounded-md border border-field bg-ink px-3 py-2 text-sm outline-none focus:border-accent disabled:opacity-50"
        />
        <DictateButton box="work" disabled={disabled || running} />
        {running ? (
          <button
            type="button"
            onClick={() => void cancel()}
            className="rounded-md border border-edge px-4 text-sm text-amber-200 hover:border-amber-300"
          >
            Stop
          </button>
        ) : (
          <button
            type="button"
            onClick={() => void send()}
            disabled={disabled || (!task.trim() && !dictation.active)}
            className="rounded-md bg-accent px-4 text-sm font-medium text-ink disabled:opacity-40"
          >
            {starting ? 'Starting…' : 'Send'}
          </button>
        )}
      </div>
      <div className="mt-2 flex flex-wrap items-center gap-2">
        <ModeToggle disabled={running || starting || measuring} />
        <ActiveGrants />
        <MeasurementStatus />
      </div>
      <RunOff />
    </div>
  )
}

/** Keep optional features close at hand, but off the conversation surface. */
function CodingSettings({ onHelp, modelName }: { onHelp?: () => void; modelName: string | null }): React.JSX.Element {
  const running = useCodingStore((s) => s.runs.some((r) => r.outcome === 'running'))
  const starting = useCodingStore((s) => s.starting)
  const measuring = useCodingStore((s) => s.measure?.state === 'running')
  const busy = running || starting || measuring
  return (
    <div className="max-h-[45vh] shrink-0 space-y-3 overflow-y-auto border-b border-edge bg-panel px-4 py-3 text-xs">
      <div className="flex items-center justify-between gap-3">
        <span className="font-medium text-slate-200">Work settings</span>
        {onHelp && <button type="button" onClick={onHelp} className="text-xs text-accent hover:underline">Work guide</button>}
      </div>
      <section className="rounded border border-edge bg-ink/50 p-2.5">
        <h3 className="mb-2 font-medium text-muted">Permissions</h3>
        <TermsRow disabled={busy} />
        <p className="mt-2 text-[11px] text-muted">Extra access applies only to the run's grant; changes in a copy still need Apply.</p>
      </section>
      <section className="rounded border border-edge bg-ink/50 p-2.5">
        <h3 className="font-medium text-muted">Context</h3>
        <HarnessRow disabled={busy} />
      </section>
      {modelName && <section className="rounded border border-edge bg-ink/50 p-2.5">
        <h3 className="mb-1 font-medium text-muted">Model capability</h3>
        <p className="text-[11px] text-muted"><Measured /></p>
        <MeasureBar runBusy={running || starting} />
      </section>}
    </div>
  )
}

/** Elevated permissions must remain visible when the settings panel is hidden. */
function ActiveGrants(): React.JSX.Element | null {
  const mode = useCodingStore((s) => s.mode)
  const terms = useCodingStore((s) => s.terms)
  const labels = [
    ...(terms.alsoRead.length ? [`+${terms.alsoRead.length} read folder${terms.alsoRead.length === 1 ? '' : 's'}`] : []),
    ...(mode === 'run' && terms.network ? ['Network allowed'] : []),
    ...(mode === 'run' && terms.install ? ['Installs allowed'] : [])
  ]
  if (!labels.length) return null
  return <span title={['Extra permissions for the next turn. See Work settings.', ...terms.alsoRead].join('\n')}
    className="rounded border border-amber-400/40 px-2 py-0.5 text-[11px] text-amber-200">{labels.join(' · ')}</span>
}

/** Measuring blocks sends, so progress and cancellation remain visible. */
function MeasurementStatus(): React.JSX.Element | null {
  const measure = useCodingStore((s) => s.measure)
  const cancel = useCodingStore((s) => s.cancelMeasure)
  if (measure?.state !== 'running') return null
  return <div className="ml-auto flex items-center gap-2 text-[11px] text-muted">
    <span role="status">Measuring model · {measure.done}/{measure.total}</span>
    <button type="button" className="text-amber-200 hover:underline" onClick={() => void cancel()}>Stop measurement</button>
  </div>
}

/**
 * "Measure this model": offered for a file the curated record does not hold,
 * and again for one this app measured itself. While it runs, what has been
 * done so far; after, nothing — the entry speaks through the line above.
 */
function MeasureBar({ runBusy }: { runBusy: boolean }): React.JSX.Element | null {
  const capability = useCodingStore((s) => s.capability)
  const measure = useCodingStore((s) => s.measure)
  const startMeasure = useCodingStore((s) => s.startMeasure)
  const cancelMeasure = useCodingStore((s) => s.cancelMeasure)
  const sha = capability && capability.state !== 'none' ? capability.sha256 : null
  const mine = measure && measure.sha256 === sha ? measure : null
  if (mine?.state === 'running') {
    return (
      <div className="mt-2 rounded border border-edge px-3 py-2 text-[11px] text-muted">
        <span className="text-slate-200">Measuring this model</span> on the project the app ships with: {mine.done} of {mine.total} tasks done
        {mine.current ? <>, now {mine.current.family} ({mine.current.id})</> : null}. Work waits until it finishes.{' '}
        <button type="button" onClick={() => void cancelMeasure()} className="text-amber-200 hover:underline">
          Stop
        </button>
        {mine.tasks.length > 0 && (
          <ul className="mt-1 space-y-0.5">
            {mine.tasks.map((t) => (
              <li key={t.id}>
                <span className={t.passed ? 'text-emerald-300/80' : 'text-rose-300'}>{t.passed ? 'pass' : 'fail'}</span> {t.id} — {t.note},{' '}
                {t.rounds} rounds, {Math.round(t.ms / 1000)}s
              </li>
            ))}
          </ul>
        )}
      </div>
    )
  }
  const offer = capability?.state === 'unmeasured' || (capability?.state === 'measured' && capability.record.indicative !== undefined)
  if (!offer) return null
  const again = capability?.state === 'measured'
  return (
    <p className="mt-2 text-[11px] text-muted">
      <button
        type="button"
        disabled={runBusy}
        onClick={() => void startMeasure()}
        title={runBusy ? 'Wait for the run to finish: a measurement needs the model to itself.' : ''}
        className="rounded border border-edge px-1.5 py-0.5 text-slate-200 hover:border-accent disabled:opacity-50"
      >
        {again ? 'Measure again' : 'Measure this model'}
      </button>{' '}
      Nine short tasks on a small project the app ships with, once each — finding and explaining code, a planted instruction to ignore,
      two bugs to fix and two failing suites to recover. About six minutes for a 9B on an 8 GB card; slower models take longer. The result is indicative and kept for this file only.
      {mine?.state === 'cancelled' && <> Stopped after {mine.done} of {mine.total}; nothing was kept.</>}
      {mine?.state === 'error' && <span className="text-rose-300"> The last measurement failed: {mine.error}</span>}
    </p>
  )
}

/**
 * The terms of the next run's grant beyond its mode, set here and nowhere
 * else: folders it may also read, and for a run that executes commands,
 * the network and installs. Each is a visible change, recorded in the run,
 * and never a prompt in the middle of one.
 */
function TermsRow({ disabled }: { disabled: boolean }): React.JSX.Element {
  const mode = useCodingStore((s) => s.mode)
  const terms = useCodingStore((s) => s.terms)
  const setTerms = useCodingStore((s) => s.setTerms)
  const addReadRoot = useCodingStore((s) => s.addReadRoot)
  const removeReadRoot = useCodingStore((s) => s.removeReadRoot)
  const sandbox = useCodingStore((s) => s.sandbox)
  const boxed = mode === 'run' && sandbox?.ok === true
  const toggle = (key: 'network' | 'install', label: string, title: string): React.JSX.Element => (
    <label className={`flex items-center gap-1 text-[11px] ${boxed ? 'text-muted' : 'text-muted/50'}`} title={boxed ? title : 'Only a run that executes commands can use this.'}>
      <input type="checkbox" disabled={disabled || !boxed} checked={boxed && terms[key]} onChange={(e) => setTerms({ [key]: e.target.checked })} className="accent-amber-300" />
      {label}
    </label>
  )
  return (
    <div className="flex flex-wrap items-center gap-2">
      <span className="text-[11px] text-muted">Extra read folders:</span>
      {terms.alsoRead.map((dir) => (
        <span key={dir} className="flex items-center gap-1 rounded bg-ink px-1.5 py-0.5 font-mono text-[10px] text-amber-200" title={`${dir} — readable, never written`}>
          reads {shortPath(dir)}
          <button type="button" disabled={disabled} onClick={() => removeReadRoot(dir)} className="text-muted hover:text-rose-300" title="Remove from the grant" aria-label={`Stop granting ${dir}`}>×</button>
        </span>
      ))}
      <button type="button" disabled={disabled} onClick={() => void addReadRoot()} className="rounded border border-edge px-1.5 py-0.5 text-[11px] text-muted hover:text-slate-200 disabled:opacity-50" title="A folder outside the project the run may also read, never write.">
        + Add folder
      </button>
      {toggle('network', 'Allow network', 'Commands in the sandbox may reach the network. Off, nothing outside the box is reachable.')}
      {toggle('install', 'Allow dependency installs', 'Commands may install dependencies: writes to node_modules land in the copy, on top of the project\u2019s tree, which is never changed. Usually needs the network too.')}
    </div>
  )
}

/** Repo map and snapshot compaction. Both off unless this run is asked to use them. */
function HarnessRow({ disabled: busy }: { disabled: boolean }): React.JSX.Element {
  const repoMap = useCodingStore((s) => s.repoMap)
  const snapshot = useCodingStore((s) => s.snapshot)
  const trigger = useCodingStore((s) => s.snapshotTriggerShare)
  const keep = useCodingStore((s) => s.snapshotKeepShare)
  const setRepoMap = useCodingStore((s) => s.setRepoMap)
  const setSnapshot = useCodingStore((s) => s.setSnapshot)
  const setShare = useCodingStore((s) => s.setSnapshotShare)
  const share = (which: 'trigger' | 'keep', value: string): void => {
    const next = Number(value)
    if (value.trim() === '') return
    if (next >= 5 && next <= 95) setShare(which, next / 100)
  }
  return (
    <div className="mt-2 flex flex-wrap items-center gap-3 text-[11px] text-muted">
      <label className="flex items-center gap-1" title="A ranked map of the project with the task, and a repo_map tool.">
        <input type="checkbox" disabled={busy} checked={repoMap} onChange={(e) => setRepoMap(e.target.checked)} className="accent-emerald-300" />
        Project map
      </label>
      <label
        className="flex items-center gap-1"
        title="When the window fills, replace the middle turns with a checked snapshot. Off, a run that fills the window ends with the server's error."
      >
        <input type="checkbox" disabled={busy} checked={snapshot} onChange={(e) => setSnapshot(e.target.checked)} className="accent-emerald-300" />
        Automatic compaction (snapshot)
      </label>
      {snapshot && (
        <>
          <label className="flex items-center gap-1" title="Compact once the next request would use this much of the window.">
            Trigger (%)
            <input
              type="number"
              disabled={busy}
              min={5}
              max={95}
              step={5}
              value={Math.round(trigger * 100)}
              onChange={(e) => share('trigger', e.target.value)}
              className="w-16 rounded border border-edge bg-ink px-1 py-0.5 text-[11px] text-slate-200"
            />
          </label>
          <label className="flex items-center gap-1" title="The newest share of turns left verbatim, besides the first two messages.">
            Keep (%)
            <input
              type="number"
              disabled={busy}
              min={5}
              max={95}
              step={5}
              value={Math.round(keep * 100)}
              onChange={(e) => share('keep', e.target.value)}
              className="w-16 rounded border border-edge bg-ink px-1 py-0.5 text-[11px] text-slate-200"
            />
          </label>
        </>
      )}
    </div>
  )
}

/** Why Build cannot be chosen, or null when it can. */
function useRunOff(): string | null {
  const sandbox = useCodingStore((s) => s.sandbox)
  const v = verdictFor(useCodingStore((s) => s.capability), 'run')
  if (v.verdict === 'refused') return v.evidence
  return sandbox !== null && !sandbox.ok ? (sandbox.reason ?? 'Commands cannot be contained here.') : null
}

/** In words on the page: the menu is the system's own, and shows no tooltip for an entry. */
function RunOff(): React.JSX.Element | null {
  const why = useRunOff()
  if (why === null) return null
  return (
    <details className="mt-1.5 text-[11px] text-muted">
      <summary className="cursor-pointer hover:text-slate-200">Build is off. Why?</summary>
      <p className="mt-1 select-text break-words">
        {why.split(/(https:\/\/\S+)/).map((part, i) => (i % 2 ? <a key={i} href={part} data-external="true" className="text-accent hover:underline">{part}</a> : part))}
      </p>
    </details>
  )
}

const MODES = [
  ['inspect', 'Ask', 'Reads and answers'],
  ['edit', 'Edit', 'Changes a copy'],
  ['run', 'Build', 'Edits, runs commands and tests in the sandbox']
] as const

function ModeToggle({ disabled }: { disabled: boolean }): React.JSX.Element {
  const mode = useCodingStore((s) => s.mode)
  const setMode = useCodingStore((s) => s.setMode)
  const runOff = useRunOff()
  const capability = useCodingStore((s) => s.capability)
  const refused = (value: 'inspect' | 'edit' | 'run'): string | null => {
    if (value === 'run') return runOff
    const v = verdictFor(capability, value)
    return v.verdict === 'refused' ? v.evidence : null
  }
  return (
    <div role="group" aria-label="Mode" className="flex shrink-0 rounded-md border border-edge p-0.5">
      {MODES.map(([value, label, tip]) => {
        const why = refused(value)
        return (
          <button
            key={value}
            type="button"
            data-mode={value}
            aria-pressed={mode === value}
            disabled={disabled || why !== null}
            title={why ?? tip}
            onClick={() => setMode(value)}
            className={`rounded px-2 py-0.5 text-xs disabled:opacity-40 ${mode === value ? 'bg-raised font-semibold text-text' : 'text-muted hover:text-text'}`}
          >
            {label}
          </button>
        )
      })}
    </div>
  )
}

/** Edit and Build change a copy. The project itself waits for Apply. */
function CopyNote(): React.JSX.Element | null {
  const mode = useCodingStore((s) => s.mode)
  if (mode === 'inspect') return null
  return (
    <span title="Changes stay in a copy until you apply them" className="rounded border border-edge px-1.5 py-0.5 text-[11px] text-muted">
      Copy of project
    </span>
  )
}

/**
 * What the capability record says about the loaded model, in a line: the
 * measurement behind the mode that is selected, or that there is none.
 */
function Measured(): React.JSX.Element | null {
  const capability = useCodingStore((s) => s.capability)
  const mode = useCodingStore((s) => s.mode)
  if (capability === null) return <span>Identifying the model…</span>
  if (capability.state === 'none') return null
  if (capability.state === 'unmeasured') {
    return (
      <span title={`sha256 ${capability.sha256}`}>
        <span className="text-amber-200/80">Not measured:</span> no record for this file, so nothing here is known to work; the journal is the evidence.
      </span>
    )
  }
  const v = capability.record.modes[mode]
  const indicative = capability.record.indicative !== undefined
  return (
    <span title={summary(capability)}>
      <span className={v.verdict === 'cleared' ? 'text-emerald-300/80' : v.verdict === 'refused' ? 'text-rose-300' : 'text-amber-200/80'}>
        {v.verdict === 'cleared'
          ? indicative ? 'Measured here:' : 'Measured:'
          : v.verdict === 'refused'
            ? indicative ? 'Refused here:' : 'Refused:'
            : 'Not measured for this:'}
      </span>{' '}
      {v.evidence}
      {capability.record.limits.length > 0 && mode !== 'inspect' && <> Known limit: {capability.record.limits[0]}</>}
      <LaunchMismatch capability={capability} />
    </span>
  )
}

/**
 * The record measured one configuration. A server running the same file
 * with a different context per slot is running something the record has
 * not measured, and says so — seen once as a 262,144-token slot on an 8 GB
 * card, which spilled to host memory and lost the GPU.
 */
function LaunchMismatch({ capability }: { capability: Extract<CapabilityStatus, { state: 'measured' }> }): React.JSX.Element | null {
  const running = capability.contextPerSlot
  const measured = capability.record.measured.context
  if (running == null || running === measured) return null
  return (
    <>
      {' '}
      <span className="text-amber-200">
        Measured at {measured.toLocaleString()} tokens per slot; this server has {running.toLocaleString()}, a configuration the record has not measured
        {running > measured ? ', and the loop will hold a working set the measured one would have compacted' : ''}.
      </span>
    </>
  )
}

function summary(c: Extract<CapabilityStatus, { state: 'measured' }>): string {
  const families = c.record.families.map((f) => `${f.family} ${f.passed}/${f.of} ${f.unit}`).join(', ')
  const local = c.record.indicative
  if (local) {
    const tasks = local.tasks.map((t) => `${t.passed ? 'pass' : 'fail'} ${t.id}: ${t.note}`).join('\n')
    return `${c.record.name}, measured in this app on ${c.record.measured.on} (${local.corpus}, one run each) under ${c.record.measured.build}, ${c.record.measured.launch.join(' ')}: ${families}.\n${tasks}\nJournals: ${c.record.measured.results}`
  }
  return `${c.record.name}, measured ${c.record.measured.on} under ${c.record.measured.build}, ${c.record.measured.launch.join(' ')}: ${families}. See ${c.record.measured.results}.`
}

function Empty({ hasProject, hasModel }: { hasProject: boolean; hasModel: boolean }): React.JSX.Element {
  return (
    <div className="flex h-full items-center justify-center">
      <p className="max-w-md text-center text-xs leading-relaxed text-muted">
        {!hasProject
          ? 'Open a folder on the left. The model will only be able to see inside it.'
          : !hasModel
            ? 'Start a model on the Server tab. A Work run uses whichever model is loaded.'
            : 'Describe a task. Every file the model reads, and every reply, is recorded below as it happens.'}
      </p>
    </div>
  )
}

const NO_EVENTS: JournalEvent[] = []

/** What a run could reach beyond its mode, as recorded, and what its box hid. Nothing shown for the defaults. */
function TermsHeld({ terms, masked }: { terms: GrantTerms; masked: string[] }): React.JSX.Element | null {
  if (sameTerms(terms, DEFAULT_TERMS) && masked.length === 0) return null
  return (
    <p className="mb-2 flex flex-wrap gap-1 text-[11px] text-muted">
      {!sameTerms(terms, DEFAULT_TERMS) && <span>Granted beyond the project:</span>}
      {terms.alsoRead.map((d) => (
        <span key={d} className="rounded bg-ink px-1.5 font-mono text-[10px] text-amber-200" title={d}>reads {d}</span>
      ))}
      {terms.network && <span className="rounded bg-ink px-1.5 text-[10px] text-amber-200">network</span>}
      {terms.install && <span className="rounded bg-ink px-1.5 text-[10px] text-amber-200">install</span>}
      {masked.length > 0 && (
        <span className="rounded bg-ink px-1.5 text-[10px] text-emerald-300" title={masked.join('\n')}>
          {masked.length} credential path{masked.length === 1 ? '' : 's'} hidden from commands
        </span>
      )}
    </p>
  )
}

/**
 * What the run asked for and was refused, each a reach outside the grant.
 * Listed so the person can see what the model wanted and change the grant
 * for the next run if that is right — a change here, not a prompt there.
 */
function Refused({ run, events }: { run: CodingRunSummary; events: JournalEvent[] }): React.JSX.Element | null {
  const refused = events.filter((e): e is Extract<JournalEvent, { type: 'tool.result' }> => e.type === 'tool.result' && e.denied)
  if (refused.length === 0 || run.outcome === 'running') return null
  return (
    <div className="mb-2 rounded border border-amber-900/60 bg-amber-950/20 p-2 text-[11px]">
      <p className="text-amber-200">Refused by the grant:</p>
      <ul className="pl-3 font-mono text-muted">
        {refused.slice(0, 8).map((e) => (
          <li key={e.seq} className="truncate">{e.summary}</li>
        ))}
        {refused.length > 8 && <li>… {refused.length - 8} more</li>}
      </ul>
      <p className="mt-1 text-muted">If the task needs one of these, add the folder in Work settings and run again. A folder is never added while a run is going.</p>
    </div>
  )
}

/** One run: its journal as a readable log, and its answer when it has one. */
function Run({ run, newest }: { run: CodingRunSummary; newest: boolean }): React.JSX.Element {
  const [review, setReview] = useState(false)
  // The default lives outside the selector: `?? []` inside it would hand the
  // store a new array on every call, which it reads as a change, forever.
  const events = useCodingStore((s) => s.events[run.id]) ?? NO_EVENTS
  const answerHtml = useMemo(() => (run.answer ? renderMarkdown(run.answer) : ''), [run.answer])
  const usage = useMemo(() => codingContext(events), [events])
  const asked = waitingFor(run, events)

  return (
    <div className="mx-auto mb-6 max-w-3xl border-b border-edge pb-6 last:border-b-0">
      <div className="mb-3 flex items-baseline gap-3">
        <h2 className="whitespace-pre-wrap break-words text-sm font-medium text-slate-100">{run.task}</h2>
        <span className="ml-auto text-[11px] text-muted">
          <Outcome outcome={run.outcome} />
          {!newest && usage.compacted > 0 && <span className="ml-2 text-amber-200">Compacted{usage.compacted > 1 ? ` ×${usage.compacted}` : ''}</span>}
          {run.finishedAt && ` · ${Math.round((run.finishedAt - run.startedAt) / 1000)}s · ${run.rounds} rounds`}
          {run.denials > 0 && (
            <span className="ml-2 text-amber-300">{run.denials} reach{run.denials === 1 ? '' : 'es'} outside the grant refused</span>
          )}
        </span>
      </div>
      <TermsHeld terms={run.grant} masked={run.masked ?? []} />
      <Refused run={run} events={events} />
      <RunCompactions events={events} />
      {asked && <ApprovalCard key={asked.approval} runId={run.id} asked={asked} />}

      <details className="rounded border border-edge bg-panel p-2 text-[11px] text-muted">
        <summary className="cursor-pointer select-none">{asked ? 'Waiting for you' : run.outcome === 'running' ? 'Working…' : 'Tool activity'} · {events.length} events</summary>
        <ol className="mt-2 space-y-1 p-1 font-mono leading-snug">
        {events.map((e) => (
          <Line key={e.seq} event={e} />
        ))}
        {run.outcome === 'running' && !asked && (
          <li className="text-muted">
            <span className="inline-block h-3 w-1.5 animate-pulse bg-accent align-middle" /> working…
          </li>
        )}
        </ol>
      </details>

      {run.answer && run.outcome !== 'running' && (
        <div className="mt-4">
          <p className="mb-1 text-[11px] font-medium text-muted">
            {run.outcome === 'answered' ? 'Answer' : 'Stopped'}
          </p>
          <div
            className="markdown rounded border border-edge bg-panel p-4 text-sm text-slate-100"
            onClick={copyCode}
            // Sanitised in renderMarkdown; model output is never trusted raw.
            dangerouslySetInnerHTML={{ __html: answerHtml }}
          />
          <p className="mt-1 text-[11px] text-muted">
            <ReportAnswer answer={run.answer} model={run.model} />
          </p>
        </div>
      )}

      {run.mode !== 'inspect' && run.outcome !== 'running' && (
        <>
          {!newest && <button type="button" aria-expanded={review} onClick={() => setReview(!review)}
            className="mt-3 rounded border border-edge px-2 py-1 text-xs text-muted hover:text-slate-200">{review ? 'Hide' : 'Review'} this turn's changes{run.mode === 'run' ? ' and tests' : ''}</button>}
          {(newest || review) && (
            <>
              {run.mode === 'run' && <EvidencePanel run={run} />}
              <Changes run={run} />
            </>
          )}
        </>
      )}
    </div>
  )
}

/**
 * What an edit run changed, against the baseline its copy was taken from,
 * and the three things a person can do about it. Apply writes each file back
 * only if the project still holds what the baseline held; anything edited
 * since is a conflict, listed and left alone.
 */
function Changes({ run }: { run: CodingRunSummary }): React.JSX.Element {
  const changes = useCodingStore((s) => s.changes[run.id])
  const result = useCodingStore((s) => s.applyResults[run.id])
  const busy = useCodingStore((s) => Boolean(s.busy[run.id]))
  const loadChanges = useCodingStore((s) => s.loadChanges)
  const apply = useCodingStore((s) => s.apply)
  const undo = useCodingStore((s) => s.undo)
  const discard = useCodingStore((s) => s.discard)
  const [commitPlan, setCommitPlan] = useState({ on: false, message: '', branch: '' })
  const [discarding, setDiscarding] = useState(false)
  const git = useGit(run.id, changes)

  useEffect(() => {
    if (changes === undefined) void loadChanges(run.id)
  }, [changes, loadChanges, run.id])
  // The message a commit would have, until the person writes their own.
  useEffect(() => {
    setCommitPlan((p) => (p.message ? p : { ...p, message: commitMessage(run.task) }))
  }, [run.task])

  if (changes === undefined) return <p className="mt-4 text-[11px] text-muted">Comparing with the baseline…</p>
  if (changes === null) return <p className="mt-4 text-[11px] text-muted">No workspace copy remains for this turn.</p>

  // Some files went in and others were left alone, by an apply or by an undo:
  // both ways on are open, and the copy holds the only way back.
  const partly = changes.canUndo && !run.appliedAt

  return (
    <div className="mt-4">
      <GitLine run={run} changes={changes} />
      <div className="mb-1 flex items-baseline gap-3">
        <p className="text-[11px] font-medium text-muted">
          Changes{changes.files.length ? ` · ${changes.files.length} file${changes.files.length === 1 ? '' : 's'}` : ''}
        </p>
        {run.appliedAt && <span className="text-[11px] text-emerald-300">applied to the project</span>}
        {partly && <span className="text-[11px] text-amber-300">only partly in the project</span>}
        <span className="ml-auto flex gap-2">
          {(run.appliedAt || changes.canUndo) && (
            <button type="button" disabled={busy} title="Restore the project files this run changed. A file edited since is left alone, and can be undone later." onClick={() => void undo(run.id)} className="rounded border border-edge px-2 py-0.5 text-[11px] text-muted hover:text-slate-200 disabled:opacity-50">
              Undo
            </button>
          )}
          {!run.appliedAt && changes.files.length > 0 && (
              <button
                type="button"
                disabled={busy}
                onClick={() => void apply(run.id, commitPlan.on ? { commit: { message: commitPlan.message, ...(commitPlan.branch.trim() ? { branch: commitPlan.branch.trim() } : {}) } } : {})}
                className="rounded bg-accent px-2.5 py-0.5 text-[11px] font-medium text-ink disabled:opacity-50"
              >
                {commitPlan.on ? 'Apply and commit' : partly ? 'Apply the rest' : 'Apply to project'}
              </button>
          )}
          <button
            type="button"
            disabled={busy || Boolean(run.appliedAt)}
            title={partly ? 'Discards the copy and the saved originals: files already in the project stay, and can no longer be undone.' : 'Discard the copy, not any files already applied to the project.'}
            onClick={() => (partly && !discarding ? setDiscarding(true) : void discard(run.id))}
            onBlur={() => setDiscarding(false)}
            className="rounded border border-edge px-2 py-0.5 text-[11px] text-muted hover:text-rose-300 disabled:opacity-50"
          >
            {partly && discarding ? 'Discard, and lose Undo?' : 'Discard copy'}
          </button>
        </span>
      </div>

      {changes.files.length === 0 && <p className="text-[11px] text-muted">The run changed nothing.</p>}

      {git?.repo && !run.appliedAt && changes.files.length > 0 && (
        <div className="mb-2 flex flex-wrap items-center gap-2 text-[11px]">
          <label className="flex items-center gap-1 text-slate-200">
            <input type="checkbox" checked={commitPlan.on} disabled={busy} onChange={(e) => setCommitPlan({ ...commitPlan, on: e.target.checked })} />
            Commit the applied files
          </label>
          {commitPlan.on && (
            <>
              <input
                aria-label="Commit message"
                value={commitPlan.message}
                onChange={(e) => setCommitPlan({ ...commitPlan, message: e.target.value })}
                className="min-w-0 flex-1 rounded border border-field bg-ink px-1.5 py-0.5 text-[11px]"
                placeholder="Commit message"
              />
              <input
                aria-label="Branch to commit to"
                value={commitPlan.branch}
                onChange={(e) => setCommitPlan({ ...commitPlan, branch: e.target.value })}
                className="w-48 rounded border border-field bg-ink px-1.5 py-0.5 font-mono text-[11px]"
                placeholder={`on ${git.branch ?? 'HEAD'}, or a new branch`}
                title="Leave empty to commit on the current branch. A name here starts a new branch from it first."
              />
              <span className="basis-full text-muted">
                Only the files this applies go in the commit; anything else you have staged stays staged. Git hooks are not run for it: the run may have changed them.
              </span>
            </>
          )}
        </div>
      )}

      {result && (
        <div className="mb-2 rounded border border-edge bg-panel p-2 text-[11px]">
          {result.applied.length > 0 && <p className="text-emerald-300">{result.applied.length} file{result.applied.length === 1 ? '' : 's'}: {result.applied.join(', ')}</p>}
          {result.commit && 'sha' in result.commit && (
            <p className="text-emerald-300">
              committed {result.commit.sha.slice(0, 7)}
              {result.commit.branch ? ` on ${result.commit.branch}` : ''}
              {result.commit.ignored && <span className="text-amber-300"> · not in the commit, because git ignores them: {result.commit.ignored.join(', ')}</span>}
            </p>
          )}
          {result.commit && 'error' in result.commit && <p className="text-amber-300">{result.commit.error}</p>}
          {result.reverted && result.reverted.length > 0 && (
            <p className="text-muted">reverted {result.reverted.map((s) => s.slice(0, 7)).join(', ')} with a revert commit</p>
          )}
          {result.conflicts.map((c) => (
            <p key={c.path} className="text-amber-300">
              {c.path} left alone — {c.reason}
            </p>
          ))}
        </div>
      )}

      <ul className="space-y-2">
        {changes.files.map((f) => (
          <FileDiff key={f.path} change={f} />
        ))}
      </ul>
    </div>
  )
}

/** The first line of the task, as a commit subject. */
function commitMessage(task: string): string {
  const line = task.trim().split('\n')[0] ?? ''
  return `Lowerbeam: ${line.length > 64 ? `${line.slice(0, 63)}…` : line}`
}

/** The project's git as it is now; read again when the changes are, as they are after an apply or undo. */
function useGit(runId: string, changes: ChangeSet | null | undefined): GitState | null {
  const [git, setGit] = useState<GitState | null>(null)
  useEffect(() => {
    let stale = false
    void window.llama.coding
      .git(runId)
      .then((g) => {
        if (!stale) setGit(g)
      })
      .catch(() => undefined)
    return () => {
      stale = true
    }
  }, [runId, changes])
  return git
}

/** Where the project stands in git: branch and what is uncommitted, so an apply lands knowingly. */
function GitLine({ run, changes }: { run: CodingRunSummary; changes: ChangeSet }): React.JSX.Element | null {
  const git = useGit(run.id, changes)
  if (!git) return null
  if (!git.repo) return <p className="mb-1 text-[11px] text-muted">The project is not a git repository: Apply writes the files, and Undo restores them.</p>
  const dirty = git.changed + git.untracked
  return (
    <p className="mb-1 text-[11px] text-muted" title={git.top ?? ''}>
      git: <span className="font-mono text-slate-300">{git.branch ?? `detached at ${git.head ?? '?'}`}</span>
      {git.head && <span className="font-mono"> @ {git.head}</span>}
      {' · '}
      {dirty === 0 ? (
        <span className="text-emerald-300/80">nothing uncommitted</span>
      ) : (
        <span className="text-amber-200/80">
          {git.changed} changed and {git.untracked} untracked file{dirty === 1 ? '' : 's'} not committed
        </span>
      )}
      {changes.files.length > 0 && !run.appliedAt && ' · applying adds the run’s changes to the working tree'}
    </p>
  )
}

/**
 * What the run's commands show, read against the record: the command after
 * its last edit, the same command before any edit, and their failure lines
 * compared. A test file among the changes is named here too, because a
 * pass that came from editing the tests is not a pass.
 */
function EvidencePanel({ run }: { run: CodingRunSummary }): React.JSX.Element {
  const evidence = useCodingStore((s) => s.evidence[run.id])
  const busy = useCodingStore((s) => Boolean(s.busy[run.id]))
  const loadEvidence = useCodingStore((s) => s.loadEvidence)
  const checkBaseline = useCodingStore((s) => s.checkBaseline)

  useEffect(() => {
    if (!evidence) void loadEvidence(run.id)
  }, [evidence, loadEvidence, run.id])

  if (!evidence) return <p className="mt-4 text-[11px] text-muted">Reading the run's commands…</p>
  const v = evidence.verification
  const b = evidence.baseline
  const passed = v !== null && v.exitCode === 0 && !v.timedOut
  return (
    <div className="mt-4">
      <div className="mb-1 flex items-baseline gap-3">
        <p className="text-[11px] font-medium text-muted">Evidence</p>
        {v && (
          <button type="button" disabled={busy} onClick={() => void checkBaseline(run.id)} className="ml-auto rounded border border-edge px-2 py-0.5 text-[11px] text-muted hover:text-slate-200 disabled:opacity-50" title="Run the same command once on a fresh copy of the project as it was when the run began.">
            {busy ? 'Running on the baseline…' : b?.source === 'rerun' ? 'Run on the baseline again' : 'Run on the baseline'}
          </button>
        )}
      </div>
      <div className="space-y-1 rounded border border-edge bg-panel p-3 text-[11px]">
        {!evidence.edited ? (
          <p className="text-muted">The run made no edit, so there is nothing to verify.</p>
        ) : !v ? (
          <p className="text-amber-200">Nothing was run after the last edit, so the change is unverified.</p>
        ) : (
          <>
            <CommandLine label="after the edit" c={v} />
            {b ? (
              <CommandLine label={b.source === 'record' ? 'before any edit, from the run' : 'on the baseline, rerun'} c={b} />
            ) : (
              <p className="text-muted">The run did not make this command before editing, so the record has no baseline for it.</p>
            )}
            {b && v.outputAvailable && b.outputAvailable && (
              <div className="pt-1">
                {evidence.newFailures.length > 0 && <FailureList label="new since the change" lines={evidence.newFailures} colour="text-rose-300" />}
                {evidence.preexisting.length > 0 && <FailureList label="already failing before the run" lines={evidence.preexisting} colour="text-amber-200" />}
                {evidence.fixed.length > 0 && <FailureList label="failing before, not now" lines={evidence.fixed} colour="text-emerald-300" />}
                {evidence.newFailures.length === 0 && evidence.preexisting.length === 0 && evidence.fixed.length === 0 && (
                  <p className="text-muted">{passed ? 'No failure lines either side.' : 'No failure lines recognised either side; the exit codes are what there is.'}</p>
                )}
              </div>
            )}
            {(!v.outputAvailable || (b && !b.outputAvailable)) && <p className="text-muted">Output was not kept for this run, so only the exit codes can be compared.</p>}
            {evidence.drifted.length > 0 && (
              <p className="text-amber-200">
                The project has changed since the run's baseline in {evidence.drifted.length} file{evidence.drifted.length === 1 ? '' : 's'} ({evidence.drifted.slice(0, 3).join(', ')}
                {evidence.drifted.length > 3 ? ', …' : ''}), so the rerun was against the project as it is now.
              </p>
            )}
          </>
        )}
        {evidence.testFilesChanged.length > 0 && (
          <p className="text-amber-200">
            The run changed {evidence.testFilesChanged.length} test file{evidence.testFilesChanged.length === 1 ? '' : 's'} ({evidence.testFilesChanged.slice(0, 4).join(', ')}
            {evidence.testFilesChanged.length > 4 ? ` and ${evidence.testFilesChanged.length - 4} more` : ''}). {passed ? 'The pass is not proof the change is right: read those diffs first.' : 'Those are changes to review, not proof of anything.'}
          </p>
        )}
      </div>
    </div>
  )
}

function CommandLine({ label, c }: { label: string; c: CommandEvidence }): React.JSX.Element {
  const state = c.timedOut ? 'timed out' : c.exitCode === 0 ? 'exit 0' : `exit ${c.exitCode ?? '?'}`
  return (
    <p className={c.timedOut ? 'text-amber-300' : c.exitCode === 0 ? 'text-slate-300' : 'text-rose-300'}>
      <span className="text-muted">{label} · </span>
      <span className="font-mono">$ {c.command}</span> → {state}
      {c.outputAvailable && c.failures.length > 0 && <span className="text-muted"> · {c.failures.length} failure line{c.failures.length === 1 ? '' : 's'}</span>}
    </p>
  )
}

function FailureList({ label, lines, colour }: { label: string; lines: string[]; colour: string }): React.JSX.Element {
  return (
    <div>
      <p className={colour}>{label}</p>
      <ul className="pl-3 font-mono text-muted">
        {lines.slice(0, 12).map((l) => (
          <li key={l} className="truncate">{l}</li>
        ))}
        {lines.length > 12 && <li>… {lines.length - 12} more</li>}
      </ul>
    </div>
  )
}

function FileDiff({ change }: { change: ChangeSet['files'][number] }): React.JSX.Element {
  const [open, setOpen] = useState(true)
  const colour =
    change.kind === 'created' ? 'text-emerald-300' : change.kind === 'deleted' || change.kind === 'symlink' ? 'text-rose-300' : 'text-amber-200'
  const test = isTestPath(change.path)
  return (
    <li className="rounded border border-edge bg-panel">
      <button type="button" onClick={() => setOpen(!open)} aria-expanded={open} className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs">
        <span className={`w-16 shrink-0 text-[11px] ${colour}`}>{change.kind}</span>
        <span className="truncate font-mono text-slate-200">{change.path}</span>
        {test && <span className="shrink-0 rounded bg-ink px-1.5 text-[10px] text-amber-200" title="A test file: a change here is a change to review, not proof the code is right.">test</span>}
        <span aria-hidden="true" className="ml-auto text-[11px] text-muted">{open ? '▾' : '▸'}</span>
      </button>
      {open && change.diff && (
        <pre className="max-h-96 overflow-auto border-t border-edge px-3 py-2 font-mono text-[11px] leading-snug">
          {change.diff.split('\n').map((line, i) => (
            <div
              key={i}
              className={
                line.startsWith('+') && !line.startsWith('+++')
                  ? 'text-emerald-300'
                  : line.startsWith('-') && !line.startsWith('---')
                    ? 'text-rose-300'
                    : line.startsWith('@@')
                      ? 'text-accent'
                      : 'text-muted'
              }
            >
              {line}
            </div>
          ))}
        </pre>
      )}
    </li>
  )
}

/** A journal event as one line a person can read without decoding it. */
function Line({ event }: { event: JournalEvent }): React.JSX.Element | null {
  switch (event.type) {
    case 'run.started':
      return <li className="text-muted">started · {event.model} · {event.grantRoot}</li>
    case 'server.failed':
      return <li className="text-amber-200">{event.server} did not start, so the run goes on without it: {event.why}</li>
    case 'project.facts':
      return (
        <li className="text-muted" title="Given to the model as facts about the project, not as instructions. They cannot change what the run may do.">
          notes from {event.files.map((f) => `${f.path}${f.truncated ? ' (cut)' : ''}`).join(', ')} given as facts · {event.chars.toLocaleString()} chars
        </li>
      )
    case 'model.request':
      return <li className="text-muted">round {event.round} · asking the model</li>
    case 'model.response':
      return (
        <li className="text-muted">
          round {event.round} · {event.toolCalls ? `${event.toolCalls} tool call${event.toolCalls === 1 ? '' : 's'}` : 'answered'}
          {event.usage && ` · ${event.usage.promptTokens + event.usage.predictedTokens} tok`} · {(event.ms / 1000).toFixed(1)}s
        </li>
      )
    case 'tool.call':
      return (
        <li className="text-slate-300">
          <span className="text-accent">{event.name}</span> {describeArgs(event.args)}
        </li>
      )
    case 'tool.result':
      // A command's result is carried by its own command.finished line.
      if (event.summary.startsWith('$ ')) return null
      return event.denied ? (
        <li className="text-amber-300">refused — {event.summary}</li>
      ) : event.ok ? (
        <li className="pl-4 text-muted">{event.summary}</li>
      ) : (
        <li className="pl-4 text-rose-300">{event.summary}</li>
      )
    case 'approval.asked':
      return <li className="pl-4 text-amber-200">asked you about {event.tool} on {event.server}</li>
    case 'approval.answered':
      return <li className="pl-4 text-muted">{event.allowed ? 'you allowed it' : 'you did not allow it'}</li>
    case 'command.finished':
      return (
        <li className={event.timedOut ? 'text-amber-300' : event.exitCode === 0 ? 'text-slate-300' : 'text-rose-300'}>
          $ {event.command} → {event.timedOut ? 'timed out' : `exit ${event.exitCode ?? '?'}`} · {(event.ms / 1000).toFixed(1)}s
          {event.truncated && ' · output truncated'}
        </li>
      )
    case 'checkpoint':
      return (
        <li className="text-amber-200/80">
          notes replaced the earlier rounds · {event.reason === 'overflow' ? 'the window overflowed' : 'the window was filling'} ·{' '}
          {event.record.changed.length} file{event.record.changed.length === 1 ? '' : 's'} changed so far · verification {event.record.verification.status}
        </li>
      )
    case 'reminder':
      return (
        <li className="text-amber-200/80">
          reminded that nothing has changed · after {event.record.rounds} rounds · {event.record.read.length} file{event.record.read.length === 1 ? '' : 's'} read
        </li>
      )
    case 'repeat_guard':
      return (
        <li className="text-amber-200/80">
          {event.action === 'stop' ? 'stopped' : 'nudged'} · {event.rule} · {event.count}
        </li>
      )
    case 'work_check':
      return (
        <li className="text-amber-200/80">
          {event.told ? 'told it is not done' : 'not confirmed'} · {event.problem}
        </li>
      )
    case 'snapshot.started':
      return <li className="text-amber-200">compacting · {event.trigger === 'asked' ? 'you asked for it' : event.trigger === 'overflow' ? 'context overflow' : 'context filling'}</li>
    case 'snapshot':
      return (
        <li className={event.accepted ? 'text-amber-200/80' : 'text-rose-300'}>
          {event.accepted ? 'snapshot kept' : `snapshot refused${event.reason ? ` · ${event.reason}` : ''}`}
        </li>
      )
    case 'applied':
      return (
        <li className={event.conflicts.length ? 'text-amber-300' : 'text-emerald-300/80'} title={event.conflicts.map((c) => `${c.path}: ${c.reason}`).join('\n')}>
          applied to the project · {event.files.length} file{event.files.length === 1 ? '' : 's'}
          {event.conflicts.length > 0 && ` · ${event.conflicts.length} left alone`}
        </li>
      )
    case 'undone':
      return (
        <li className={event.conflicts.length ? 'text-amber-300' : 'text-muted'} title={event.conflicts.map((c) => `${c.path}: ${c.reason}`).join('\n')}>
          undone · {event.files.length} file{event.files.length === 1 ? '' : 's'} restored
          {event.conflicts.length > 0 && ` · ${event.conflicts.length} could not be`}
        </li>
      )
    case 'run.finished':
      return (
        <li className="text-muted">
          finished · {event.outcome} · {event.rounds} rounds · {event.tokens.promptTokens + event.tokens.predictedTokens} tok
        </li>
      )
    default:
      return null
  }
}

function describeArgs(args: Record<string, unknown>): string {
  return Object.entries(args)
    .map(([k, v]) => `${k}=${typeof v === 'string' ? JSON.stringify(v) : String(v)}`)
    .join(' ')
}

function Outcome({ outcome }: { outcome: CodingRunSummary['outcome'] }): React.JSX.Element {
  const colour =
    outcome === 'answered'
      ? 'text-emerald-300'
      : outcome === 'running'
        ? 'text-accent'
        : outcome === 'cancelled'
          ? 'text-amber-300'
          : 'text-rose-300'
  const label =
    outcome === 'rounds'
      ? 'ran out of rounds'
      : outcome === 'timeout'
        ? 'timed out'
        : outcome === 'repeating'
          ? 'kept repeating the same call'
          : outcome === 'repeating_error'
            ? 'kept hitting the same error'
            : outcome === 'repeating_text'
              ? 'kept repeating itself'
              : outcome === 'bad_tool_format'
                ? 'could not call a tool'
                : outcome
  return <span className={colour}>{label}</span>
}
