import { useEffect, useState } from 'react'
import type { PromptPreset, ToolDefinition } from '@shared/types.js'
import { DEFAULT_OUTPUT, outputConstraint, type OutputMode } from '@shared/structuredOutput.js'
import { chosenTools, searchMode, type SearchMode } from '@shared/autoSearch.js'
import { SEARCH_DOCUMENTS } from '@shared/documents.js'
import { enabledToolCost, groupChatTools, serverToggleState } from '@shared/chatTools.js'
import { activeConversation, isStreaming, useChatStore } from '../state/chatStore.js'
import { useServerStore } from '../state/serverStore.js'
import { servedModel } from '@shared/served.js'

/**
 * Which tools the model may call.
 *
 * Built-in tools are switched one by one. An MCP server can be switched as a
 * group, because every enabled definition is sent with every message whether
 * it is used or not — measured at roughly 50 tokens each on this machine. The
 * running cost is shown so the trade is visible at the point of making it.
 */
/**
 * A conversation outlives its context window; this decides what happens then.
 *
 * Off, a reply eventually stops mid-sentence and the next message is refused
 * outright. On, the oldest turns are traded for a summary of them — which
 * costs a little accuracy about the distant past to keep the chat going.
 */
function CompactionToggle(): React.JSX.Element | null {
  const conversation = useChatStore(activeConversation)
  const setAutoCompact = useChatStore((s) => s.setAutoCompact)
  const limit = useServerStore((s) => servedModel(s.status, s.activeModel)?.contextPerSlot ?? null)
  if (!conversation) return null

  return (
    <section className="rounded border border-edge bg-ink/50 p-2.5">
      <h3 className="text-[11px] font-medium text-muted">Context</h3>
      <label className="mt-1.5 flex gap-2">
        <input
          type="checkbox"
          className="mt-0.5"
          checked={conversation.autoCompact}
          onChange={(e) => void setAutoCompact(e.target.checked)}
        />
        <span>
          <span className="text-xs text-slate-200">Summarise older messages when the window fills</span>
          <span className="block text-[11px] leading-snug text-muted">
            {limit
              ? `This chat has ${limit.toLocaleString()} tokens to work with. `
              : 'Start a model to see how much room this chat has. '}
            Without this, a reply stops mid-sentence once that runs out.
          </span>
        </span>
      </label>
    </section>
  )
}

