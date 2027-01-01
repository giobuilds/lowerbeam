import { useEffect, useState } from 'react'
import type { McpServerConfig } from '@shared/types.js'
import { withServerPlace } from '@shared/chatTools.js'
import { DocumentsFolder } from '../components/DocumentsFolder.js'
import type { IconName } from '../components/Icon.js'
import { Places, ServerDot, serverWords, type SandboxProbe } from '../components/mcpServer.js'
import { BUTTON, INPUT, Page, Problem, ROWS, Row, Section, Toggle } from '../components/page.js'
import { useCodingStore } from '../state/codingStore.js'
import { useMcp } from '../state/useMcp.js'
import { AddServer } from './AddServer.js'
import { ServerPage } from './ServerPage.js'

/** What a model can use beside the conversation. Each MCP server has a page of its own. */
export function Tools({ onMemory }: { onMemory: () => void }): React.JSX.Element {
  const mcp = useMcp()
  const [open, setOpen] = useState<string | null>(null)
  const [adding, setAdding] = useState(false)
  const [offline, setOffline] = useState(false)
  const [box, setBox] = useState<SandboxProbe | null>(null)
  useEffect(() => {
    void window.llama.network.get().then((view) => setOffline(view.offline))
    return window.llama.network.onChanged((view) => setOffline(view.offline))
  }, [])
  useEffect(() => {
    void window.llama.coding.sandbox().then(setBox, () => setBox({ ok: false, reason: null, toolchain: '', servers: false }))
  }, [])

  const close = (): void => {
    setOpen(null)
    setAdding(false)
    mcp.clearError()
  }
  const change = (next: McpServerConfig): Promise<boolean> => mcp.save(mcp.configs.map((one) => (one.id === next.id ? next : one)))
  const server = mcp.configs.find((one) => one.id === open)

  if (server) {
    return (
      <ServerPage
        key={server.id}
        mcp={mcp}
        config={server}
        state={mcp.states.find((one) => one.id === server.id)}
        offline={offline}
        box={box}
        onChange={change}
        onRemove={() => {
          close()
          void mcp.save(mcp.configs.filter((one) => one.id !== server.id))
        }}
        onBack={close}
      />
    )
  }
  if (adding) {
    return (
      <AddServer
        box={box}
        mcp={mcp}
        onBack={close}
        // Its page opens as soon as it is on the list, and shows it start.
        onAdd={async (config) => {
          setOpen(config.id)
          if (!(await mcp.save([...mcp.configs, config]))) setOpen(null)
        }}
      />
    )
  }
  return (
    <Page title="Tools">
      {mcp.error && <Problem onDismiss={mcp.clearError}>{mcp.error}</Problem>}
      <div className="grid items-start gap-5 min-[1200px]:grid-cols-2">
        <div className="flex min-w-0 flex-col gap-5">
          <ChatTools onMemory={onMemory} />
          {/* Where a new one runs depends on whether there is a sandbox. */}
          <Section title="MCP servers" aside={<button type="button" disabled={!box} onClick={() => setAdding(true)} className={BUTTON}>Add server</button>}>
            <ul className={ROWS}>
              {mcp.configs.length === 0 && <li className="px-3.5 py-3 text-[13px] text-muted">None yet</li>}
              {mcp.configs.map((config) => {
                const state = mcp.states.find((one) => one.id === config.id)
                return (
                  <li key={config.id} className="flex min-h-13 items-center gap-3 px-3.5 py-1.5 text-[13px]">
                    <ServerDot status={state?.status} />
                    <div className="min-w-0 flex-1">
                      <button type="button" onClick={() => setOpen(config.id)} className="block max-w-full truncate text-left font-semibold hover:underline">{config.name}</button>
                      <span className="block truncate text-xs text-muted" title={state?.error ?? undefined}>{serverWords(config, state)}</span>
                    </div>
                    <Places config={config} disabled={mcp.busy} onPlace={(place, on) => void change(withServerPlace(config, place, on))} />
                    <Toggle on={config.enabled} label={`Use ${config.name}`} disabled={mcp.busy} onChange={(enabled) => void change({ ...config, enabled })} />
                  </li>
                )
              })}
            </ul>
          </Section>
        </div>
        <div className="flex min-w-0 flex-col gap-5">
          <WorkTools />
          <WebSearch />
        </div>
      </div>
    </Page>
  )
}

