import { useEffect, useState } from 'react'
import type { McpFolder, McpPlace, McpSandbox, McpServerConfig, McpServerState, McpSnapshot, ToolDefinition } from '@shared/types.js'
import { useChatStore } from '../state/chatStore.js'
import { withServerPlace, withServerTool } from '@shared/chatTools.js'
import { splitCommand, slug } from '@shared/command.js'
import { hostOf } from '@shared/url.js'
import { INHERITED_ENV, envLines, isWebServer, parseEnvLines, unseenPaths } from '@shared/mcpEnv.js'
import { Field, inputClass } from './Field.js'

/**
 * Where tools come from: the ones built in, the search engine web search uses,
 * and any MCP servers that supply more.
 *
 * These are properties of the app, not of a conversation — a conversation only
 * chooses which of the resulting tools to declare.
 */
export function ToolSettings({ onMemory }: { onMemory: () => void }): React.JSX.Element {
  const [snapshot, setSnapshot] = useState<McpSnapshot>({ configs: [], states: [] })
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const loadTools = useChatStore((s) => s.loadTools)

  useEffect(() => {
    void window.llama.mcp.list().then(setSnapshot)
    return window.llama.mcp.onChanged((snap) => {
      setSnapshot(snap)
      // A server reaching ready adds its tools to the list chat picks from.
      void loadTools()
    })
  }, [loadTools])

  const save = async (configs: McpServerConfig[]): Promise<void> => {
    setBusy(true)
    setError('')
    try {
      setSnapshot(await window.llama.mcp.save(configs))
      await loadTools()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="flex h-full min-h-0 flex-col" aria-labelledby="toolsettings-title">
      <header className="border-b border-edge px-5 py-3">
        <h1 id="toolsettings-title" className="text-sm font-semibold">Tools and MCP servers</h1>
        <p className="text-[11px] text-muted">What the model can reach beyond the conversation</p>
      </header>
      <div className="min-h-0 flex-1 space-y-5 overflow-y-auto p-5">
        <BuiltinTools onMemory={onMemory} />
        <SearchBackend />
        <McpServers snapshot={snapshot} busy={busy} error={error} onSave={save} />
      </div>
    </div>
  )
}

const CHAT_TOOLS = [
  ['Write files', 'Makes a text, Markdown or PDF file you can download'],
  ['Web search', 'Searches the web and cites its sources'],
  ['Read a page', 'Reads one web page as text'],
  ['Calculator and units', 'Works out sums and converts units exactly'],
  ['Date and time', 'Gives today\'s date, the time and other time zones']
] as const

const WORK_TOOLS: Array<[string, string, string]> = [
  ['List files', 'Lists one folder', 'Inspect, Edit in a copy, Edit and run'],
  ['Search', 'Finds text, a definition, or where a name is used', 'Inspect, Edit in a copy, Edit and run'],
  ['Read', 'Reads part of a file, with line numbers', 'Inspect, Edit in a copy, Edit and run'],
  ['Edit file', 'Replaces one passage', 'Edit in a copy, Edit and run'],
  ['Write file', 'Creates or replaces a file', 'Edit in a copy, Edit and run'],
  ['Run command', 'Runs a command in the sandbox, and shortens test and compiler output', 'Edit and run']
]

/** The tools that ship with the app. A chat chooses its own; Coding's are always on in the modes named. */
function BuiltinTools({ onMemory }: { onMemory: () => void }): React.JSX.Element {
  return (
    <div className="grid gap-5 lg:grid-cols-2">
      <section className="rounded border border-edge bg-ink/40 p-3">
        <h2 className="text-xs font-semibold text-slate-200">Chat</h2>
        <p className="mt-1 text-[11px] text-muted">Each chat chooses which of these it uses, in the chat's settings.</p>
        <ul className="mt-2 space-y-2">
          {CHAT_TOOLS.map(([name, desc]) => (
            <li key={name}>
              <p className="text-xs text-slate-200">{name}</p>
              <p className="text-[11px] text-muted">{desc}</p>
            </li>
          ))}
          <li className="opacity-60">
            <p className="text-xs text-slate-200">Search documents <span className="text-[11px] text-muted">Coming soon</span></p>
            <p className="text-[11px] text-muted">Finds passages in a folder you choose</p>
          </li>
          <li className="flex items-center gap-3 pt-1">
            <div className="min-w-0 flex-1">
              <p className="text-xs text-slate-200">Memory notes</p>
              <p className="text-[11px] text-muted">Sent at the start of every chat and coding run</p>
            </div>
            <button type="button" onClick={onMemory} className="rounded border border-edge px-2 py-0.5 text-[11px] text-muted hover:text-slate-200">
              Edit
            </button>
          </li>
        </ul>
      </section>
      <section className="rounded border border-edge bg-ink/40 p-3">
        <h2 className="text-xs font-semibold text-slate-200">Coding</h2>
        <p className="mt-1 text-[11px] text-muted">These are always on, in the modes named.</p>
        <ul className="mt-2 space-y-2">
          {WORK_TOOLS.map(([name, desc, modes]) => (
            <li key={name}>
              <p className="text-xs text-slate-200">{name}</p>
              <p className="text-[11px] text-muted">{desc}. {modes}.</p>
            </li>
          ))}
          <li className="opacity-60">
            <p className="text-xs text-slate-200">Library docs <span className="text-[11px] text-muted">Coming soon</span></p>
            <p className="text-[11px] text-muted">Looks up the documentation of the versions a project has installed</p>
          </li>
        </ul>
      </section>
    </div>
  )
}

/**
 * The engine behind `web_search`.
 *
 * The default engine rate-limits hard enough that a couple of searches in a row
 * start coming back empty; a SearXNG instance you run yourself does not, which
 * is the only reason this field exists.
 */
function SearchBackend(): React.JSX.Element {
  const [url, setUrl] = useState('')
  const [saved, setSaved] = useState('')
  const [error, setError] = useState('')

  useEffect(() => {
    void window.llama.search.getBackend().then((u) => {
      setUrl(u)
      setSaved(u)
    })
  }, [])

  const commit = async (): Promise<void> => {
    if (url.trim() === saved) return
    setError('')
    try {
      const stored = await window.llama.search.setBackend(url)
      setUrl(stored)
      setSaved(stored)
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    }
  }

  return (
    <section className="rounded border border-edge bg-ink/40 p-3">
      <h3 className="text-xs font-semibold text-slate-200">Web search</h3>
      <div className="mt-2">
        <Field
          label="SearXNG instance"
          hint="Leave empty to use the built-in engine, which rate-limits after a few searches in a row. Most public SearXNG instances turn off the JSON API this needs, so in practice this is for one you host yourself."
        >
          <input
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            onBlur={() => void commit()}
            placeholder="http://127.0.0.1:8888"
            spellCheck={false}
            className={inputClass}
          />
        </Field>
      </div>
      {error && <p className="mt-1 text-[11px] text-rose-300">{error}</p>}
      {!error && saved && <p className="mt-1 text-[11px] text-emerald-300">Searching through {saved}.</p>}
    </section>
  )
}

function McpServers({
  snapshot,
  busy,
  error,
  onSave
}: {
  snapshot: McpSnapshot
  busy: boolean
  error: string
  onSave: (configs: McpServerConfig[]) => Promise<void>
}): React.JSX.Element {
  const [adding, setAdding] = useState(false)
  const [box, setBox] = useState<SandboxProbe | null>(null)
  const [offline, setOffline] = useState(false)
  useEffect(() => {
    void window.llama.network.get().then((view) => setOffline(view.offline))
    return window.llama.network.onChanged((view) => setOffline(view.offline))
  }, [])
  useEffect(() => {
    void window.llama.coding.sandbox().then(setBox, () => setBox({ ok: false, reason: null, toolchain: '', servers: false }))
  }, [])
  const { configs, states } = snapshot
  const stateFor = (id: string): McpServerState | undefined => states.find((s) => s.id === id)

  const toggle = (id: string): void => {
    void onSave(configs.map((c) => (c.id === id ? { ...c, enabled: !c.enabled } : c)))
  }
  const remove = (id: string): void => {
    void onSave(configs.filter((c) => c.id !== id))
  }
  const setSandbox = (id: string, sandbox: McpSandbox | undefined): void => {
    void onSave(configs.map((c) => (c.id === id ? { ...c, sandbox } : c)))
  }
  const setEnv = (id: string, env: Record<string, string>): Promise<void> =>
    onSave(configs.map((c) => (c.id === id ? { ...c, env } : c)))
  const setPlace = (id: string, place: McpPlace, on: boolean): void => {
    void onSave(configs.map((c) => (c.id === id ? withServerPlace(c, place, on) : c)))
  }
  const setTool = (id: string, tool: string, on: boolean): void => {
    void onSave(configs.map((c) => (c.id === id ? withServerTool(c, tool, on) : c)))
  }

  return (
    <section className="rounded border border-edge bg-ink/40 p-3">
      <div className="flex items-baseline">
        <h3 className="text-xs font-semibold text-slate-200">MCP servers</h3>
        <span className="ml-2 text-[11px] text-muted">
          Programs and online services that supply extra tools over the Model Context Protocol
        </span>
        {!adding && (
          <button
            type="button"
            onClick={() => setAdding(true)}
            // Where a new one runs depends on whether there is a sandbox.
            disabled={!box}
            className="ml-auto rounded border border-edge px-2 py-0.5 text-[11px] text-muted hover:text-slate-200"
          >
            Add server
          </button>
        )}
      </div>

      {error && <p className="mt-2 text-[11px] text-rose-300">{error}</p>}

      {configs.some((c) => !isWebServer(c.command)) && (
        <p className="mt-2 text-[11px] leading-snug text-muted">
          A server gets only {INHERITED_ENV.join(', ')} from Lowerbeam, and what its own environment names. Before
          0.9.20 it got everything Lowerbeam was started with; a server that relied on a token from your shell, such
          as GITHUB_TOKEN, needs it added under Environment.
        </p>
      )}

      {configs.length === 0 && !adding && (
        <p className="mt-2 text-[11px] text-muted">
          None configured. A server is any command that speaks MCP over stdin and stdout, such as{' '}
          <code className="text-slate-300">npx -y @modelcontextprotocol/server-filesystem /home/you/notes</code>, or the web
          address of one that is online.
        </p>
      )}

      <ul className="mt-2 space-y-2">
        {configs.map((config) => (
          <ServerRow
            key={config.id}
            config={config}
            state={stateFor(config.id)}
            busy={busy}
            offline={offline}
            box={box}
            onSandbox={(sandbox) => setSandbox(config.id, sandbox)}
            onToggle={() => toggle(config.id)}
            onRemove={() => remove(config.id)}
            onSaveEnv={(env) => setEnv(config.id, env)}
            onTool={(tool, on) => setTool(config.id, tool, on)}
            onPlace={(place, on) => setPlace(config.id, place, on)}
          />
        ))}
      </ul>

      {adding && (
        <AddServer
          box={box}
          existing={configs}
          onCancel={() => setAdding(false)}
          onAdd={async (config) => {
            await onSave([...configs, config])
            setAdding(false)
          }}
        />
      )}
    </section>
  )
}

function ServerRow({
  config,
  state,
  busy,
  offline,
  box,
  onSandbox,
  onToggle,
  onRemove,
  onSaveEnv,
  onTool,
  onPlace
}: {
  config: McpServerConfig
  state: McpServerState | undefined
  busy: boolean
  offline: boolean
  box: SandboxProbe | null
  onSandbox: (sandbox: McpSandbox | undefined) => void
  onToggle: () => void
  onRemove: () => void
  onSaveEnv: (env: Record<string, string>) => Promise<void>
  onTool: (tool: string, on: boolean) => void
  onPlace: (place: McpPlace, on: boolean) => void
}): React.JSX.Element {
  const [showLog, setShowLog] = useState(false)
  const [editingEnv, setEditingEnv] = useState(false)
  const own = Object.keys(config.env ?? {})
  const web = isWebServer(config.command)
  const status = state?.status ?? 'stopped'

  return (
    <li className="rounded border border-edge bg-panel p-2.5">
      <div className="flex items-center gap-2">
        <StatusDot status={status} />
        <span className="text-xs font-medium text-slate-200">{config.name}</span>
        {state?.serverName && state.serverName !== config.name && (
          <span className="text-[11px] text-muted">({state.serverName})</span>
        )}
        {status === 'downloading' && <span className="text-[11px] text-muted">Downloading…</span>}

        <label className="ml-auto flex items-center gap-1.5 text-[11px] text-muted">
          <input type="checkbox" checked={config.enabled} disabled={busy} onChange={onToggle} />
          Enabled
        </label>
        <button
          type="button"
          onClick={onRemove}
          disabled={busy}
          className="rounded border border-edge px-2 py-0.5 text-[11px] text-muted hover:text-rose-300 disabled:opacity-50"
        >
          Remove
        </button>
      </div>

      <code className="mt-1 block truncate text-[11px] text-muted" title={commandLine(config)}>
        {commandLine(config)}
      </code>

      <p className="mt-1 text-[11px] text-muted">
        {web
          ? `Headers: ${own.join(', ') || 'none of its own'}.`
          : `Environment: the basics${own.length > 0 ? `, and ${own.join(', ')}` : ', nothing of its own'}.`}{' '}
        <button type="button" onClick={() => setEditingEnv(!editingEnv)} aria-expanded={editingEnv} disabled={busy} className="hover:text-slate-200 disabled:opacity-50">
          {editingEnv ? 'Close' : 'Edit'}
        </button>
      </p>
      {editingEnv && (
        <EnvEditor
          web={web}
          initial={config.env}
          onSave={async (env) => {
            await onSaveEnv(env)
            setEditingEnv(false)
          }}
        />
      )}

      {!web && <SandboxRow name={config.name} args={config.args} sandbox={config.sandbox} box={box} busy={busy} onChange={onSandbox} />}

      <OfferedIn places={config.offeredIn ?? ['chat']} sandbox={config.sandbox} busy={busy} onPlace={onPlace} />

      {config.sandbox && state?.package && (
        <VersionRow id={config.id} installed={state.package} enabled={config.enabled} busy={busy || status === 'downloading'} offline={offline} />
      )}

      {state?.error && <p className="mt-1 text-[11px] text-rose-300">{state.error}</p>}

      {state && state.log.length > 0 && (
        <>
          <button
            type="button"
            onClick={() => setShowLog(!showLog)}
            aria-expanded={showLog}
            className="mt-1 text-[11px] text-muted hover:text-slate-200"
          >
            {showLog ? 'Hide output' : 'Show output'}
          </button>
          {showLog && (
            <pre className="mt-1 max-h-40 overflow-auto rounded bg-ink p-2 text-[11px] leading-snug text-muted">
              {state.log.join('\n')}
            </pre>
          )}
        </>
      )}

      {status === 'ready' && state && state.tools.length > 0 && (
        <ServerTools tools={state.tools} off={config.toolsOff ?? []} busy={busy} onTool={onTool} />
      )}
      {status === 'ready' && state?.tools.length === 0 && <p className="mt-1 text-[11px] text-muted">No tools</p>}
    </li>
  )
}

const PLACES: Array<{ place: McpPlace; label: string }> = [
  { place: 'chat', label: 'Chat' },
  { place: 'ask', label: 'Inspect' },
  { place: 'edit', label: 'Edit in a copy' },
  { place: 'build', label: 'Edit and run' }
]

/** When the person is asked before a call. Coding's side of it is `reaches_out` in mcp.rs. */
function asksWhen(places: McpPlace[], sandbox: McpSandbox | undefined): string {
  if (!sandbox || !places.some((place) => place !== 'chat')) return 'You are asked before each call.'
  const asks = sandbox.internet || sandbox.folders.some((folder) => folder.write)
  return `In Coding, each run starts its own and lends it the files the run works on. ${
    asks ? 'You are asked before each call.' : 'Chat asks before each call. Coding does not: without internet and with folders it only reads, nothing can leave the sandbox.'
  }`
}

/** Where a model is offered this server: Chat, and the modes of Coding. */
function OfferedIn({
  places,
  sandbox,
  busy,
  onPlace
}: {
  places: McpPlace[]
  sandbox: McpSandbox | undefined
  busy: boolean
  onPlace: (place: McpPlace, on: boolean) => void
}): React.JSX.Element {
  return (
    <div role="group" aria-label="Offered in" className="mt-1 text-[11px] text-muted">
      <div className="flex flex-wrap items-center gap-x-3">
        <span>Offered in</span>
        {PLACES.map(({ place, label }) => (
          <label key={place} className="flex items-center gap-1">
            <input type="checkbox" checked={places.includes(place)} disabled={busy} onChange={(e) => onPlace(place, e.target.checked)} />
            {label}
          </label>
        ))}
      </div>
      <p className="mt-0.5">{asksWhen(places, sandbox)}</p>
    </div>
  )
}

/** What a running server offers, each with a switch. One that is off is not offered anywhere. */
function ServerTools({
  tools,
  off,
  busy,
  onTool
}: {
  tools: ToolDefinition[]
  off: string[]
  busy: boolean
  onTool: (tool: string, on: boolean) => void
}): React.JSX.Element {
  const [open, setOpen] = useState(false)
  const on = tools.filter((tool) => !off.includes(tool.label)).length
  return (
    <div className="mt-1 text-[11px] text-muted">
      <span>
        {on === tools.length ? '' : `${on} of `}
        {tools.length} tool{tools.length === 1 ? '' : 's'}
        {on === tools.length ? '' : ' on'}.
      </span>{' '}
      <button type="button" onClick={() => setOpen(!open)} aria-expanded={open} className="hover:text-slate-200">
        {open ? 'Hide tools' : 'Show tools'}
      </button>
      {open && (
        <>
          <p className="mt-1 leading-snug">A tool that is off is not offered to any model.</p>
          <ul className="mt-1 max-h-60 space-y-1 overflow-y-auto">
            {tools.map((tool) => (
              <li key={tool.name}>
                <label className="flex gap-2">
                  <input
                    type="checkbox"
                    className="mt-0.5"
                    checked={!off.includes(tool.label)}
                    disabled={busy}
                    onChange={(e) => onTool(tool.label, e.target.checked)}
                  />
                  <span className="min-w-0">
                    <span className="text-slate-200">{tool.label}</span>
                    <span className="line-clamp-2 leading-snug" title={tool.description}>{tool.description}</span>
                  </span>
                </label>
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  )
}

/** The one version a downloaded server keeps to, and the way to a newer one. */
function VersionRow({
  id,
  installed,
  enabled,
  busy,
  offline
}: {
  id: string
  installed: { name: string; version: string }
  enabled: boolean
  busy: boolean
  offline: boolean
}): React.JSX.Element {
  const [step, setStep] = useState<'idle' | 'checking' | 'current' | 'updating'>('idle')
  const [found, setFound] = useState<string | null>(null)
  const [problem, setProblem] = useState('')
  const working = step === 'checking' || step === 'updating'

  const run = async (during: 'checking' | 'updating', work: () => Promise<'idle' | 'current'>): Promise<void> => {
    setStep(during)
    setProblem('')
    try {
      setStep(await work())
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e))
      setStep('idle')
    }
  }
  const check = (): Promise<void> =>
    run('checking', async () => {
      const newer = await window.llama.mcp.checkUpdate(id)
      setFound(newer)
      return newer ? 'idle' : 'current'
    })
  const update = (version: string): Promise<void> =>
    run('updating', async () => {
      await window.llama.mcp.update(id, version)
      setFound(null)
      return 'idle'
    })

  const button = 'rounded border border-edge px-2 py-0.5 text-[11px] hover:text-slate-200 disabled:opacity-50'
  return (
    <div className="mt-1 text-[11px] text-muted">
      <div className="flex flex-wrap items-center gap-2">
        <span>
          Version <code className="text-slate-300" title={installed.name}>{installed.version}</code>
        </span>
        {found ? (
          <>
            <span>
              New version <code className="text-slate-300">{found}</code>
            </span>
            <button
              type="button"
              disabled={busy || working || offline || !enabled}
              title={offline ? 'Turn Offline off to update' : !enabled ? 'Turn on the server to update it' : undefined}
              onClick={() => void update(found)}
              className={button}
            >
              {step === 'updating' ? 'Downloading…' : 'Update'}
            </button>
          </>
        ) : (
          <>
            {step === 'current' && <span>Up to date</span>}
            <button
              type="button"
              disabled={busy || working || offline}
              title={offline ? 'Turn Offline off to check for updates' : undefined}
              onClick={() => void check()}
              className={button}
            >
              {step === 'checking' ? 'Checking…' : 'Check for update'}
            </button>
          </>
        )}
      </div>
      {problem && <p className="mt-1 text-rose-300">{problem}</p>}
    </div>
  )
}

type SandboxProbe = Awaited<ReturnType<typeof window.llama.coding.sandbox>>

/** Where a server on this computer runs, and the folders it may use when that is the sandbox. */
function SandboxRow({
  name,
  args,
  sandbox,
  box,
  busy,
  onChange
}: {
  name: string
  args: string[]
  sandbox: McpSandbox | undefined
  box: SandboxProbe | null
  busy: boolean
  onChange: (sandbox: McpSandbox | undefined) => void
}): React.JSX.Element {
  const folders = sandbox?.folders ?? []
  const internet = sandbox?.internet ?? false
  const setFolders = (next: McpFolder[]): void => onChange({ folders: next, internet })
  const add = async (): Promise<void> => {
    const path = await window.llama.coding.pickReadRoot()
    if (path && !folders.some((folder) => folder.path === path)) setFolders([...folders, { path, write: false }])
  }
  return (
    <div className="mt-1 text-[11px] leading-snug text-muted">
      {/* One already in the sandbox can always be taken out, or a server that no longer starts could not be. */}
      {(box?.servers || sandbox) && (
        <label className="flex w-fit items-center gap-1.5">
          <input
            type="checkbox"
            checked={sandbox !== undefined}
            disabled={busy || (!sandbox && !box?.ok)}
            onChange={() => onChange(sandbox ? undefined : { folders: [], internet: false })}
          />
          Run in the sandbox
        </label>
      )}
      {box?.servers && !box.ok && <p className="text-amber-200">The sandbox does not work here: {box.reason}</p>}
      {!sandbox ? (
        <p className="text-amber-200">Runs outside the sandbox: it can read and change whatever you can, and use the network.</p>
      ) : (
        <>
          <label className="flex w-fit items-center gap-1.5">
            <input type="checkbox" checked={internet} disabled={busy} onChange={() => onChange({ folders, internet: !internet })} />
            Allow internet
          </label>
          <p>
            {internet
              ? 'It reaches the internet, not your local network or other programs on this computer.'
              : 'It has no network. One started with npx or uvx is downloaded once, before it starts, and then needs none.'}{' '}
            It has a folder of its own, and the folders below.
          </p>
          <ul className="mt-1 space-y-1">
            {folders.map((folder) => (
              <li key={folder.path} className="flex items-center gap-2">
                <code className="min-w-0 truncate text-slate-300" title={folder.path}>
                  {folder.path}
                </code>
                <select
                  aria-label={`What ${name} may do in ${folder.path}`}
                  value={folder.write ? 'write' : 'read'}
                  disabled={busy}
                  onChange={(e) =>
                    setFolders(folders.map((f) => (f.path === folder.path ? { ...f, write: e.target.value === 'write' } : f)))
                  }
                  className="ml-auto rounded border border-edge bg-ink px-1 py-0.5"
                >
                  <option value="read">Read only</option>
                  <option value="write">Can change</option>
                </select>
                <button
                  type="button"
                  aria-label={`Remove ${folder.path}`}
                  disabled={busy}
                  onClick={() => setFolders(folders.filter((f) => f.path !== folder.path))}
                  className="hover:text-rose-300 disabled:opacity-50"
                >
                  Remove
                </button>
              </li>
            ))}
          </ul>
          {unseenPaths(args, folders).map((path) => (
            <p key={path} className="mt-1 text-amber-200">
              The command names <code>{path}</code>, which the server cannot see.{' '}
              <button
                type="button"
                disabled={busy || folders.length >= 20}
                onClick={() => setFolders([...folders, { path, write: false }])}
                className="underline disabled:opacity-50"
              >
                Let it read this folder
              </button>
            </p>
          ))}
          <button type="button" disabled={busy || folders.length >= 20} onClick={() => void add()} className="mt-1 hover:text-slate-200 disabled:opacity-50">
            Add folder
          </button>
        </>
      )}
    </div>
  )
}

function AddServer({
  box,
  existing,
  onAdd,
  onCancel
}: {
  box: SandboxProbe | null
  existing: McpServerConfig[]
  onAdd: (config: McpServerConfig) => Promise<void>
  onCancel: () => void
}): React.JSX.Element {
  const [name, setName] = useState('')
  const [command, setCommand] = useState('')
  const [envText, setEnvText] = useState('')
  const [problem, setProblem] = useState('')
  // In the sandbox wherever there is one, even when it does not work now: to
  // run a server outside it is for the person to choose.
  const [sandbox, setSandbox] = useState<McpSandbox | undefined>(box?.servers ? { folders: [], internet: false } : undefined)

  const web = isWebServer(command)

  const submit = (): void => {
    const [bin, ...args] = splitCommand(command)
    // An address may have a key in it, so only its host names the server.
    const called = name.trim() || (web && bin ? hostOf(bin) : (bin ?? ''))
    const id = slug(called)
    if (!bin) return setProblem('Enter the command that starts the server, or its web address.')
    if (!id) return setProblem('Give the server a name using letters or digits.')
    if (existing.some((c) => c.id === id)) return setProblem(`There is already a server called ${id}.`)
    const parsed = parseEnvLines(envText, web)
    if ('problem' in parsed) return setProblem(parsed.problem)
    const env = Object.keys(parsed.env).length ? { env: parsed.env } : {}
    void onAdd({ id, name: called, command: bin, args, ...env, enabled: true, ...(sandbox && !web ? { sandbox } : {}) })
  }

  return (
    <div className="mt-3 space-y-2 rounded border border-edge bg-panel p-2.5">
      <Field label="Name" hint="Also used to prefix this server's tool names, so keep it short.">
        <input
          autoFocus
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder="notes"
          className={inputClass}
        />
      </Field>
      <Field label="Command or web address" hint="A command is run exactly as typed. Quote arguments containing spaces. An address starts with https://.">
        <input
          value={command}
          onChange={(e) => setCommand(e.target.value)}
          onKeyDown={(e) => e.key === 'Enter' && submit()}
          placeholder="npx -y @modelcontextprotocol/server-filesystem /home/you/notes"
          spellCheck={false}
          className={`${inputClass} font-mono text-xs`}
        />
      </Field>
      <Field
        label={web ? 'Headers' : 'Environment'}
        hint={
          web
            ? 'One NAME=value per line, for a server that needs a key or token. They are sent only to that address. Optional.'
            : `One NAME=value per line, for what the server needs beyond ${INHERITED_ENV.join(', ')}. Optional.`
        }
      >
        <textarea
          value={envText}
          onChange={(e) => setEnvText(e.target.value)}
          placeholder={web ? 'Authorization=Bearer …' : 'GITHUB_TOKEN=…'}
          rows={2}
          spellCheck={false}
          className={`${inputClass} block w-full font-mono text-xs`}
        />
      </Field>
      {!web && (
        <SandboxRow name={name.trim() || 'the server'} args={splitCommand(command).slice(1)} sandbox={sandbox} box={box} busy={false} onChange={setSandbox} />
      )}
      {problem && <p className="text-[11px] text-rose-300">{problem}</p>}
      <div className="flex gap-2">
        <button
          type="button"
          onClick={submit}
          className="rounded bg-accent px-3 py-1 text-xs font-medium text-ink"
        >
          Add and start
        </button>
        <button
          type="button"
          onClick={onCancel}
          className="rounded border border-edge px-3 py-1 text-xs text-muted hover:text-slate-200"
        >
          Cancel
        </button>
      </div>
    </div>
  )
}

/** A server's own environment, or headers, as NAME=value lines; saving restarts the server with it. */
function EnvEditor({ web, initial, onSave }: { web: boolean; initial: Record<string, string> | undefined; onSave: (env: Record<string, string>) => Promise<void> }): React.JSX.Element {
  const [text, setText] = useState(envLines(initial))
  const [problem, setProblem] = useState('')
  const save = (): void => {
    const parsed = parseEnvLines(text, web)
    if ('problem' in parsed) return setProblem(parsed.problem)
    void onSave(parsed.env)
  }
  return (
    <div className="mt-1 space-y-1">
      <textarea
        aria-label={`${web ? 'Headers' : 'Environment variables'}, one NAME=value per line`}
        autoFocus
        value={text}
        onChange={(e) => setText(e.target.value)}
        placeholder={web ? 'Authorization=Bearer …' : 'GITHUB_TOKEN=…'}
        rows={3}
        spellCheck={false}
        className={`${inputClass} block w-full font-mono text-xs`}
      />
      {problem && <p className="text-[11px] text-rose-300">{problem}</p>}
      <div>
        <button type="button" onClick={save} className="rounded bg-accent px-3 py-1 text-xs font-medium text-ink">
          Save and restart
        </button>
      </div>
    </div>
  )
}

function StatusDot({ status }: { status: McpServerState['status'] }): React.JSX.Element {
  const colour =
    status === 'ready'
      ? 'bg-emerald-400'
      : status === 'starting' || status === 'downloading'
        ? 'bg-amber-300'
        : status === 'failed'
          ? 'bg-rose-400'
          : 'bg-slate-600'
  return <span className={`h-2 w-2 shrink-0 rounded-full ${colour}`} title={status} />
}

function commandLine(config: McpServerConfig): string {
  return [config.command, ...config.args].join(' ')
}