function ToolToggles({ onConfigure }: { onConfigure: () => void }): React.JSX.Element | null {
  const tools = useChatStore((s) => s.availableTools)
  const enabled = useChatStore((s) => activeConversation(s)?.tools ?? [])
  const toggle = useChatStore((s) => s.toggleTool)
  const toggleServer = useChatStore((s) => s.toggleServer)
  const streaming = useChatStore((s) => (s.activeId ? isStreaming(s, s.activeId) : false))
  // Said of a model that runs. With none, there is nothing to say yet.
  const cannotCall = useServerStore((s) => servedModel(s.status, s.activeModel)?.supportsTools === false)
  const serverNames = useMcpServerNames()
  const [openServers, setOpenServers] = useState<Record<string, boolean>>({})
  if (tools.length === 0) return null

  const grouped = groupChatTools(tools)
  const cost = enabledToolCost(tools, chosenTools(enabled))

  return (
    <section className="rounded border border-edge bg-ink/50 p-2.5">
      <div className="flex items-baseline gap-2">
        <h3 className="text-[11px] font-medium text-muted">Tools</h3>
        {cost > 0 && (
          <span className="text-[11px] text-muted" title="Sent with every message in this conversation">
            ~{cost} tokens per message
          </span>
        )}
        <button
          type="button"
          onClick={onConfigure}
          className="ml-auto text-[11px] text-muted hover:text-slate-200"
        >
          Configure…
        </button>
      </div>

      {cannotCall && (
        <p className="mt-1 text-[11px] text-amber-300">
          The running model does not support tool calls, so these will be ignored.
        </p>
      )}

      {streaming && (
        <p className="mt-1 text-[11px] text-muted">
          Tools stay as they are until this reply finishes.
        </p>
      )}

      <div className="mt-1.5 space-y-1">
        {grouped.builtin.map((t) =>
          t.name === 'web_search' ? (
            <SearchChoice key={t.name} mode={searchMode(enabled)} disabled={streaming} onConfigure={onConfigure} />
          ) : (
            <ToolToggle
              key={t.name}
              tool={t}
              enabled={chosenTools(enabled)}
              disabled={streaming || (t.name === 'fetch_page' && searchMode(enabled) === 'auto')}
              onToggle={toggle}
              onConfigure={onConfigure}
            />
          )
        )}

        {!tools.some((t) => t.name === SEARCH_DOCUMENTS) && (
          <p className="pl-5 text-xs text-muted">
            Search documents{' '}
            <button type="button" onClick={onConfigure} className="text-[11px] text-accent hover:underline">Choose a folder first</button>
          </p>
        )}

        {grouped.servers.map((server) => {
          const names = server.tools.map((t) => t.name)
          const state = serverToggleState(enabled, names)
          const open = Boolean(openServers[server.id])
          const label = serverNames[server.id] ?? server.id
          const serverCost = enabledToolCost(server.tools, enabled)
          return (
            <div key={server.id} className="rounded border border-edge/80 bg-ink/30 p-1.5">
              <div className="flex items-start gap-2">
                <input
                  type="checkbox"
                  className="mt-0.5"
                  checked={state === 'on'}
                  disabled={streaming}
                  aria-label={`${label} tools`}
                  ref={(el) => {
                    if (el) el.indeterminate = state === 'mixed'
                  }}
                  onChange={() => void toggleServer(server.id)}
                />
                <div className="min-w-0 flex-1">
                  <div className="flex items-baseline gap-2">
                    <span className="text-xs text-slate-200">{label}</span>
                    <span className="text-[11px] text-muted">
                      {server.tools.length} tool{server.tools.length === 1 ? '' : 's'}
                      {serverCost > 0 ? ` · ~${serverCost} tokens` : ''}
                    </span>
                    <button
                      type="button"
                      aria-expanded={open}
                      onClick={() => setOpenServers((current) => ({ ...current, [server.id]: !open }))}
                      className="ml-auto text-[11px] text-muted hover:text-slate-200"
                    >
                      {open ? 'Hide tools' : 'Show tools'}
                    </button>
                  </div>
                  <span className="block text-[11px] leading-snug text-muted">
                    MCP server. Asks before a tool runs.
                  </span>
                </div>
              </div>
              {open && (
                <div className="mt-1.5 space-y-1 pl-5">
                  {server.tools.map((t) => (
                    <ToolToggle
                      key={t.name}
                      tool={t}
                      enabled={enabled}
                      disabled={streaming}
                      onToggle={toggle}
                      onConfigure={onConfigure}
                    />
                  ))}
                </div>
              )}
            </div>
          )
        })}
      </div>
    </section>
  )
}

function ToolToggle({
  tool,
  enabled,
  disabled,
  onToggle,
  onConfigure
}: {
  tool: ToolDefinition
  enabled: string[]
  disabled: boolean
  onToggle: (name: string) => Promise<void>
  onConfigure: () => void
}): React.JSX.Element {
  return (
    <label className="flex gap-2">
      <input
        type="checkbox"
        className="mt-0.5"
        checked={enabled.includes(tool.name)}
        disabled={disabled}
        onChange={() => void onToggle(tool.name)}
      />
      <span>
        <span className="text-xs text-slate-200">{tool.label}</span>
        <span className="block text-[11px] leading-snug text-muted">{tool.description}</span>
        {tool.source === 'mcp' && (
          <span className="block text-[11px] text-muted">Asks before it runs.</span>
        )}
      </span>
    </label>
  )
}

