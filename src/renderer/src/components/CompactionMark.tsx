import { useState, type ReactNode } from 'react'
import { unsupportedLines } from '@context/verify.js'
import type { CompactionView } from '@shared/types.js'
import { Icon } from './Icon.js'

/**
 * Where the transcript and what the model sees part company.
 *
 * Everything above this line is still readable, and still on disk; the model is
 * given the summary instead. Saying so plainly matters — a model that seems to
 * have forgotten the start of a conversation is otherwise indistinguishable
 * from a broken one.
 */
export function CompactionMark({
  compaction,
  source
}: {
  compaction: CompactionView
  /** The turns the record replaced. A line that does not occur here is marked. */
  source: string
}): React.JSX.Element {
  const missing = unsupportedLines(compaction.summary, source)
  const flagged = new Set(missing)
  return (
    <div className="my-3">
      <Mark title={<>{compaction.messageCount} earlier messages kept as a record for the model{missing.length > 0 && <span className="text-rose-300"> · {missing.length} not in the transcript</span>}</>}>
        {compaction.summary.split('\n').map((line, index) => {
          const bad = flagged.has(line.trim())
          return (
            <span key={index} className={bad ? 'block text-rose-300' : 'block'} title={bad ? 'Not in the transcript' : undefined}>
              {line.trim() === '' ? '\u00a0' : line}
            </span>
          )
        })}
      </Mark>
    </div>
  )
}

/** A line across the conversation, with what the model has instead of what came before it. */
export function Mark({ title, children }: { title: ReactNode; children: ReactNode }): React.JSX.Element {
  const [open, setOpen] = useState(false)
  return (
    <div>
      <div className="flex items-center gap-2">
        <span className="h-px flex-1 bg-edge" />
        <button
          type="button"
          onClick={() => setOpen(!open)}
          aria-expanded={open}
          className="flex items-center gap-1 rounded-full border border-edge px-2.5 py-0.5 text-xs text-muted hover:bg-hover hover:text-text"
        >
          <span>{title}</span>
          <Icon name={open ? 'open' : 'closed'} className="size-3.5" />
        </button>
        <span className="h-px flex-1 bg-edge" />
      </div>
      {open && (
        <div className="mx-auto mt-2 max-w-2xl rounded-lg border border-edge bg-panel p-3 text-xs leading-relaxed text-muted">{children}</div>
      )}
    </div>
  )
}
