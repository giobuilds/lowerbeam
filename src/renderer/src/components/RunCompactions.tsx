import type { JournalEvent } from '@shared/coding.js'

type Snapshot = Extract<JournalEvent, { type: 'snapshot' }>

/**
 * Each time older messages of a run were replaced, with the text the model
 * has instead. Without it, a model that no longer knows what it read looks
 * the same as one that ignores it.
 */
export function RunCompactions({ events }: { events: readonly JournalEvent[] }): React.JSX.Element | null {
  const snapshots = events.filter((event): event is Snapshot => event.type === 'snapshot')
  if (snapshots.length === 0) return null
  return (
    <div className="mb-2 space-y-1">
      {snapshots.map((snapshot) => (
        <details key={snapshot.seq} className="rounded border border-edge bg-ink/50 p-2 text-[11px] text-muted">
          <summary className={`cursor-pointer select-none ${snapshot.accepted ? '' : 'text-amber-200'}`}>{title(snapshot)}</summary>
          <p className="mt-2 whitespace-pre-wrap break-words leading-relaxed">{body(snapshot)}</p>
        </details>
      ))}
    </div>
  )
}

function title({ accepted, replaced }: Snapshot): string {
  if (!accepted) return 'Could not compact, nothing was changed'
  if (replaced === undefined) return 'Earlier messages replaced by a summary'
  return `${replaced} earlier message${replaced === 1 ? '' : 's'} replaced by a summary`
}

function body({ accepted, reason, summary }: Snapshot): string {
  if (!accepted) return reason ?? 'No reason was recorded.'
  return summary ?? 'The summary was not saved: this run is from before Lowerbeam kept it.'
}
