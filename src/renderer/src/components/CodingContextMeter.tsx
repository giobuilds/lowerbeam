import { useCodingStore } from '../state/codingStore.js'
import { codingContext, compactTokens, compactWaits } from '@shared/codingContext.js'
import type { CodingRunSummary, JournalEvent } from '@shared/coding.js'
import { CompactLine, ContextRing } from './ContextRing.js'

const EMPTY: JournalEvent[] = []

/**
 * A coding turn has its own working set. The counted context is the last
 * server-reported prompt and completion, not the sum of prior turns. While the
 * run goes on, what its tools returned since is estimated and added. An old
 * run is never compared against a newly loaded model's window.
 */
export function CodingContextMeter({ run, currentLimit }: { run?: CodingRunSummary; currentLimit: number | null }): React.JSX.Element | null {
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
  if (used === null && limit === null) return null

  const about = added > 0 ? 'about ' : ''
  const share = used !== null && limit !== null ? used / limit : null
  const title = run ? live ? about ? 'Context (estimate)' : 'Context (last reported round)' : 'Last turn context' : 'Context window'
  const short = limit !== null
    ? `${used === null ? '—' : about + compactTokens(used)}/${compactTokens(limit)}`
    : used === null ? '—' : `${about}${compactTokens(used)} tokens`
  const reading = used === null
    ? `Up to ${compactTokens(limit!)} tokens`
    : `${about ? 'About ' : ''}${compactTokens(used)}${limit === null ? '' : ` of ${compactTokens(limit)}`} tokens`
  const state = context.compacting
    ? live ? 'Compacting…' : 'Compaction interrupted'
    : waits ? 'Compacts after this step'
    : context.lastSnapshot === 'refused' ? 'Compaction refused' : null
  const line = (name: string, value: string): React.JSX.Element => (
    <div className="flex justify-between gap-2"><span>{name}</span><span className="text-text">{value}</span></div>
  )
  return (
    <ContextRing share={share} warn={share !== null && share >= 0.8} label={`${title}: ${short}${state ? `. ${state}` : ''}`} reading={reading} busy={live ? state : null}>
      {context.latest && (
        <div className="space-y-1">
          {line('Input', compactTokens(context.latest.promptTokens))}
          {line('Output', compactTokens(context.latest.predictedTokens))}
          {added > 0 && line('Tool results since', `about ${compactTokens(added)}`)}
          {context.compacted > 0 && line('Compacted', `${context.compacted}×`)}
        </div>
      )}
      {context.lastSnapshot === 'refused' && <p className="break-words text-rose-300">{context.lastSnapshotReason ?? 'Compaction refused'}</p>}
      {live && (
        <CompactLine
          says={context.snapshotEnabled ? 'Compacts when full' : 'Does not compact itself'}
          disabled={waits || context.compacting}
          title="Replace the older messages with a summary, before the model’s next step"
          onCompact={() => void compact(run.id)}
        />
      )}
    </ContextRing>
  )
}
