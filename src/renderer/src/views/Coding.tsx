import { useEffect, useMemo, useRef, useState } from 'react'
import { verdictFor } from '@shared/capability.js'
import { groupCodingConversations } from '@shared/coding.js'
import { fileName } from '@shared/paths.js'
import { servedModel } from '@shared/served.js'
import { AccessChip } from '../components/AccessChip.js'
import { CodingContextMeter } from '../components/CodingContextMeter.js'
import { DictateButton, DictateNote } from '../components/Dictate.js'
import { EffortChip } from '../components/EffortChip.js'
import { Icon, type IconName } from '../components/Icon.js'
import { BOX_TEXT, MessageBox, SendButton } from '../components/MessageBox.js'
import { ModelChip, ModelTrouble } from '../components/ModelChip.js'
import { LINK, PRIMARY, Problem, TAG } from '../components/page.js'
import { DiffPanel } from '../components/RunChanges.js'
import { useAutoSize } from '../components/useAutoSize.js'
import { useDictation } from '../components/useDictation.js'
import { WorkMenu } from '../components/WorkMenu.js'
import { WorkRun } from '../components/WorkRun.js'
import { useCodingStore } from '../state/codingStore.js'
import { useDictationStore } from '../state/dictationStore.js'
import { useServerStore } from '../state/serverStore.js'

/** A project conversation is a sequence of independent, journalled runs. */
export function Coding({ onOpenLog, onOpenModels }: { onOpenLog: () => void; onOpenModels: () => void }): React.JSX.Element {
  const init = useCodingStore((s) => s.init)
  const project = useCodingStore((s) => s.project)
  const mode = useCodingStore((s) => s.mode)
  const runs = useCodingStore((s) => s.runs)
  const activeConversationId = useCodingStore((s) => s.activeConversationId)
  const changes = useCodingStore((s) => s.changes)
  const error = useCodingStore((s) => s.error)
  const { clearError, loadCapability, pickProject } = useCodingStore.getState()
  /** The file whose changes are beside the conversation. */
  const [shown, setShown] = useState<{ run: string; path: string } | null>(null)
  const timeline = useRef<HTMLDivElement>(null)
  const thread = useRef<HTMLDivElement>(null)
  /** Whether what is added at the end is scrolled to. */
  const pinned = useRef(true)

  useEffect(() => {
    void init()
  }, [init])

  const conversations = useMemo(() => groupCodingConversations(runs), [runs])
  const active = conversations.find((c) => c.id === activeConversationId) ?? null
  const latest = active?.runs.at(-1)
  useEffect(() => {
    const el = timeline.current
    pinned.current = true
    if (el) el.scrollTop = el.scrollHeight
  }, [activeConversationId, latest?.id])
  // The changes and the tests of a run come a moment after its answer.
  useEffect(() => {
    if (!thread.current) return
    const grown = new ResizeObserver(() => {
      const el = timeline.current
      if (el && pinned.current) el.scrollTop = el.scrollHeight
    })
    grown.observe(thread.current)
    return () => grown.disconnect()
  }, [])
  // The model a run would use: in a router, the one picked in the message box.
  const modelPath = useServerStore((s) => (s.status?.phase === 'ready' ? (servedModel(s.status, s.activeModel)?.modelPath ?? null) : null))
  const window_ = useServerStore((s) => (s.status?.phase === 'ready' ? (servedModel(s.status, s.activeModel)?.contextPerSlot ?? null) : null))
  // Whenever a different model is ready, or its window becomes known, ask the record about it.
  useEffect(() => {
    void loadCapability()
  }, [loadCapability, modelPath, window_])

  const file = active?.runs.some((run) => run.id === shown?.run) ? changes[shown!.run]?.files.find((one) => one.path === shown!.path) : undefined
  return (
    <div className="relative flex h-full min-h-0">
      <section className="flex min-w-0 flex-1 flex-col">
        <header className={`relative flex h-11 shrink-0 items-center gap-2 px-4 ${active ? 'border-b border-edge' : ''}`}>
          {project && (
            <>
              <Icon name="folder" className="size-4 text-muted" />
              <h2 className="flex min-w-0 flex-1 gap-2 text-sm font-medium" title={project}>
                <span className="shrink-0">{fileName(project)}</span>
                {active && <span className="truncate font-normal text-muted">/ {active.title}</span>}
              </h2>
              {/* Edit and Build change a copy. The project itself waits for Apply. */}
              {mode !== 'inspect' && <span title="Changes stay in a copy until you apply them" className={TAG}><Icon name="copy" className="size-3.5" />Copy of project</span>}
              {active && <WorkMenu key={active.id} task={active} />}
            </>
          )}
        </header>

        <div
          ref={timeline}
          onScroll={({ currentTarget: el }) => { pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 180 }}
          // Something opened here stays where it is.
          onPointerDown={() => { pinned.current = false }}
          onKeyDown={() => { pinned.current = false }}
          // Room for the scroll bar on both sides keeps it in line with the message box.
          className="min-h-0 flex-1 overflow-y-auto px-4 pt-4 [scrollbar-gutter:stable_both-edges]"
        >
          <div ref={thread}>
            {active?.runs.map((run) => (
              <WorkRun key={run.id} run={run} newest={run.id === latest?.id} shown={file && shown?.run === run.id ? file.path : null} onShow={(path) => setShown(shown?.run === run.id && shown.path === path ? null : { run: run.id, path })} />
            ))}
          </div>
          {!project && (
            <div className="flex h-full flex-col items-center justify-center gap-3 text-[13px] text-muted">
              <button type="button" onClick={() => void pickProject()} className={PRIMARY}>Open a folder</button>
              The model only sees what is in it.
            </div>
          )}
        </div>
        {error && <div className="px-4 pt-2"><div className="mx-auto max-w-3xl"><Problem onDismiss={clearError}>{error}</Problem></div></div>}
        <Composer disabled={!project || !modelPath} onWhy={onOpenLog} onModels={onOpenModels} context={<CodingContextMeter key={latest?.id ?? 'new'} run={latest} currentLimit={window_} />} />
      </section>
      {file && <DiffPanel key={`${shown!.run}/${file.path}`} file={file} onClose={() => setShown(null)} />}
    </div>
  )
}