const SEARCH_MODES: Array<{ mode: SearchMode; label: string; says: string }> = [
  { mode: 'off', label: 'Off', says: 'The model searches only when you press Search.' },
  {
    mode: 'auto',
    label: 'Auto',
    says: 'Lowerbeam checks each message, on this computer, and has the model search when the answer may be new, live or local. It can read pages too.'
  },
  { mode: 'on', label: 'On', says: 'The model decides for itself when to search.' }
]

function SearchChoice({ mode, disabled, onConfigure }: { mode: SearchMode; disabled: boolean; onConfigure: () => void }): React.JSX.Element {
  const choose = useChatStore((s) => s.setSearchMode)
  return (
    <fieldset disabled={disabled} className="pb-1">
      <legend className="text-xs text-slate-200">Web search</legend>
      <div className="mt-0.5 flex gap-3">
        {SEARCH_MODES.map((option) => (
          <label key={option.mode} className="flex items-center gap-1.5 text-xs text-slate-200">
            <input type="radio" name="search-mode" checked={mode === option.mode} onChange={() => void choose(option.mode)} />
            {option.label}
          </label>
        ))}
      </div>
      <span className="block text-[11px] leading-snug text-muted">{SEARCH_MODES.find((option) => option.mode === mode)!.says}</span>
      {mode !== 'off' && <SearchProvider onConfigure={onConfigure} />}
    </fieldset>
  )
}

/** Configured MCP names, so a group is labelled the way the user named the server. */
function useMcpServerNames(): Record<string, string> {
  const [names, setNames] = useState<Record<string, string>>({})
  const loadTools = useChatStore((s) => s.loadTools)
  useEffect(() => {
    const apply = (configs: Array<{ id: string; name: string }>): void => {
      const next: Record<string, string> = {}
      for (const config of configs) next[config.id] = config.name
      setNames(next)
    }
    void window.llama.mcp.list().then((snap) => apply(snap.configs)).catch(() => {})
    return window.llama.mcp.onChanged((snap) => {
      apply(snap.configs)
      void loadTools()
    })
  }, [loadTools])
  return names
}

/**
 * Where the model's searches go, said as soon as search is turned on: the
 * queries it writes leave the machine, and the default engine is a third
 * party the user never picked.
 */
function SearchProvider({ onConfigure }: { onConfigure: () => void }): React.JSX.Element {
  const [backend, setBackend] = useState<string | null>(null)
  useEffect(() => {
    void window.llama.search.getBackend().then(setBackend).catch(() => setBackend(''))
  }, [])
  if (backend === null) return <></>
  let host = backend
  try {
    host = new URL(backend).host
  } catch {
    // Shown as it was entered.
  }
  return (
    <span className="mt-0.5 block text-[11px] leading-snug text-amber-200/80">
      The queries the model writes are sent to {backend ? <code title={backend}>{host}</code> : 'DuckDuckGo'}.{' '}
      <button type="button" onClick={onConfigure} className="text-accent hover:underline">
        {backend ? 'Change' : 'Use your own SearXNG instead'}
      </button>
    </span>
  )
}

/**
 * Per-conversation sampler settings and system prompt. They live with the
 * conversation rather than globally, so reopening an old chat reproduces the
 * conditions it was created under.
 */
