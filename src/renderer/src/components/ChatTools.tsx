import { useEffect, useState } from 'react'
import type { ToolDefinition } from '@shared/types.js'
import { chosenTools, searchMode, type SearchMode } from '@shared/autoSearch.js'
import { CALCULATE, DATE_TIME, enabledToolCost, groupChatTools, serverToggleState } from '@shared/chatTools.js'
import { CREATE_FILE } from '@shared/chatFiles.js'
import { SEARCH_DOCUMENTS } from '@shared/documents.js'
import { servedModel } from '@shared/served.js'
import { activeConversation, isStreaming, useChatStore } from '../state/chatStore.js'
import { useServerStore } from '../state/serverStore.js'
import { Icon, type IconName } from './Icon.js'
import { CARD, Choice, IconButton, Row, Section } from './page.js'

const ICONS: Record<string, IconName> = { [CREATE_FILE]: 'file', [CALCULATE]: 'sum', [DATE_TIME]: 'clock', [SEARCH_DOCUMENTS]: 'folder', fetch_page: 'globe' }

const SEARCH_MODES: [SearchMode, string, string][] = [
  ['off', 'Off', 'Only when you press Search'],
  ['auto', 'Auto', 'When a message needs something new, live or local. It can read pages too'],
  ['on', 'On', 'Whenever the model wants to']
]

/**
 * What the model may use in this chat. Every tool that is on is described to
 * the model with every message, used or not, so what that costs is in view.
 * An MCP server is one switch, and its tools are behind it.
 */
export function ChatTools({ onConfigure }: { onConfigure: () => void }): React.JSX.Element | null {
  const tools = useChatStore((s) => s.availableTools)
  const enabled = useChatStore((s) => activeConversation(s)?.tools) ?? []
  const formatted = useChatStore((s) => (activeConversation(s)?.output?.mode ?? 'text') !== 'text')
  const streaming = useChatStore((s) => (s.activeId ? isStreaming(s, s.activeId) : false))
  // Said of a model that runs. With none, there is nothing to say yet.
  const cannotCall = useServerStore((s) => servedModel(s.status, s.activeModel)?.supportsTools === false)
  const { toggleTool, toggleServer, setSearchMode } = useChatStore.getState()
  const names = useServerNames()
  const [opened, setOpened] = useState<string | null>(null)
  if (tools.length === 0) return null

  const { builtin, servers } = groupChatTools(tools)
  const chosen = chosenTools(enabled)
  const mode = searchMode(enabled)
  const cost = enabledToolCost(tools, chosen)
  // llama.cpp does not do both in one request, and a reply keeps the tools it began with.
  const off = formatted || streaming
  const note = cannotCall ? 'This model cannot use tools' : formatted ? 'Off while replies have a format' : streaming ? 'Not while it answers' : null
  const chip = (tool: ToolDefinition): React.JSX.Element => (
    <Chip
      key={tool.name}
      icon={ICONS[tool.name] ?? 'tools'}
      label={tool.label}
      title={tool.description}
      state={chosen.includes(tool.name) ? 'on' : 'off'}
      // On Auto, it comes with the search.
      disabled={off || (tool.name === 'fetch_page' && mode === 'auto')}
      onClick={() => void toggleTool(tool.name)}
    />
  )

  return (
    <Section
      title="Tools"
      aside={
        <>
          {note ? <span className="text-xs text-amber-200">{note}</span> : cost > 0 && <span title="Sent with every message, used or not" className="text-xs text-muted">{cost} tokens</span>}
          <IconButton icon="tools" label="Set up tools" onClick={onConfigure} />
        </>
      }
    >
      <div className="flex flex-wrap gap-1.5">
        {builtin.filter((tool) => tool.name !== 'web_search').map(chip)}
        {!tools.some((tool) => tool.name === SEARCH_DOCUMENTS) && (
          <Chip icon="folder" label="Search documents…" title="Choose a folder first" state="off" onClick={onConfigure} />
        )}
        {servers.map((server) => {
          const state = serverToggleState(enabled, server.tools.map((tool) => tool.name))
          const name = names[server.id] ?? server.id
          const on = server.tools.filter((tool) => enabled.includes(tool.name)).length
          const open = opened === server.id
          return (
            <span key={server.id} className="flex items-center">
              <Chip icon="tools" label={name} title="Asks before each call" state={state} count={state === 'mixed' ? `${on} of ${server.tools.length}` : undefined} disabled={off} onClick={() => void toggleServer(server.id)} />
              {server.tools.length > 1 && <IconButton icon={open ? 'open' : 'closed'} label={`${open ? 'Hide' : 'Show'} the tools of ${name}`} onClick={() => setOpened(open ? null : server.id)} />}
            </span>
          )
        })}
      </div>
      {servers.filter((server) => server.id === opened).map((server) => (
        <div key={server.id} role="group" aria-label={`Tools of ${names[server.id] ?? server.id}`} className="mt-1.5 flex flex-wrap gap-1.5 border-l-2 border-edge pl-2.5">
          {server.tools.map(chip)}
        </div>
      ))}
      {builtin.some((tool) => tool.name === 'web_search') && (
        <div className={`${CARD} mt-2.5`}>
          <Row icon="search" label="Web search" hint={mode !== 'off' && <SearchesGoTo />}>
            <Choice label="Web search" value={mode} options={SEARCH_MODES} disabled={off} onChange={(next) => void setSearchMode(next)} />
          </Row>
        </div>
      )}
    </Section>
  )
}

function Chip({ icon, label, title, state, count, disabled, onClick }: { icon: IconName; label: string; title: string; state: 'on' | 'off' | 'mixed'; count?: string; disabled?: boolean; onClick: () => void }): React.JSX.Element {
  const on = state !== 'off'
  return (
    <button
      type="button"
      aria-pressed={state === 'mixed' ? 'mixed' : on}
      title={title}
      disabled={disabled}
      onClick={onClick}
      className={`flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[13px] disabled:opacity-40 ${on ? 'border-accent bg-accent/12 text-text' : 'border-field text-muted enabled:hover:bg-hover'}`}
    >
      <Icon name={icon} className={on ? 'size-3.5 text-accent' : 'size-3.5'} />
      {label}
      {count && <span className="text-xs">{count}</span>}
    </button>
  )
}

/** The names the person gave their MCP servers. */
function useServerNames(): Record<string, string> {
  const [names, setNames] = useState<Record<string, string>>({})
  const loadTools = useChatStore((s) => s.loadTools)
  useEffect(() => {
    const apply = (configs: { id: string; name: string }[]): void => setNames(Object.fromEntries(configs.map(({ id, name }) => [id, name])))
    void window.llama.mcp.list().then((snap) => apply(snap.configs)).catch(() => {})
    return window.llama.mcp.onChanged((snap) => {
      apply(snap.configs)
      void loadTools()
    })
  }, [loadTools])
  return names
}

/** What the model searches for leaves this computer, and where it goes is not something the person picked. */
function SearchesGoTo(): React.JSX.Element | null {
  const [backend, setBackend] = useState<string | null>(null)
  useEffect(() => {
    void window.llama.search.getBackend().then(setBackend).catch(() => setBackend(''))
  }, [])
  if (backend === null) return null
  let host = backend
  try {
    host = new URL(backend).host
  } catch {
    // Shown as it was entered.
  }
  return <span title={backend || undefined}>Searches go to {host || 'DuckDuckGo'}</span>
}