function Composer({ disabled: noProjectOrModel, context, onWhy, onModels }: { disabled: boolean; context: React.ReactNode; onWhy: () => void; onModels: () => void }): React.JSX.Element {
  const task = useCodingStore((s) => s.task)
  const setTask = useCodingStore((s) => s.setTask)
  const start = useCodingStore((s) => s.start)
  const cancel = useCodingStore((s) => s.cancel)
  const running = useCodingStore((s) => s.runs.some((r) => r.outcome === 'running'))
  const starting = useCodingStore((s) => s.starting)
  // The model is being tested: it is not shared with a run until that ends.
  const measuring = useCodingStore((s) => s.measure?.state === 'running')
  const disabled = noProjectOrModel || measuring || starting
  const fixed = running || starting || measuring
  const box = useRef<HTMLTextAreaElement>(null)
  useAutoSize(box, task, 220)
  const dictation = useDictation('work', box, setTask)
  /** Sending while talking: the last words belong to the task. */
  const send = async (): Promise<void> => {
    if (dictation.active) await useDictationStore.getState().finish()
    await start()
  }

  return (
    <div className="px-4 pb-4 pt-2">
      <DictateNote box="work" />
      <ModelTrouble onWhy={onWhy} />
      <Testing />
      <MessageBox
        left={
          <>
            <ModeToggle disabled={fixed} />
            <AccessChip disabled={fixed} />
          </>
        }
        right={
          <>
            <EffortChip />
            {context}
            <ModelChip onModels={onModels} />
            <DictateButton box="work" disabled={disabled || running} />
            <SendButton busy={running} disabled={disabled || (!task.trim() && !dictation.active)} onSend={() => void send()} onStop={() => void cancel()} />
          </>
        }
      >
        <textarea
          ref={box}
          aria-label="Task"
          value={task}
          onChange={(e) => setTask(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault()
              if (!disabled) void send()
            }
            if (e.key === 'Escape' && dictation.active) useDictationStore.getState().cancel()
          }}
          disabled={disabled || running}
          placeholder={dictation.active ? 'Listening…' : 'Describe a task'}
          rows={1}
          className={BOX_TEXT}
        />
      </MessageBox>
      <RunOff />
    </div>
  )
}

/** Why nothing can be sent while the model is tested, and the way out. */
function Testing(): React.JSX.Element | null {
  const measure = useCodingStore((s) => s.measure)
  const cancel = useCodingStore((s) => s.cancelMeasure)
  if (measure?.state !== 'running') return null
  return (
    <p role="status" className="mx-auto flex max-w-3xl items-center gap-3 pb-2 text-xs text-muted">
      Testing the model · {measure.done} of {measure.total}
      <button type="button" onClick={() => void cancel()} className={LINK}>Stop</button>
    </p>
  )
}

/** Why Build cannot be chosen, or null when it can. */
function useRunOff(): string | null {
  const sandbox = useCodingStore((s) => s.sandbox)
  const v = verdictFor(useCodingStore((s) => s.capability), 'run')
  if (v.verdict === 'refused') return v.evidence
  return sandbox !== null && !sandbox.ok ? (sandbox.reason ?? 'Commands cannot be contained here.') : null
}

/** In words on the page: not every system shows the hint of a button that is off. */
function RunOff(): React.JSX.Element | null {
  const why = useRunOff()
  if (why === null) return null
  return (
    <details className="mx-auto mt-1.5 max-w-3xl px-1 text-[11px] text-muted">
      <summary className="cursor-pointer hover:text-text">Build is off. Why?</summary>
      <p className="mt-1 select-text break-words">
        {why.split(/(https:\/\/\S+)/).map((part, i) => (i % 2 ? <a key={i} href={part} data-external="true" className="text-accent hover:underline">{part}</a> : part))}
      </p>
    </details>
  )
}

const MODES = [
  ['inspect', 'Ask', 'Reads and answers', 'eye'],
  ['edit', 'Edit', 'Changes a copy', 'pen'],
  ['run', 'Build', 'Edits, runs commands and tests in the sandbox', 'play']
] as const satisfies readonly (readonly [string, string, string, IconName])[]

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
    <div role="group" aria-label="Mode" className="flex shrink-0 gap-0.5 rounded-seg bg-hover p-0.75 gnome:bg-text/8">
      {MODES.map(([value, label, tip, icon]) => {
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
            className={`flex items-center gap-1.5 rounded-md py-1 pl-2 pr-2.5 text-[13px] disabled:opacity-40 ${mode === value ? 'bg-raised font-semibold text-text ring-1 ring-edge gnome:bg-text/14 gnome:ring-0' : 'text-muted hover:text-text'}`}
          >
            <Icon name={icon} className={mode === value ? 'size-3.5 text-accent' : 'size-3.5'} />
            {label}
          </button>
        )
      })}
    </div>
  )
}
