import { useMemo, useState } from 'react'
import { waitingFor, type CodingRunSummary, type GrantTerms, type JournalEvent } from '@shared/coding.js'
import { fileName } from '@shared/paths.js'
import { renderMarkdown } from '../api/markdown.js'
import { useCodingStore } from '../state/codingStore.js'
import { ApprovalCard } from './ApprovalCard.js'
import { copyCode } from './copyCode.js'
import { Icon } from './Icon.js'
import { CopyAction } from './MessageActions.js'
import { BUTTON } from './page.js'
import { ReportAnswer } from './ReportAnswer.js'
import { RunChanges } from './RunChanges.js'
import { RunCompactions } from './RunCompactions.js'
import { RunSteps } from './RunSteps.js'

const NO_EVENTS: JournalEvent[] = []

/** Why a run ended, for one that did not end by answering. The others say it in their answer. */
const ENDED: Partial<Record<CodingRunSummary['outcome'], string>> = { cancelled: 'Stopped', timeout: 'Took too long' }

/** One task: what was asked, what the model did, what it answered, and what that changed. */
export function WorkRun({ run, newest, shown, onShow }: { run: CodingRunSummary; newest: boolean; shown: string | null; onShow: (path: string) => void }): React.JSX.Element {
  const [review, setReview] = useState(false)
  // The default lives outside the selector: `?? []` inside it would hand the
  // store a new array on every call, which it reads as a change, forever.
  const events = useCodingStore((s) => s.events[run.id]) ?? NO_EVENTS
  const asked = waitingFor(run, events)
  const over = run.outcome !== 'running'
  const changed = over && run.mode !== 'inspect'

  return (
    <section aria-label={run.task} className="mx-auto flex max-w-3xl flex-col gap-3 pb-6">
      <div className="flex flex-col items-end gap-1">
        <p className="max-w-[75%] whitespace-pre-wrap break-words rounded-bubble bg-bubble px-4 py-2.5 text-[15px] leading-6 text-text">{run.task}</p>
        <Given terms={run.grant} />
      </div>
      <RunSteps run={run} events={events} />
      <RunCompactions events={events} />
      {asked && <ApprovalCard key={asked.approval} runId={run.id} asked={asked} />}
      {over && (run.answer || ENDED[run.outcome]) && <Answer run={run} />}
      {changed && !newest && !review && <button type="button" onClick={() => setReview(true)} className={`${BUTTON} self-start`}>Show the changes</button>}
      {changed && (newest || review) && <RunChanges key={run.id} run={run} shown={shown} onShow={onShow} />}
    </section>
  )
}

/** What a run could reach beyond the project. Nothing for the usual ones. */
function Given({ terms }: { terms: GrantTerms }): React.JSX.Element | null {
  const given = [...(terms.network ? ['Network'] : []), ...(terms.install ? ['Package installs'] : []), ...terms.alsoRead.map(fileName)]
  if (given.length === 0) return null
  return (
    <p title={['It had access to:', ...given.slice(0, given.length - terms.alsoRead.length), ...terms.alsoRead].join('\n')} className="flex max-w-[75%] items-center gap-1 text-xs text-muted">
      <Icon name="lock" className="size-3" />
      <span className="truncate">{given.join(', ')}</span>
    </p>
  )
}

function Answer({ run }: { run: CodingRunSummary }): React.JSX.Element {
  const html = useMemo(() => renderMarkdown(run.answer), [run.answer])
  // What these say comes from the app or the server, not from the model.
  const failed = run.outcome === 'error' || run.outcome === 'bad_tool_format'
  const seconds = run.finishedAt ? Math.round((run.finishedAt - run.startedAt) / 1000) : null
  return (
    <div className="group min-w-0">
      {failed ? (
        <p className="whitespace-pre-wrap break-words rounded-lg border border-rose-800 bg-rose-950/40 px-3.5 py-2 text-[13px] text-rose-200">{run.answer}</p>
      ) : (
        // Sanitised in renderMarkdown; model output is never trusted raw.
        <div className="markdown text-[15px] text-text" onClick={copyCode} dangerouslySetInnerHTML={{ __html: html }} />
      )}
      <div role="group" aria-label="Answer" className="-ml-1.5 mt-1 flex h-7 items-center gap-0.5 text-[11px] text-muted">
        {run.answer && <CopyAction text={run.answer} />}
        {run.answer && <ReportAnswer answer={run.answer} model={run.model} />}
        {ENDED[run.outcome] && <span className="ml-1 text-amber-300">{ENDED[run.outcome]}</span>}
        {seconds !== null && <span title={run.model} className="ml-auto pl-2 opacity-0 transition-opacity group-hover:opacity-100">{seconds < 60 ? `${seconds} s` : `${Math.floor(seconds / 60)} min ${seconds % 60} s`}</span>}
      </div>
    </div>
  )
}
