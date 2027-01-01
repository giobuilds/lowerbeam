import type { McpFolder, McpPlace, McpSandbox, McpServerConfig, McpServerState } from '@shared/types.js'
import { isWebServer, unseenPaths } from '@shared/mcpEnv.js'
import { BUTTON, Choice, IconButton, LINK, ROWS, Row, Section, Toggle } from './page.js'

/** What the list of MCP servers, a server's page and the form for a new one share. */

export type SandboxProbe = Awaited<ReturnType<typeof window.llama.coding.sandbox>>

const DOTS: Record<McpServerState['status'], string> = {
  ready: 'bg-emerald-400',
  starting: 'bg-amber-300',
  downloading: 'bg-amber-300',
  failed: 'bg-rose-400',
  stopped: 'bg-field'
}
const WORDS: Record<McpServerState['status'], string> = { ready: 'Running', starting: 'Starting…', downloading: 'Downloading…', failed: 'Not running', stopped: 'Off' }

/** The same as the words beside it. */
export function ServerDot({ status = 'stopped' }: { status?: McpServerState['status'] }): React.JSX.Element {
  return <span aria-hidden="true" className={`size-2 shrink-0 rounded-full ${DOTS[status]}`} />
}

/** How a server is doing, in a few words. */
export function serverWords(config: McpServerConfig, state: McpServerState | undefined): React.JSX.Element {
  const status = state?.status ?? 'stopped'
  const tools = state?.tools.length ?? 0
  return (
    <>
      {isWebServer(config.command) && 'Web · '}
      <span className={status === 'failed' ? 'text-rose-300' : undefined}>{WORDS[status]}</span>
      {status === 'ready' && ` · ${tools} ${tools === 1 ? 'tool' : 'tools'}`}
    </>
  )
}

const PLACES: [McpPlace, string][] = [['chat', 'Chat'], ['ask', 'Ask'], ['edit', 'Edit'], ['build', 'Build']]

/** Where a model is offered this server: Chat, and the modes of Work. */
export function Places({ config, disabled, onPlace }: { config: McpServerConfig; disabled: boolean; onPlace: (place: McpPlace, on: boolean) => void }): React.JSX.Element {
  const places = config.offeredIn ?? ['chat']
  return (
    <span role="group" aria-label={`Where ${config.name} is offered`} className="flex shrink-0 gap-1">
      {PLACES.map(([place, label]) => {
        const on = places.includes(place)
        return (
          <button
            key={place}
            type="button"
            aria-pressed={on}
            disabled={disabled}
            title={`${on ? 'Offered' : 'Not offered'} in ${label}`}
            onClick={() => onPlace(place, !on)}
            className={`w-11 rounded-md border py-0.5 text-center text-xs disabled:opacity-60 gnome:rounded-full kde:rounded-full ${on ? 'border-accent bg-accent font-medium text-on-accent' : 'border-field text-muted hover:bg-hover'}`}
          >
            {label}
          </button>
        )
      })}
    </span>
  )
}

/** What a server on this computer can reach: everything, or what its sandbox lets it. */
export function Access({ name, args, sandbox, box, busy, onChange }: {
  name: string
  args: string[]
  sandbox: McpSandbox | undefined
  box: SandboxProbe | null
  busy: boolean
  onChange: (sandbox: McpSandbox | undefined) => void
}): React.JSX.Element {
  const folders = sandbox?.folders ?? []
  const internet = sandbox?.internet ?? false
  const full = folders.length >= 20
  const setFolders = (next: McpFolder[]): void => onChange({ folders: next, internet })
  const read = (path: string): void => setFolders([...folders, { path, write: false }])
  const add = async (): Promise<void> => {
    const path = await window.llama.coding.pickReadRoot()
    if (path && !folders.some((folder) => folder.path === path)) read(path)
  }
  const outside = 'It can read and change whatever you can, and use the network.'
  return (
    <Section title="Access">
      <div className={ROWS}>
        {/* One already in the sandbox can always be taken out, or a server that no longer starts could not be. */}
        {box?.servers || sandbox ? (
          <Row
            label="Run in the sandbox"
            hint={
              <>
                {box?.servers && !box.ok && <span className="block text-amber-200">It does not work here: {box.reason}</span>}
                {sandbox ? 'It sees its own folder, and those below.' : <span className="text-amber-200">{outside}</span>}
              </>
            }
          >
            <Toggle on={sandbox !== undefined} label="Run in the sandbox" disabled={busy || (!sandbox && !box?.ok)} onChange={(on) => onChange(on ? { folders: [], internet: false } : undefined)} />
          </Row>
        ) : (
          <Row label="Runs outside the sandbox" hint={<span className="text-amber-200">{outside}</span>} />
        )}
        {sandbox && (
          <>
            <Row label="Internet" hint="Never your local network, or other programs here." title="One started with npx or uvx is downloaded once before it starts, and needs no internet for that here">
              <Toggle on={internet} label="Internet" disabled={busy} onChange={(on) => onChange({ folders, internet: on })} />
            </Row>
            {folders.map((folder) => (
              <Row key={folder.path} icon="folder" label={folder.path} title={folder.path}>
                <Choice
                  label={`What ${name} may do in ${folder.path}`}
                  value={folder.write ? 'write' : 'read'}
                  disabled={busy}
                  options={[['read', 'Read only'], ['write', 'Can change']]}
                  onChange={(may) => setFolders(folders.map((one) => (one.path === folder.path ? { ...one, write: may === 'write' } : one)))}
                />
                <IconButton icon="close" label={`Remove ${folder.path}`} disabled={busy} onClick={() => setFolders(folders.filter((one) => one.path !== folder.path))} />
              </Row>
            ))}
            {unseenPaths(args, folders).map((path) => (
              <Row key={path} label={<span className="text-amber-200">It cannot see {path}</span>} title={path}>
                <button type="button" disabled={busy || full} onClick={() => read(path)} className={LINK}>Let it read this folder</button>
              </Row>
            ))}
            <Row label={<span className="sr-only">Another folder</span>}>
              <button type="button" disabled={busy || full} onClick={() => void add()} className={BUTTON}>Add folder</button>
            </Row>
          </>
        )}
      </div>
    </Section>
  )
}
