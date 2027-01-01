import { useEffect, useState } from 'react'
import type { ChangeSet, CodingRunSummary, FileChange, GitState } from '@shared/coding.js'
import { readDiff } from '@shared/codingSteps.js'
import { isTestPath } from '@shared/evidence.js'
import { useCodingStore } from '../state/codingStore.js'
import { Confirm } from './Confirm.js'
import { Icon } from './Icon.js'
import { BUTTON, IconButton, INPUT, PRIMARY, ROWS, TAG } from './page.js'
import { RunTests } from './RunTests.js'

const KINDS: Record<FileChange['kind'], string> = { created: 'New', modified: '', deleted: 'Deleted', symlink: 'Link' }

/**
 * What a run changed, against the project as it was, and the three things a
 * person can do about it. Apply writes each file back only if the project
 * still holds what it held then; a file changed since is named and left alone.
 */
export function RunChanges({ run, shown, onShow }: { run: CodingRunSummary; shown: string | null; onShow: (path: string) => void }): React.JSX.Element | null {
  const changes = useCodingStore((s) => s.changes[run.id])
  const result = useCodingStore((s) => s.applyResults[run.id])
  const busy = useCodingStore((s) => Boolean(s.busy[run.id]))
  const { loadChanges, apply, undo, discard } = useCodingStore.getState()
  const [commit, setCommit] = useState({ on: false, message: commitMessage(run.task), branch: '' })
  const [discarding, setDiscarding] = useState(false)
  const git = useGit(run.id, changes)
  useEffect(() => {
    if (changes === undefined) void loadChanges(run.id)
  }, [changes, loadChanges, run.id])

  if (changes === undefined) return null
  if (!changes?.files.length) {
    return <p className="text-xs text-muted">{changes ? 'No files changed' : run.appliedAt ? 'Applied' : 'The changes are gone'}</p>
  }

  // Some files went in and others were left alone, by an apply or by an undo:
  // both ways on are open, and the copy holds the only way back.
  const partly = changes.canUndo && !run.appliedAt
  const committing = commit.on && git?.repo
  const branch = commit.branch.trim()
  const dirty = git ? git.changed + git.untracked : 0
  return (
    <section aria-label="Changes" className={ROWS}>
      <div className="flex flex-wrap items-center gap-2 py-2 pl-3.5 pr-2 text-[13px]">
        <h3 className="font-semibold">{changes.files.length} file{changes.files.length === 1 ? '' : 's'} changed</h3>
        {run.appliedAt && <span className={TAG}><Icon name="check" className="size-3.5 text-emerald-300" />Applied</span>}
        {partly && <span className={TAG}><span className="text-amber-200">Partly applied</span></span>}
        <span className="ml-auto flex gap-2">
          {!run.appliedAt && <button type="button" disabled={busy} title="Throw away the copy" onClick={() => setDiscarding(true)} className={BUTTON}>Discard</button>}
          {(run.appliedAt || changes.canUndo) && (
            <button type="button" disabled={busy} title="Puts the files back as they were. One you changed since stays." onClick={() => void undo(run.id)} className={BUTTON}>Undo</button>
          )}
          {!run.appliedAt && (
            <button
              type="button"
              disabled={busy}
              title="Writes the changes to your project"
              onClick={() => void apply(run.id, committing ? { commit: { message: commit.message, ...(branch ? { branch } : {}) } } : {})}
              className={PRIMARY}
            >
              {committing ? 'Apply and commit' : partly ? 'Apply the rest' : 'Apply'}
            </button>
          )}
        </span>
      </div>

      {git?.repo && !run.appliedAt && (
        <div className="flex flex-wrap items-center gap-2 px-3.5 py-2 text-xs">
          <label title="Only these files go in. Git hooks are not run: the run may have changed them." className="flex items-center gap-2">
            <input type="checkbox" checked={commit.on} disabled={busy} onChange={(e) => setCommit({ ...commit, on: e.target.checked })} className="size-3.5 accent-accent" />
            Commit too
          </label>
          <span className="ml-auto min-w-0 truncate text-muted" title={git.top ?? undefined}>
            <span className="font-mono">{git.branch ?? git.head ?? 'no branch'}</span>
            {dirty > 0 && <span className="text-amber-200"> · {dirty} uncommitted</span>}
          </span>
          {commit.on && (
            <div className="flex basis-full flex-wrap gap-2">
              <input aria-label="Commit message" value={commit.message} onChange={(e) => setCommit({ ...commit, message: e.target.value })} placeholder="Commit message" className={`${INPUT} flex-[3_1_220px]`} />
              <input
                aria-label="Branch to commit to"
                title="A new name starts a new branch"
                value={commit.branch}
                onChange={(e) => setCommit({ ...commit, branch: e.target.value })}
                placeholder={git.branch ?? 'new branch'}
                spellCheck={false}
                className={`${INPUT} flex-[1_1_140px] font-mono`}
              />
            </div>
          )}
        </div>
      )}

      {result && <Result result={result} />}

      <ul className="divide-y divide-edge">
        {changes.files.map((file) => <FileRow key={file.path} file={file} open={file.path === shown} onOpen={() => onShow(file.path)} />)}
      </ul>

      {run.mode === 'run' && <RunTests run={run} />}

      {discarding && (
        <Confirm title="Discard these changes?" act="Discard" onClose={() => setDiscarding(false)} onAct={() => { setDiscarding(false); void discard(run.id) }}>
          {partly ? 'What is already in your project stays, and can no longer be undone.' : 'Your project stays as it is.'}
        </Confirm>
      )}
    </section>
  )
}

