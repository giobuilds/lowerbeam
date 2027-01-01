import { useMemo, useState } from 'react'
import { waitingFor, type CodingRunSummary, type JournalEvent } from '@shared/coding.js'
import { runSteps, type Step } from '@shared/codingSteps.js'
import { Icon } from './Icon.js'

/** What a run did, folded away, and while it goes on what it is doing now. */
export function RunSteps({ run, events }: { run: CodingRunSummary; events: JournalEvent[] }): React.JSX.Element | null {
  const [open, setOpen] = useState(false)
  const { steps, now } = useMemo(() => runSteps(events, run.outcome === 'running'), [events, run.outcome])
  const masked = run.masked ?? []
  const count = steps.length + (masked.length ? 1 : 0)
  const going = waitingFor(run, events) ? null : now
  if (count === 0 && !going) return null
  return (
    <div className="flex flex-col gap-1.5">
      {count > 0 && (
        <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="-ml-1 flex items-center gap-1.5 self-start rounded-md px-1 py-0.5 text-xs text-muted hover:bg-hover hover:text-text">
          <Icon name={open ? 'open' : 'closed'} className="size-3.5" />
          {count} step{count === 1 ? '' : 's'}
          {run.denials > 0 && <span className="text-amber-200">· {run.denials} refused</span>}
        </button>
      )}
      {open && (
        <ol className="flex flex-col gap-1.5 pl-5">
          {masked.length > 0 && <Line step={{ seq: 0, icon: 'eye', says: `Hid ${masked.length} file${masked.length === 1 ? '' : 's'} with passwords or keys`, title: masked.join('\n') }} />}
          {steps.map((step) => <Line key={step.seq} step={step} />)}
        </ol>
      )}
      {going && (
        <div role="status" className="flex min-w-0 items-center gap-2 text-[13px] text-muted">
          <Spinner />
          <Words step={going} />
        </div>
      )}
    </div>
  )
}

export function Spinner(): React.JSX.Element {
  return <span aria-hidden="true" className="size-3.5 shrink-0 animate-spin rounded-full border-2 border-field border-t-accent" />
}

type Shown = Omit<Step, 'icon'> & { icon: Step['icon'] | 'eye' }
export const TONES = { bad: 'text-rose-300', ask: 'text-amber-200' }

function Line({ step }: { step: Shown }): React.JSX.Element {
  return (
    <li title={step.title} className={`flex min-w-0 items-center gap-2 text-[13px] ${step.tone ? TONES[step.tone] : 'text-muted'}`}>
      <Icon name={step.icon} className="size-3.5" />
      <Words step={step} />
    </li>
  )
}

export function Words({ step }: { step: Omit<Shown, 'seq'> }): React.JSX.Element {
  return (
    <span className="min-w-0 truncate">
      {step.says}
      {step.what && <> <span className={step.code ? 'font-mono text-xs' : ''}>{step.what}</span></>}
      {step.more && ` · ${step.more}`}
    </span>
  )
}
