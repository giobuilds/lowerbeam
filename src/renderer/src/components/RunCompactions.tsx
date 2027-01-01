import type { JournalEvent } from '@shared/coding.js'
import { Mark } from './CompactionMark.js'

type Snapshot = Extract<JournalEvent, { type: 'snapshot' }>

/**
 * Each time older messages of a run were replaced, with the text the model
 * has instead. Without it, a model that no longer knows what it read looks
 * the same as one that ignores it.
 */
export function RunCompactions({ events }: { events: readonly JournalEvent[] }): React.JSX.Element {
  return (
    <>
      {events.filter((event): event is Snapshot => event.type === 'snapshot').map((snapshot) => (
        <Mark key={snapshot.seq} title={snapshot.accepted ? 'Earlier messages summarised' : <span className="text-amber-200">Could not compact, nothing was changed</span>}>
          <p className="whitespace-pre-wrap break-words">{summaryOf(snapshot)}</p>
        </Mark>
      ))}
    </>
  )
}

export function summaryOf({ accepted, reason, summary }: Snapshot): string {
  if (!accepted) return reason ?? 'No reason was recorded.'
  return summary ?? 'The summary was not saved.'
}
