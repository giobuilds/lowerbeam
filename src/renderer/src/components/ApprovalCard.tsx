import { useState } from 'react'
import { askedWhere, shownArgs, type ApprovalAsked } from '@shared/coding.js'
import { useCodingStore } from '../state/codingStore.js'
import { Icon } from './Icon.js'
import { BUTTON, LINK, PRIMARY } from './page.js'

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
    <section aria-label="Allow this tool call?" className="flex flex-col gap-2 rounded-lg border border-amber-800 bg-panel p-3.5 text-[13px]">
      <div className="flex items-center gap-2">
        <Icon name={asked.web ? 'globe' : 'tools'} className="size-4 text-muted" />
        <h3 className="font-semibold">Allow this tool call?</h3>
        <span className="ml-auto flex items-center gap-1.5 text-xs text-amber-200"><Icon name="clock" className="size-3.5" />Task paused</span>
      </div>
      <p className="text-muted">
        <span className="font-mono text-xs text-text">{asked.tool}</span> on <span className="text-text">{asked.server}</span>, {askedWhere(asked)}
      </p>
      {asked.about && (
        <p className="line-clamp-2 text-xs text-muted" title={asked.about}>
          {asked.about}
        </p>
      )}
      <p className="text-xs text-muted">{args.length > 0 ? 'It will send' : 'It sends nothing with it'}</p>
      {args.length > 0 && (
        <dl className="max-h-80 space-y-1 overflow-y-auto rounded-md bg-ink p-2.5 text-xs">
          {args.map(([name, value]) => (
            <div key={name} className="flex gap-3">
              <dt className="w-24 shrink-0 truncate font-mono text-muted" title={name}>
                {name}
              </dt>
              <dd className="min-w-0 whitespace-pre-wrap break-words text-text">
                {whole || value.length <= CUT ? value : `${value.slice(0, CUT)}…`}
              </dd>
            </div>
          ))}
        </dl>
      )}
      {long && (
        <button type="button" aria-expanded={whole} onClick={() => setWhole(!whole)} className={`${LINK} self-start`}>
          {whole ? 'Show less' : 'Show more'}
        </button>
      )}
      <div className="flex justify-end gap-2">
        <button type="button" disabled={sent} onClick={() => answer(false)} className={BUTTON}>Don’t allow</button>
        <button type="button" disabled={sent} onClick={() => answer(true)} className={PRIMARY}>Allow</button>
      </div>
    </section>
  )
}
