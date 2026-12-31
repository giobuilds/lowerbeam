import { useCodingStore } from '../state/codingStore.js'
import { codingContext, compactTokens, compactWaits } from '@shared/codingContext.js'
import type { CodingRunSummary, JournalEvent } from '@shared/coding.js'

const EMPTY: JournalEvent[] = []

/**
 * A coding turn has its own working set. The counted context is the last
 * server-reported prompt and completion, not the sum of prior turns. While the
 * run goes on, what its tools returned since is estimated and added. An old
 * run is never compared against a newly loaded model's window.
 */
export function CodingContextMeter({ run, currentLimit }: { run?: CodingRunSummary; currentLimit: number | null }): React.JSX.Element {
  const events = useCodingStore((s) => run ? s.events[run.id] ?? EMPTY : EMPTY)
  const askedAt = useCodingStore((s) => run ? s.compactAsked[run.id] : undefined)
  const compact = useCodingStore((s) => s.compact)
  const context = codingContext(events)
  const limit = run ? context.window : currentLimit && currentLimit > 0 ? currentLimit : null
  const reported = context.latest ? context.latest.promptTokens + context.latest.predictedTokens : null
  const live = run?.outcome === 'running'
  const waits = live && compactWaits(events, askedAt)
  const added = live ? context.added : 0
  const used = reported === null ? null : reported + added
  const about = added > 0 ? 'about ' : ''
  const nearlyFull = used !== null && limit !== null && used / limit >= 0.8
  const title = run ? live ? about ? 'Context (estimate)' : 'Context (last reported round)' : 'Last turn context' : 'Context window'
  const reading = limit !== null
    ? `${used === null ? '—' : about + compactTokens(used)}/${compactTokens(limit)}`
    : used === null ? '—' : `${about}${compactTokens(used)} tokens`
  const snapshotLabel = context.compacting
    ? live ? 'Compacting…' : 'Compaction interrupted'
    : waits ? 'Compacts after this step'
    : context.lastSnapshot === 'refused' ? 'Compaction refused'
      : context.compacted > 0 ? `Compacted${context.compacted > 1 ? ` ×${context.compacted}` : ''}` : null
  return (
    <details className="relative shrink-0 text-[11px] text-muted">
      <summary className="flex cursor-pointer list-none items-center gap-2 hover:text-slate-200" aria-label={`${title}: ${reading}${snapshotLabel ? `. ${snapshotLabel}` : ''}. Context details`}>
        {used !== null && limit !== null && (
          <div aria-hidden="true" className="h-1.5 w-16 overflow-hidden rounded-full bg-ink">
            <div className={`h-full rounded-full ${nearlyFull ? 'bg-amber-400' : 'bg-accent'}`}
              style={{ width: `${Math.min(100, used / limit * 100)}%` }} />
          </div>
        )}
        <span className={nearlyFull ? 'text-amber-200' : ''} title={title}>
          {live ? 'Context' : run ? 'Last turn' : 'Context'} {reading}
        </span>
        {context.beforeCompaction && <span title="This reading predates the accepted compaction.">↻</span>}
        {snapshotLabel && <span role="status" className={context.lastSnapshot === 'refused' && !waits && !context.compacting ? 'text-rose-300' : 'text-amber-200'}>{snapshotLabel}</span>}
        <span aria-hidden="true">▾</span>
      </summary>
      <div className="absolute right-0 top-full z-20 mt-2 w-72 max-w-[85vw] space-y-2 rounded border border-edge bg-panel p-3 text-xs shadow-lg">
        <p className="font-medium text-slate-100">{title}</p>
        <p>{limit !== null ? `${limit.toLocaleString()} tokens per model slot` : 'The window size was not recorded for this turn.'}</p>
        {context.latest ? (
          <>
            <p>Last reported round: {context.latest.promptTokens.toLocaleString()} input + {context.latest.predictedTokens.toLocaleString()} output = <span className="text-slate-200">{reported!.toLocaleString()} tokens.</span></p>
            {added > 0 && <p>Tool results since then: about {compactTokens(added)} tokens, estimated from their length. The model’s next reply gives the measured number.</p>}
            {context.beforeCompaction && <p className="text-amber-200">Reading is from before compaction. Waiting for a new reported round.</p>}
            <p>Reported total this turn: {context.input.toLocaleString()} input + {context.output.toLocaleString()} output across {context.reportedRounds} model round{context.reportedRounds === 1 ? '' : 's'}.</p>
            <p>Repeated prompts count in the total, not in window occupancy. Snapshot-generation requests are not included.</p>
          </>
        ) : <p>{run ? 'No complete token usage has been reported for this turn.' : 'Send a prompt to measure actual usage.'}</p>}
        {context.missingRounds > 0 && <p>{context.missingRounds} round{context.missingRounds === 1 ? '' : 's'} did not report complete usage.</p>}
        {context.snapshotEnabled !== null && <p>Automatic run compaction: {context.snapshotEnabled ? 'on' : 'off'}.</p>}
        {(context.compacted > 0 || context.refused > 0) && <p>{context.compacted} accepted, {context.refused} refused compaction{context.compacted + context.refused === 1 ? '' : 's'}.</p>}
        {context.lastSnapshot === 'refused' && context.lastSnapshotReason && <p className="break-words text-rose-300">{context.lastSnapshotReason}</p>}
        <button type="button" disabled={!live || waits || context.compacting} onClick={() => run && void compact(run.id)}
          title={live ? 'Replace the older messages of this run with a summary, before the model’s next step.' : 'Available while a task is running.'}
          className="rounded border border-edge px-2 py-0.5 text-[11px] text-slate-200 hover:border-accent hover:text-accent disabled:opacity-50 disabled:hover:border-edge disabled:hover:text-slate-200">
          Compact now
        </button>
        <p>Follow-up turns start a fresh working context with bounded prior conversation history.</p>
      </div>
    </details>
  )
}