function FileRow({ file, open, onOpen }: { file: FileChange; open: boolean; onOpen: () => void }): React.JSX.Element {
  const { added, removed } = readDiff(file)
  return (
    <li>
      <button type="button" aria-pressed={open} disabled={!file.diff} title={file.diff ? 'Show the changes' : undefined} onClick={onOpen} className={`flex w-full items-center gap-2.5 px-3.5 py-2 text-left text-[13px] enabled:hover:bg-hover ${open ? 'bg-hover' : ''}`}>
        <Icon name="file" className="size-3.5 text-muted" />
        <span title={file.path} className={`min-w-0 flex-1 truncate font-mono text-xs ${file.kind === 'deleted' ? 'line-through' : ''}`}>{file.path}</span>
        {isTestPath(file.path) && <span className="shrink-0 text-xs text-amber-200">Test</span>}
        {KINDS[file.kind] && <span className="shrink-0 text-xs text-muted">{KINDS[file.kind]}</span>}
        {added > 0 && <span className="shrink-0 font-mono text-xs text-emerald-300">+{added}</span>}
        {removed > 0 && <span className="shrink-0 font-mono text-xs text-rose-300">−{removed}</span>}
        <Icon name="closed" className={`size-3.5 text-muted ${file.diff ? '' : 'invisible'}`} />
      </button>
    </li>
  )
}

/** What the last Apply or Undo could not do, and the commit it made. */
function Result({ result }: { result: NonNullable<ReturnType<typeof useCodingStore.getState>['applyResults'][string]> }): React.JSX.Element | null {
  const { commit, conflicts, reverted = [] } = result
  const made = commit && 'sha' in commit ? commit : null
  const failed = commit && 'error' in commit ? commit.error : null
  if (!commit && conflicts.length === 0 && reverted.length === 0) return null
  return (
    <div role="status" className="flex flex-col gap-1 px-3.5 py-2 text-xs">
      {made && <p className="flex items-center gap-1.5 text-emerald-300"><Icon name="check" className="size-3.5" />Committed <span className="font-mono">{made.sha.slice(0, 7)}</span>{made.branch && <> on <span className="font-mono">{made.branch}</span></>}</p>}
      {made?.ignored && <p className="text-amber-200">Not in the commit, as git ignores them: {made.ignored.join(', ')}</p>}
      {failed && <p className="text-amber-200">{failed}</p>}
      {reverted.length > 0 && <p className="text-muted">Reverted <span className="font-mono">{reverted.map((sha) => sha.slice(0, 7)).join(', ')}</span></p>}
      {conflicts.map((c) => <p key={c.path} className="text-amber-200"><span className="font-mono">{c.path}</span> was left alone: {c.reason}</p>)}
    </div>
  )
}

/** One file's changes, beside the conversation, or over it where there is no room for both. */
export function DiffPanel({ file, onClose }: { file: FileChange; onClose: () => void }): React.JSX.Element {
  const { lines } = readDiff(file)
  return (
    <aside
      aria-label={`Changes in ${file.path}`}
      onKeyDown={(e) => { if (e.key === 'Escape') onClose() }}
      className="absolute inset-y-0 right-0 z-10 flex w-[min(30rem,100%)] flex-col border-l border-edge bg-panel shadow-xl min-[1100px]:static min-[1100px]:w-[42%] min-[1100px]:shrink-0 min-[1100px]:shadow-none"
    >
      <div className="flex h-11 shrink-0 items-center gap-2 border-b border-edge pl-3.5 pr-2">
        <span title={file.path} className="min-w-0 flex-1 truncate font-mono text-xs">{file.path}</span>
        {KINDS[file.kind] && <span className={TAG}>{KINDS[file.kind]}</span>}
        <IconButton icon="close" label="Close" onClick={onClose} />
      </div>
      <pre tabIndex={0} className="min-h-0 flex-1 overflow-auto py-1.5 font-mono text-xs leading-[19px]">
        {lines.map((line, i) => (
          <div key={i} className={`whitespace-pre-wrap px-3 [overflow-wrap:anywhere] ${line.startsWith('+') ? 'bg-emerald-950/40 text-emerald-200' : line.startsWith('-') ? 'bg-rose-950/40 text-rose-200' : line.startsWith('@@') ? 'text-accent' : 'text-muted'}`}>
            {line || ' '}
          </div>
        ))}
      </pre>
    </aside>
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
    void window.llama.coding.git(runId).then((g) => { if (!stale) setGit(g) }, () => undefined)
    return () => {
      stale = true
    }
  }, [runId, changes])
  return git
}