export function ChatSettings({
  onConfigureTools
}: {
  onConfigureTools: () => void
}): React.JSX.Element | null {
  const active = useChatStore(activeConversation)
  const setSettings = useChatStore((s) => s.setSettings)
  const setSystemPrompt = useChatStore((s) => s.setSystemPrompt)
  if (!active) return null
  const s = active.settings

  return (
    <div className="max-h-[70%] min-h-0 overflow-y-auto border-b border-edge bg-panel/60 p-3">
      <div className="mx-auto max-w-3xl space-y-3">
        <ToolToggles onConfigure={onConfigureTools} />
        <CompactionToggle />

        <div className="block">
          <span className="flex items-center gap-2 text-[11px] font-medium text-muted">
            System prompt
            <Presets current={active.systemPrompt} onApply={(text) => void setSystemPrompt(text)} />
          </span>
          <textarea
            aria-label="System prompt"
            value={active.systemPrompt}
            onChange={(e) => void setSystemPrompt(e.target.value)}
            rows={2}
            placeholder="Optional instructions that apply to the whole conversation"
            className="mt-1 w-full resize-y rounded border border-field bg-ink px-2 py-1.5 text-xs outline-none focus:border-accent"
          />
        </div>

        <OutputFormat />

        <div className="grid grid-cols-3 gap-3">
          <Slider label="Temperature" value={s.temperature} min={0} max={2} step={0.05}
            onChange={(v) => void setSettings({ temperature: v })} />
          <Slider label="Top-p" value={s.topP} min={0} max={1} step={0.01}
            onChange={(v) => void setSettings({ topP: v })} />
          <Slider label="Min-p" value={s.minP} min={0} max={1} step={0.01}
            onChange={(v) => void setSettings({ minP: v })} />
          <Slider label="Top-k" value={s.topK} min={0} max={200} step={1}
            onChange={(v) => void setSettings({ topK: v })} />
          <Slider label="Repeat penalty" value={s.repeatPenalty} min={1} max={2} step={0.01}
            onChange={(v) => void setSettings({ repeatPenalty: v })} />
          <label className="block">
            <span className="text-[11px] font-medium text-muted">Max tokens</span>
            <input
              type="number"
              min={-1}
              value={s.maxTokens}
              onChange={(e) => void setSettings({ maxTokens: Number(e.target.value) })}
              className="mt-1 w-full rounded border border-field bg-ink px-2 py-1 text-xs outline-none focus:border-accent"
            />
            <span className="text-[10px] text-muted">-1 = until the model stops</span>
          </label>
        </div>

        <Export id={active.id} />
      </div>
    </div>
  )
}

/**
 * Saved system prompts: apply one to this conversation, save the current one
 * under a name, or delete the one applied. Kept in settings, so every
 * conversation sees the same list.
 */
function Presets({ current, onApply }: { current: string; onApply: (text: string) => void }): React.JSX.Element {
  const [presets, setPresets] = useState<PromptPreset[]>([])
  const [naming, setNaming] = useState(false)
  const [name, setName] = useState('')
  useEffect(() => {
    void window.llama.presets.list().then(setPresets)
  }, [])
  const applied = presets.find((p) => p.text === current && current.trim() !== '')
  const save = async (list: PromptPreset[]): Promise<void> => setPresets(await window.llama.presets.save(list))

  if (naming) {
    return (
      <span className="ml-auto flex items-center gap-1 font-normal">
        <input
          autoFocus
          value={name}
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape') setNaming(false)
            if (e.key === 'Enter' && name.trim()) {
              void save([...presets.filter((p) => p.name !== name.trim()), { id: crypto.randomUUID(), name: name.trim(), text: current }])
              setNaming(false)
              setName('')
            }
          }}
          placeholder="Name, then Enter"
          className="w-36 rounded border border-field bg-ink px-1.5 py-0.5 text-[11px] outline-none focus:border-accent"
        />
      </span>
    )
  }
  return (
    <span className="ml-auto flex items-center gap-2 font-normal">
      {presets.length > 0 && (
        <select
          aria-label="Presets"
          value={applied?.id ?? ''}
          onChange={(e) => {
            const p = presets.find((x) => x.id === e.target.value)
            if (p) onApply(p.text)
          }}
          className="rounded border border-field bg-ink px-1 py-0.5 text-[11px] text-slate-200 outline-none"
        >
          <option value="">{applied ? applied.name : 'Presets…'}</option>
          {presets.map((p) => (
            <option key={p.id} value={p.id}>{p.name}</option>
          ))}
        </select>
      )}
      {current.trim() && !applied && (
        <button type="button" onClick={() => setNaming(true)} className="text-[11px] text-accent hover:underline">
          Save as preset
        </button>
      )}
      {applied && (
        <button type="button" onClick={() => void save(presets.filter((p) => p.id !== applied.id))} className="text-[11px] text-muted hover:text-rose-300">
          Delete preset
        </button>
      )}
    </span>
  )
}

