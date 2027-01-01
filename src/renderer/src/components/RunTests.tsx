import { useEffect, useState } from 'react'
import type { CodingRunSummary } from '@shared/coding.js'
import type { CommandEvidence } from '@shared/evidence.js'
import { useCodingStore } from '../state/codingStore.js'
import { Icon } from './Icon.js'
import { LINK } from './page.js'

/**
 * The last command after the last change, which is as close to a test as a
 * run's record comes. Behind it is the same command before the change, as far
 * as that is known: what failed then is not the run's. Nothing here is taken
 * from what the model says.
 */
export function RunTests({ run }: { run: CodingRunSummary }): React.JSX.Element | null {
  const evidence = useCodingStore((s) => s.evidence[run.id])
  const busy = useCodingStore((s) => Boolean(s.busy[run.id]))
  const loadEvidence = useCodingStore((s) => s.loadEvidence)
  const checkBaseline = useCodingStore((s) => s.checkBaseline)
  const [open, setOpen] = useState(false)
  useEffect(() => {
    if (!evidence) void loadEvidence(run.id)
  }, [evidence, loadEvidence, run.id])

  if (!evidence?.edited) return null
  const { verification: after, baseline: before, newFailures, preexisting, fixed, testFilesChanged, drifted } = evidence
  if (!after) {
    return (
      <div title="Nothing was run after the last change" className="flex items-center gap-2.5 px-3.5 py-2 text-[13px] text-amber-200">
        <Icon name="flag" className="size-3.5" />
        Not tested
      </div>
    )
  }
  const passed = after.exitCode === 0 && !after.timedOut
  const compared = Boolean(before?.outputAvailable && after.outputAvailable)
  return (
    <div className="text-[13px]">
      <button type="button" aria-expanded={open} title="The last command after the last change" onClick={() => setOpen(!open)} className="flex w-full items-center gap-2.5 px-3.5 py-2 text-left hover:bg-hover">
        <Icon name={passed ? 'check' : 'close'} className={passed ? 'size-3.5 text-emerald-300' : 'size-3.5 text-rose-300'} />
        <span className="min-w-0 flex-1 truncate font-mono text-xs">{after.command}</span>
        {/* A pass that came from changing the tests is not one. */}
        {testFilesChanged.length > 0 && <span className="shrink-0 text-amber-200">It changed tests</span>}
        {compared && newFailures.length > 0 && <span className="shrink-0 text-rose-300">{newFailures.length} new failure{newFailures.length === 1 ? '' : 's'}</span>}
        <span className={`shrink-0 ${passed ? 'text-muted' : 'text-rose-300'}`}>{ending(after)}</span>
        <Icon name={open ? 'open' : 'closed'} className="size-3.5 text-muted" />
      </button>
      {open && (
        <div className="flex flex-col gap-2 px-3.5 pb-3 pl-9.5 text-xs text-muted">
          <p className="flex items-center gap-3">
            <span>Before the change: {before ? <span className={before.exitCode === 0 ? 'text-text' : 'text-rose-300'}>{ending(before)}</span> : 'not known'}</span>
            <button type="button" disabled={busy} title="Runs this command once on the project as it was" onClick={() => void checkBaseline(run.id)} className={LINK}>
              {busy ? 'Running…' : before ? 'Run it again' : 'Find out'}
            </button>
          </p>
          <Failures title="New" lines={newFailures} colour="text-rose-300" />
          <Failures title="Failed before too" lines={preexisting} colour="text-amber-200" />
          <Failures title="Fixed" lines={fixed} colour="text-emerald-300" />
          <Failures title="Tests it changed" lines={testFilesChanged} colour="text-amber-200" />
          <Failures title="You changed since, so this is the project as it is now" lines={drifted} colour="text-amber-200" />
        </div>
      )}
    </div>
  )
}

const ending = (c: CommandEvidence): string => (c.timedOut ? 'took too long' : `exit ${c.exitCode ?? '?'}`)

function Failures({ title, lines, colour }: { title: string; lines: string[]; colour: string }): React.JSX.Element | null {
  if (lines.length === 0) return null
  return (
    <div>
      <p className={colour}>{title}</p>
      <ul className="pl-3 font-mono">
        {lines.slice(0, 12).map((line) => <li key={line} title={line} className="truncate">{line}</li>)}
        {lines.length > 12 && <li>… {lines.length - 12} more</li>}
      </ul>
    </div>
  )
}