const CHAT_TOOLS: [IconName, string, string][] = [
  ['file', 'Write files', 'Makes a text, Markdown or PDF file you can download'],
  ['globe', 'Web search', 'Searches the web and cites its sources'],
  ['globe', 'Read a page', 'Reads one web page as text'],
  ['sum', 'Calculator and units', 'Works out sums and converts units exactly'],
  ['clock', 'Date and time', "Gives today's date, the time and other time zones"]
]

const MODES = ['Ask', 'Edit', 'Build']
const WORK_TOOLS: [IconName, string, string, number][] = [
  ['folder', 'List files', 'Lists one folder', 3],
  ['search', 'Search', 'Finds text, a definition, or where a name is used', 3],
  ['eye', 'Read', 'Reads part of a file, with line numbers', 3],
  ['summarise', 'Library docs', 'Looks up the installed version of a library: npm, Python, Rust and Go', 3],
  ['pen', 'Edit file', 'Replaces one passage', 2],
  ['file', 'Write file', 'Creates or replaces a file', 2],
  ['tools', 'Run command', 'Runs a command in the sandbox, and shortens test and compiler output', 1]
]

const MAP = 'Shows the model what is defined where in the project. It takes some of the context.'

/** A tool that comes with the app. What it does is there for whoever points at it, or has it read out. */
const named = (name: string, does: string): React.JSX.Element => <>{name}<span className="sr-only">. {does}</span></>

function ChatTools({ onMemory }: { onMemory: () => void }): React.JSX.Element {
  return (
    <Section title="Chat" aside={<span className="text-xs text-muted">Each chat has its own choice</span>}>
      <div className={ROWS}>
        {CHAT_TOOLS.map(([icon, name, does]) => <Row key={name} icon={icon} label={named(name, does)} title={does} />)}
        <DocumentsFolder />
        <Row icon="brain" label="Memory notes"><button type="button" onClick={onMemory} className={BUTTON}>Edit<span className="sr-only"> the memory notes</span></button></Row>
      </div>
    </Section>
  )
}

/** All but the last are always on, in the modes that come last: a mode can do what the one before it can. */
function WorkTools(): React.JSX.Element {
  const map = useCodingStore((s) => s.repoMap)
  const setMap = useCodingStore((s) => s.setRepoMap)
  return (
    <Section title="Work">
      <div className={ROWS}>
        {WORK_TOOLS.map(([icon, name, does, modes]) => (
          <Row key={name} icon={icon} label={named(name, does)} title={does}>
            <span className="flex shrink-0 gap-1">
              {MODES.slice(-modes).map((mode) => <span key={mode} className="w-12 rounded-md bg-raised py-0.5 text-center text-xs text-muted gnome:rounded-full kde:rounded-full">{mode}</span>)}
            </span>
          </Row>
        ))}
        <Row icon="models" label={named('Project map', MAP)} title={MAP}>
          <Toggle on={map} label="Project map" onChange={setMap} />
        </Row>
      </div>
    </Section>
  )
}

/**
 * The engine behind `web_search`. The built-in one limits how often it can be
 * asked, so a few searches in a row can come back empty. A SearXNG of one's own
 * does not, which is the only reason this is here.
 */
function WebSearch(): React.JSX.Element {
  const [url, setUrl] = useState('')
  const [saved, setSaved] = useState<string | null>(null)
  const [error, setError] = useState('')
  const take = (address: string): void => {
    setUrl(address)
    setSaved(address)
  }
  useEffect(() => void window.llama.search.getBackend().then(take), [])
  const commit = (): void => {
    if (url.trim() === saved) return
    setError('')
    void window.llama.search.setBackend(url).then(take).catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)))
  }
  return (
    <Section title="Web search">
      <div className={ROWS}>
        <Row
          icon="search"
          label="Your own SearXNG"
          hint={error ? <span role="alert" className="text-rose-300">{error}</span> : 'Empty uses DuckDuckGo'}
          title="DuckDuckGo limits how often it can be asked. A SearXNG needs its JSON API on, which most public ones have off."
        >
          <input
            aria-label="Address of your SearXNG"
            value={url}
            disabled={saved === null}
            onChange={(e) => setUrl(e.target.value)}
            onBlur={commit}
            onKeyDown={(e) => e.key === 'Enter' && commit()}
            placeholder="http://127.0.0.1:8888"
            spellCheck={false}
            className={`${INPUT} w-44`}
          />
        </Row>
      </div>
    </Section>
  )
}
