import { askedWhere, shownArgs, type ApprovalAsked } from '@shared/coding.js'
import { useCodingStore } from '../state/codingStore.js'
import { AskToRun } from './AskToRun.js'

/**
 * A run waits here before a call to an MCP server. Stop is not on the card:
 * the composer has it.
 */
export function ApprovalCard({ runId, asked }: { runId: string; asked: ApprovalAsked }): React.JSX.Element {
  const decide = useCodingStore((s) => s.decide)
  return (
    <AskToRun icon={asked.web ? 'globe' : 'tools'} title="Allow this tool call?" waits="Task paused" args={shownArgs(asked.args)} onAnswer={(allow) => decide(runId, asked.approval, allow)}>
      <p className="text-muted">
        <span className="font-mono text-xs text-text">{asked.tool}</span> on <span className="text-text">{asked.server}</span>, {askedWhere(asked)}
      </p>
      {asked.about && (
        <p className="line-clamp-2 text-xs text-muted" title={asked.about}>
          {asked.about}
        </p>
      )}
    </AskToRun>
  )
}