const SCHEMA_EXAMPLE = '{\n  "type": "object",\n  "properties": { "answer": { "type": "string" }, "confidence": { "type": "number" } },\n  "required": ["answer"]\n}'
const GRAMMAR_EXAMPLE = 'root ::= "yes" | "no"'

/**
 * What replies must be: free text, JSON matching a schema, or text matching a
 * GBNF grammar. Checked as it is typed, and again before anything is sent.
 * While a reply is constrained, tools are not offered: llama.cpp does not do
 * both in one request.
 */
function OutputFormat(): React.JSX.Element | null {
  const active = useChatStore(activeConversation)
  const setOutput = useChatStore((s) => s.setOutput)
  if (!active) return null
  const output = { ...DEFAULT_OUTPUT, ...active.output }
  const check = outputConstraint(output)
  const text = output.mode === 'json' ? output.schema : output.grammar
  return (
    <div className="block">
      <span className="flex items-center gap-2 text-[11px] font-medium text-muted">
        Reply format
        <select
          aria-label="Reply format"
          value={output.mode}
          onChange={(e) => void setOutput({ mode: e.target.value as OutputMode })}
          className="rounded border border-field bg-ink px-1 py-0.5 text-[11px] font-normal text-slate-200 outline-none"
        >
          <option value="text">Free text</option>
          <option value="json">JSON matching a schema</option>
          <option value="grammar">Text matching a grammar (GBNF)</option>
        </select>
        {output.mode !== 'text' && active.tools.length > 0 && <span className="font-normal text-amber-200/80">tools are not offered while the reply is constrained</span>}
      </span>
      {output.mode !== 'text' && (
        <>
          <textarea
            aria-label="Schema or grammar"
            value={text}
            onChange={(e) => void setOutput(output.mode === 'json' ? { schema: e.target.value } : { grammar: e.target.value })}
            rows={4}
            spellCheck={false}
            placeholder={output.mode === 'json' ? SCHEMA_EXAMPLE : GRAMMAR_EXAMPLE}
            className="mt-1 w-full resize-y rounded border border-field bg-ink px-2 py-1.5 font-mono text-[11px] outline-none focus:border-accent"
          />
          <span className={`text-[10px] ${check.ok ? 'text-muted' : 'text-rose-300'}`}>
            {check.ok
              ? output.mode === 'json'
                ? 'The reply will be JSON that matches this schema.'
                : 'The reply will match this grammar.'
              : check.error}
          </span>
        </>
      )}
    </div>
  )
}

/** Export this conversation; the main process asks where to put it. */
function Export({ id }: { id: string }): React.JSX.Element {
  const [saved, setSaved] = useState<string | null>(null)
  const run = async (format: 'md' | 'json'): Promise<void> => {
    const path = await window.llama.chat.export(id, format).catch(() => null)
    if (path) setSaved(path)
  }
  return (
    <div className="flex items-center gap-3 text-[11px] text-muted">
      <span>Export</span>
      <button type="button" onClick={() => void run('md')} className="text-accent hover:underline">Markdown</button>
      <button type="button" onClick={() => void run('json')} className="text-accent hover:underline">JSON</button>
      {saved && <span className="truncate" title={saved}>saved to {saved}</span>}
    </div>
  )
}

function Slider({
  label, value, min, max, step, onChange
}: {
  label: string; value: number; min: number; max: number; step: number
  onChange: (v: number) => void
}): React.JSX.Element {
  return (
    <label className="block">
      <span className="flex justify-between text-[11px] font-medium text-muted">
        {label} <span className="text-slate-300">{value}</span>
      </span>
      <input
        type="range"
        min={min} max={max} step={step} value={value}
        onChange={(e) => onChange(Number(e.target.value))}
        className="mt-1 w-full accent-[var(--color-accent)]"
      />
    </label>
  )
}
