import { useState, type ReactNode } from 'react'
import type { ToolCallView, ToolSource } from '@shared/types.js'
import { WEB_TOOLS } from '@shared/autoSearch.js'
import { argumentsOf, chatStep, siteOf, sourcesOf, type ChatStep } from '@shared/chatSteps.js'
import { askedWhere, shownArgs } from '@shared/coding.js'
import { mcpDecisions } from '@shared/mcpConfirm.js'
import { useChatStore } from '../state/chatStore.js'
import { AskToRun } from './AskToRun.js'
import { Icon } from './Icon.js'
import { Spinner, TONES, Words } from './RunSteps.js'
import { useMcpServers } from './useMcpServers.js'

/** More steps than this are folded away once the reply is there. */
const STEPS = 3
/** What one search finds, and a page or two. */
const SOURCES = 6
const LINE = '-ml-1 flex max-w-full items-center gap-1.5 rounded-md px-1 py-0.5 text-xs'

/**
 * What the model did before it answered, a line for each. What a tool gave it
 * is behind its line: a wall of page text above every reply would bury the
 * reply. Where it comes from stays in view, as that is worth being able to check.
 */
export function ToolCalls({ calls, streaming }: { calls: ToolCallView[]; streaming: boolean }): React.JSX.Element {
  const [open, setOpen] = useState(false)
  const asked = calls.find((call) => call.awaiting)
  const steps = calls.filter((call) => !call.awaiting)
  const fold = !streaming && steps.length > STEPS
  const sources = sourcesOf(calls)
  return (
    <div className="mb-2 flex flex-col gap-1.5">
      {fold && (
        <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className={`${LINE} self-start text-muted hover:bg-hover hover:text-text`}>
          <Icon name={open ? 'open' : 'closed'} className="size-3.5" />
          {steps.length} steps
        </button>
      )}
      {steps.length > 0 && (!fold || open) && (
        <ol className={`flex flex-col gap-1 ${fold ? 'pl-5' : ''}`}>
          {steps.map((call) => <Line key={call.id} call={call} />)}
        </ol>
      )}
      {sources.length > 0 && <Sources sources={sources} />}
      {asked && <Asked key={asked.id} call={asked} />}
    </div>
  )
}

function Line({ call }: { call: ToolCallView }): React.JSX.Element {
  const [open, setOpen] = useState(false)
  const step = chatStep(call)
  const why = call.reason && `Searched by Auto: ${call.reason}`
  const cost = call.approxTokens !== undefined && `About ${call.approxTokens.toLocaleString()} tokens`
  const title = [why, cost].filter(Boolean).join('\n') || undefined
  const colour = step.tone ? TONES[step.tone] : 'text-muted'
  const words: ReactNode = <>{step.running ? <Spinner /> : <Icon name={step.icon} className="size-3.5" />}<Words step={step} /></>
  if (step.running || !(call.content || why)) return <li role={step.running ? 'status' : undefined} title={title} className={`${LINE} ${colour}`}>{words}</li>
  return (
    <li>
      <button type="button" aria-expanded={open} title={title} onClick={() => setOpen(!open)} className={`${LINE} hover:bg-hover ${colour}`}>
        {words}
        <Icon name={open ? 'open' : 'closed'} className="size-3.5" />
      </button>
      {open && (
        <div className="mt-1 max-h-64 overflow-auto whitespace-pre-wrap break-words border-l-2 border-edge pl-3 text-xs leading-5 text-muted">
          {why && <p>{why}</p>}
          {call.content}
        </div>
      )}
    </li>
  )
}

const CHIP = 'max-w-60 truncate rounded-full border border-edge px-2.5 py-0.5 text-xs text-muted hover:bg-hover hover:text-text'

function Sources({ sources }: { sources: ToolSource[] }): React.JSX.Element {
  const [all, setAll] = useState(false)
  const shown = all ? sources : sources.slice(0, SOURCES)
  return (
    <div role="group" aria-label="Sources" className="flex flex-wrap gap-1.5">
      {shown.map((source, at) => source.file
        ? <button key={at} type="button" onClick={() => openDocument(source.file!)} title={`Open ${source.file}`} className={CHIP}>{source.title}</button>
        : <a key={at} href={source.url} title={[source.title, source.url].filter(Boolean).join('\n')} className={CHIP}>{siteOf(source.url)}</a>)}
      {shown.length < sources.length && <button type="button" aria-label="Show all sources" onClick={() => setAll(true)} className={CHIP}>+{sources.length - shown.length}</button>}
    </div>
  )
}

function Asked({ call }: { call: ToolCallView }): React.JSX.Element {
  const servers = useMcpServers()
  const answer = async (allow: boolean): Promise<boolean> => {
    mcpDecisions.decide(call.id, allow)
    return true
  }
  const args = shownArgs(argumentsOf(call))
  if ((WEB_TOOLS as readonly string[]).includes(call.name)) {
    return (
      <AskToRun icon="globe" title="Send this to the internet?" waits="Waiting for you" args={args} onAnswer={answer}>
        <p className="text-muted">This chat has passages from your documents.</p>
      </AskToRun>
    )
  }
  const [id, ...tool] = call.name.split('__')
  const server = servers.find((one) => one.id === id)
  const web = /^https?:/i.test(server?.command ?? '')
  return (
    <AskToRun icon={web ? 'globe' : 'tools'} title="Allow this tool call?" waits="Waiting for you" args={args} onAnswer={answer}>
      <p className="text-muted">
        <span className="font-mono text-xs text-text">{tool.join('__') || call.name}</span> on <span className="text-text">{server?.name ?? id}</span>{server && `, ${askedWhere({ web, sandbox: server.sandbox })}`}
      </p>
    </AskToRun>
  )
}

function openDocument(file: string): void {
  void window.llama.documents.open(file).catch((err: Error) => useChatStore.setState({ error: err.message }))
}
