import { useState } from 'react'
import { shownArgs, type ApprovalAsked } from '@shared/coding.js'
import { useCodingStore } from '../state/codingStore.js'

/** Longer than this, a value is cut until the person asks for the rest. */
const CUT = 300

/**
 * A run waits here before a call to an MCP server. Stop is not on the card:
 * the composer has it.
 */
export function ApprovalCard({ runId, asked }: { runId: string; asked: ApprovalAsked }): React.JSX.Element {
  const decide = useCodingStore((s) => s.decide)
  const [sent, setSent] = useState(false)
  const [whole, setWhole] = useState(false)
  const args = shownArgs(asked.args)
  const long = args.some(([, value]) => value.length > CUT)
  const answer = (allow: boolean): void => {
    setSent(true)
    void decide(runId, asked.approval, allow).then((taken) => {
      if (!taken) setSent(false)
    })
  }

  return (
    <section aria-label="Allow this tool call?" className="mb-3 rounded border border-amber-900/60 bg-amber-950/20 p-3 text-xs">
      <div className="flex items-baseline gap-2">
        <h3 className="font-medium text-slate-100">Allow this tool call?</h3>
        <span className="ml-auto text-[11px] text-amber-200">Task paused</span>
      </div>
      <p className="mt-2 text-muted">
        <span className="font-mono text-slate-200">{asked.tool}</span> on <span className="text-slate-200">{asked.server}</span>,{' '}
        {asked.web ? 'an online service' : 'a program on this computer that runs outside the sandbox'}.
      </p>
      {asked.about && (
        <p className="mt-0.5 line-clamp-2 text-[11px] text-muted" title={asked.about}>
          {asked.about}
        </p>
      )}
      <p className="mt-2 text-[11px] text-muted">{args.length > 0 ? 'It will send:' : 'It sends nothing with the call.'}</p>
      {args.length > 0 && (
        <dl className="mt-1 max-h-80 space-y-1 overflow-y-auto rounded bg-ink p-2">
          {args.map(([name, value]) => (
            <div key={name} className="flex gap-3">
              <dt className="w-24 shrink-0 truncate font-mono text-[11px] text-muted" title={name}>
                {name}
              </dt>
              <dd className="min-w-0 whitespace-pre-wrap break-words text-slate-200">
                {whole || value.length <= CUT ? value : `${value.slice(0, CUT)}…`}
              </dd>
            </div>
          ))}
        </dl>
      )}
      {long && (
        <button type="button" aria-expanded={whole} onClick={() => setWhole(!whole)} className="mt-1 text-[11px] text-muted hover:text-slate-200">
          {whole ? 'Show less' : 'Show all of it'}
        </button>
      )}
      <div className="mt-3 flex justify-end gap-2">
        <button
          type="button"
          disabled={sent}
          onClick={() => answer(false)}
          className="rounded border border-edge px-3 py-1 text-xs text-slate-200 hover:border-accent disabled:opacity-50"
        >
          Don’t allow
        </button>
        <button
          type="button"
          disabled={sent}
          onClick={() => answer(true)}
          className="rounded bg-accent px-3 py-1 text-xs font-medium text-ink disabled:opacity-50"
        >
          Allow
        </button>
      </div>
    </section>
  )
}
