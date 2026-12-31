import type { ReactNode } from 'react'
import { Popover } from './Popover.js'

const AROUND = 2 * Math.PI * 7

/** How full the model's memory of this conversation is. The numbers are behind it. */
export function ContextRing({ share, warn, label, reading, busy, children }: {
  /** From 0 to 1. Null when it is not known. */
  share: number | null
  warn: boolean
  /** For a screen reader. */
  label: string
  reading: string
  /** What is going on with it, shown beside the ring. */
  busy?: string | null
  children: ReactNode
}): React.JSX.Element {
  const colour = (share ?? 0) >= 0.9 ? 'text-rose-400' : warn ? 'text-amber-300' : 'text-accent'
  return (
    <>
      {busy && <span role="status" className="shrink-0 text-xs text-amber-200">{busy}</span>}
      <Popover
        kind="dialog"
        label={label}
        title={reading}
        buttonClass={`grid size-8 place-items-center rounded-md hover:bg-hover ${colour}`}
        className="w-64 space-y-2.5 p-3 text-xs text-muted"
        button={
          <svg viewBox="0 0 18 18" aria-hidden="true" fill="none" strokeWidth="2.6" className="size-4.5 -rotate-90">
            <circle cx="9" cy="9" r="7" className="stroke-field opacity-40" />
            <circle cx="9" cy="9" r="7" stroke="currentColor" strokeLinecap="round" strokeDasharray={`${AROUND * Math.min(1, share ?? 0)} ${AROUND}`} className={share ? '' : 'hidden'} />
          </svg>
        }
      >
        {() => (
          <>
            <p className="text-[13px] font-semibold text-text">{reading}</p>
            {share !== null && (
              <div aria-hidden="true" className="h-1.5 overflow-hidden rounded-full bg-field/30">
                <div className={`h-full rounded-full bg-current ${colour}`} style={{ width: `${Math.min(100, share * 100)}%` }} />
              </div>
            )}
            {children}
          </>
        )}
      </Popover>
    </>
  )
}

/** The last line behind the ring: what happens when it is full, and doing it now. */
export function CompactLine({ says, disabled, title, onCompact }: { says: string; disabled: boolean; title: string; onCompact: () => void }): React.JSX.Element {
  return (
    <div className="flex items-center justify-between gap-2 border-t border-edge pt-2.5">
      <span>{says}</span>
      <button type="button" disabled={disabled} title={title} onClick={onCompact} className="shrink-0 rounded-md border border-field px-2 py-1 text-text hover:border-accent disabled:border-edge disabled:text-muted">
        Compact now
      </button>
    </div>
  )
}
